//! In-window desktop video: an X11 child window mpv draws into.
//!
//! On Linux/X11 the app creates a plain black child window of the main
//! window, positioned exactly over the video viewport element in the
//! frontend, and launches mpv with `--wid=<child XID>`. Per the mpv
//! manual (`--wid`), mpv creates its own window as a child of the given
//! window and resizes it to cover the parent fully — so the video
//! renders inside the app window, and moving/resizing our child window
//! (on viewport resize/scroll) is all it takes to follow the layout.
//! mpv's own on-screen controls are disabled (`--osc=no`, set by the
//! launcher); the app's HTML controls panel stays the controls.
//!
//! Robustness rules:
//! - libX11 is loaded at runtime via `x11-dl`, never linked — a system
//!   without X11 (or a Wayland session, where the window handle is not
//!   Xlib) simply fails `prepare`, and the frontend falls back to the
//!   current separate-window mpv behaviour. Nothing else changes.
//! - The frontend reports the viewport rectangle in physical pixels
//!   (CSS px * devicePixelRatio) plus the full webview size. The
//!   backend checks the app window's real X size against the reported
//!   webview size: with server-side decorations the client window IS
//!   the content area, so they must match. Any mismatch (client-side
//!   decorations, odd window managers) refuses embedding instead of
//!   landing the video in the wrong place.
//! - All X calls run behind one mutex on one Display connection, so no
//!   thread can interleave X requests. The child window is destroyed
//!   when playback ends / the detail closes; a killed process also
//!   drops it (X cleans up dead clients' windows).

#![cfg(all(target_os = "linux", not(target_os = "android")))]

use std::os::raw::c_ulong;
use std::sync::Mutex;

use serde::Deserialize;
use tauri::Manager;

/// Viewport rectangle in physical pixels, as measured by the frontend
/// (`getBoundingClientRect() * devicePixelRatio`). `inner_*` is the
/// full webview size in physical pixels, for the geometry self-check.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct ViewportRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub inner_width: u32,
    pub inner_height: u32,
}

struct EmbedState {
    xlib: x11_dl::xlib::Xlib,
    display: *mut x11_dl::xlib::Display,
    child: c_ulong,
}

// The Display pointer is only ever touched while holding EMBED, so
// sharing the state across Tauri command threads is sound.
unsafe impl Send for EmbedState {}

static EMBED: Mutex<Option<EmbedState>> = Mutex::new(None);

/// XID of the app's main window, from Tauri's raw window handle.
/// Err on Wayland (no XID exists) or any other window system.
pub fn parent_xid(app: &tauri::AppHandle) -> Result<c_ulong, String> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "main window not found".to_string())?;
    let handle = window
        .window_handle()
        .map_err(|e| format!("no window handle: {e}"))?;
    match handle.as_raw() {
        RawWindowHandle::Xlib(h) => Ok(h.window),
        RawWindowHandle::Wayland(_) => {
            Err("Wayland session: X11 embedding is unavailable".to_string())
        }
        other => Err(format!("unsupported window system: {other:?}")),
    }
}

/// Create the child video window over `rect` (or reuse the existing
/// one, e.g. for the next episode) and return its XID. The window is
/// mapped immediately; it is plain black until mpv attaches.
pub fn prepare(app: &tauri::AppHandle, rect: ViewportRect) -> Result<u64, String> {
    let mut guard = EMBED
        .lock()
        .map_err(|_| "embed state unavailable".to_string())?;
    if let Some(state) = guard.as_ref() {
        // Already embedded (next episode, or a re-tap): just move the
        // existing child over the current viewport.
        unsafe {
            (state.xlib.XMoveResizeWindow)(
                state.display,
                state.child,
                rect.x,
                rect.y,
                rect.width.max(1),
                rect.height.max(1),
            );
            (state.xlib.XMapWindow)(state.display, state.child);
            (state.xlib.XFlush)(state.display);
        }
        return Ok(state.child as u64);
    }

    let parent = parent_xid(app)?;
    let xlib = x11_dl::xlib::Xlib::open().map_err(|e| format!("libX11 unavailable: {e:?}"))?;
    unsafe {
        // GTK already calls this; calling again is harmless, and it is
        // required before XOpenDisplay if we ever run first.
        (xlib.XInitThreads)();
        let display = (xlib.XOpenDisplay)(std::ptr::null());
        if display.is_null() {
            return Err("could not open X display".to_string());
        }
        // Geometry self-check: the app window's X size must match the
        // webview size the frontend reported. If it does not (client-
        // side decorations, unusual window manager), the viewport
        // coordinates would be wrong — refuse instead of misplacing
        // the video.
        let mut attrs: x11_dl::xlib::XWindowAttributes = std::mem::zeroed();
        if (xlib.XGetWindowAttributes)(display, parent, &mut attrs) == 0 {
            (xlib.XCloseDisplay)(display);
            return Err("could not read app window geometry".to_string());
        }
        let tol: i64 = 4;
        if (attrs.width as i64 - rect.inner_width as i64).abs() > tol
            || (attrs.height as i64 - rect.inner_height as i64).abs() > tol
        {
            (xlib.XCloseDisplay)(display);
            return Err(format!(
                "window geometry mismatch (X {}x{}, webview {}x{}) — cannot embed",
                attrs.width, attrs.height, rect.inner_width, rect.inner_height
            ));
        }
        let screen = (xlib.XDefaultScreen)(display);
        let black = (xlib.XBlackPixel)(display, screen);
        let child = (xlib.XCreateSimpleWindow)(
            display,
            parent,
            rect.x,
            rect.y,
            rect.width.max(1),
            rect.height.max(1),
            0,
            black,
            black,
        );
        if child == 0 {
            (xlib.XCloseDisplay)(display);
            return Err("could not create video window".to_string());
        }
        (xlib.XMapWindow)(display, child);
        (xlib.XFlush)(display);
        *guard = Some(EmbedState {
            xlib,
            display,
            child,
        });
        Ok(child as u64)
    }
}

/// Move/resize the child window over the viewport, and map or unmap
/// it (unmapped while the viewport is scrolled out of view — audio
/// keeps playing, the window comes back when scrolled into view).
pub fn set_rect(rect: ViewportRect, visible: bool) -> Result<(), String> {
    let guard = EMBED
        .lock()
        .map_err(|_| "embed state unavailable".to_string())?;
    let Some(state) = guard.as_ref() else {
        return Err("no video window".to_string());
    };
    unsafe {
        (state.xlib.XMoveResizeWindow)(
            state.display,
            state.child,
            rect.x,
            rect.y,
            rect.width.max(1),
            rect.height.max(1),
        );
        if visible {
            (state.xlib.XMapWindow)(state.display, state.child);
        } else {
            (state.xlib.XUnmapWindow)(state.display, state.child);
        }
        (state.xlib.XFlush)(state.display);
    }
    Ok(())
}

/// Destroy the child window. The Display stays open for the process
/// lifetime; X closes it when the process exits.
pub fn destroy() {
    let mut guard = match EMBED.lock() {
        Ok(guard) => guard,
        Err(_) => return,
    };
    if let Some(state) = guard.take() {
        unsafe {
            (state.xlib.XDestroyWindow)(state.display, state.child);
            (state.xlib.XFlush)(state.display);
        }
    }
}

/// Child XID of the active embed window, if embedding is set up. The
/// mpv launcher uses this to add `--wid=<xid>`.
pub fn active_child() -> Option<u64> {
    EMBED
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|state| state.child as u64))
}
