//! In-window `libmpv` + OpenGL (`gtk::GLArea`) player host for Linux desktop.
//!
//! Architecture ("Option B"):
//! - Reparents Tauri's `webkit2gtk::WebView` into a `gtk::Overlay` on top of a
//!   `gtk::GLArea` (works identically on both Wayland/EGL and X11/GLX).
//! - Loads `libmpv.so.2` dynamically at runtime via `libloading` so systems
//!   without `libmpv-dev` at build time or without `libmpv` at runtime never
//!   fail to compile or start.
//! - When playback is active, `GLArea` is shown and the WebView background is
//!   set to transparent (`rgba(0,0,0,0)`), allowing React's Liquid Glass player
//!   UI to float directly over hardware-accelerated `libmpv` video frames.
//! - When playback stops, `GLArea` is hidden and the WebView background is
//!   restored to Playora's opaque `#08090A` canvas.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_double, c_int, c_void};
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use gtk::prelude::*;
use serde::{Deserialize, Serialize};
use tauri::Manager;
use webkit2gtk::WebViewExt;

// ---------------------------------------------------------------------------
// libmpv C ABI definitions (matching /usr/include/mpv/{client,render,render_gl}.h)
// ---------------------------------------------------------------------------

#[repr(C)]
struct MpvHandle {
    _private: [u8; 0],
}

#[repr(C)]
struct MpvRenderContext {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Copy, Clone)]
struct MpvRenderParam {
    type_: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct MpvOpenGlInitParams {
    get_proc_address: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void>,
    get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
struct MpvOpenGlFbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    internal_format: c_int,
}

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

const MPV_RENDER_PARAM_INVALID: c_int = 0;
const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
const MPV_RENDER_PARAM_FLIP_Y: c_int = 4;

const MPV_FORMAT_FLAG: c_int = 3;
const MPV_FORMAT_INT64: c_int = 4;
const MPV_FORMAT_DOUBLE: c_int = 5;

const MPV_EVENT_NONE: c_int = 0;
const MPV_EVENT_SHUTDOWN: c_int = 1;
const MPV_EVENT_START_FILE: c_int = 6;
const MPV_EVENT_END_FILE: c_int = 7;
const MPV_EVENT_FILE_LOADED: c_int = 8;

const GL_FRAMEBUFFER_BINDING: c_int = 0x8CA6;

type FnMpvCreate = unsafe extern "C" fn() -> *mut MpvHandle;
type FnMpvInitialize = unsafe extern "C" fn(*mut MpvHandle) -> c_int;
type FnMpvTerminateDestroy = unsafe extern "C" fn(*mut MpvHandle);
type FnMpvSetOptionString =
    unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int;
type FnMpvCommand = unsafe extern "C" fn(*mut MpvHandle, *mut *const c_char) -> c_int;
type FnMpvSetPropertyString =
    unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int;
type FnMpvGetPropertyString = unsafe extern "C" fn(*mut MpvHandle, *const c_char) -> *mut c_char;
type FnMpvGetProperty =
    unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int;
type FnMpvFree = unsafe extern "C" fn(*mut c_void);
type FnMpvWaitEvent = unsafe extern "C" fn(*mut MpvHandle, c_double) -> *mut MpvEvent;

type FnMpvRenderContextCreate =
    unsafe extern "C" fn(*mut *mut MpvRenderContext, *mut MpvHandle, *mut MpvRenderParam) -> c_int;
type FnMpvRenderContextSetUpdateCallback = unsafe extern "C" fn(
    *mut MpvRenderContext,
    Option<unsafe extern "C" fn(*mut c_void)>,
    *mut c_void,
);
type FnMpvRenderContextRender =
    unsafe extern "C" fn(*mut MpvRenderContext, *mut MpvRenderParam) -> c_int;
type FnMpvRenderContextFree = unsafe extern "C" fn(*mut MpvRenderContext);

struct LibMpv {
    _lib: libloading::Library,
    mpv_create: FnMpvCreate,
    mpv_initialize: FnMpvInitialize,
    mpv_terminate_destroy: FnMpvTerminateDestroy,
    mpv_set_option_string: FnMpvSetOptionString,
    mpv_command: FnMpvCommand,
    mpv_set_property_string: FnMpvSetPropertyString,
    mpv_get_property_string: FnMpvGetPropertyString,
    mpv_get_property: FnMpvGetProperty,
    mpv_free: FnMpvFree,
    mpv_wait_event: FnMpvWaitEvent,
    mpv_render_context_create: FnMpvRenderContextCreate,
    mpv_render_context_set_update_callback: FnMpvRenderContextSetUpdateCallback,
    mpv_render_context_render: FnMpvRenderContextRender,
    mpv_render_context_free: FnMpvRenderContextFree,
}

unsafe impl Send for LibMpv {}
unsafe impl Sync for LibMpv {}

fn candidate_libmpv_paths() -> Vec<PathBuf> {
    const NAMES: &[&str] = &["libmpv.so.2", "libmpv.so.1", "libmpv.so"];
    let mut out = Vec::new();
    let push_dir = |out: &mut Vec<PathBuf>, dir: &std::path::Path| {
        for name in NAMES {
            out.push(dir.join(name));
        }
    };
    if let Ok(mpv_path) = std::env::var("MOVIEBOX_MPV_PATH") {
        let p = PathBuf::from(mpv_path);
        if let Some(dir) = p.parent() {
            push_dir(&mut out, &dir.join("lib"));
            push_dir(&mut out, dir);
            if let Some(parent) = dir.parent() {
                push_dir(&mut out, &parent.join("lib"));
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            // Tauri Linux AppImage resource layouts (usr/bin/moviebox-ui -> usr/lib/<productName>/mpv/lib)
            if let Some(prefix) = dir.parent() {
                push_dir(&mut out, &prefix.join("lib").join("Playora").join("mpv").join("lib"));
                push_dir(
                    &mut out,
                    &prefix.join("lib").join("moviebox-ui").join("mpv").join("lib"),
                );
            }
            push_dir(&mut out, &dir.join("resources").join("mpv").join("lib"));
            push_dir(&mut out, &dir.join("mpv").join("lib"));
            push_dir(&mut out, &dir.join("lib"));
        }
    }
    for name in NAMES {
        out.push(PathBuf::from(name));
    }
    out
}

impl LibMpv {
    fn load() -> Result<&'static Self, String> {
        static LIB: OnceLock<Result<LibMpv, String>> = OnceLock::new();
        let res = LIB.get_or_init(|| unsafe {
            let mut errors = Vec::new();
            let mut loaded = None;
            for path in candidate_libmpv_paths() {
                match libloading::Library::new(&path) {
                    Ok(lib) => {
                        eprintln!("[mpv_embed] loaded libmpv from {}", path.display());
                        loaded = Some(lib);
                        break;
                    }
                    Err(e) => {
                        errors.push(format!("{}: {e}", path.display()));
                    }
                }
            }
            let lib = loaded.ok_or_else(|| {
                let msg = if errors.is_empty() {
                    "libmpv not found".to_string()
                } else {
                    format!("libmpv not found ({})", errors.join("; "))
                };
                eprintln!("[mpv_embed] {msg}");
                msg
            })?;

            macro_rules! sym {
                ($name:literal, $ty:ty) => {{
                    let s: libloading::Symbol<$ty> = lib
                        .get($name)
                        .map_err(|e| format!("missing symbol {}: {e}", String::from_utf8_lossy($name)))?;
                    *s
                }};
            }

            Ok(LibMpv {
                mpv_create: sym!(b"mpv_create\0", FnMpvCreate),
                mpv_initialize: sym!(b"mpv_initialize\0", FnMpvInitialize),
                mpv_terminate_destroy: sym!(b"mpv_terminate_destroy\0", FnMpvTerminateDestroy),
                mpv_set_option_string: sym!(b"mpv_set_option_string\0", FnMpvSetOptionString),
                mpv_command: sym!(b"mpv_command\0", FnMpvCommand),
                mpv_set_property_string: sym!(b"mpv_set_property_string\0", FnMpvSetPropertyString),
                mpv_get_property_string: sym!(b"mpv_get_property_string\0", FnMpvGetPropertyString),
                mpv_get_property: sym!(b"mpv_get_property\0", FnMpvGetProperty),
                mpv_free: sym!(b"mpv_free\0", FnMpvFree),
                mpv_wait_event: sym!(b"mpv_wait_event\0", FnMpvWaitEvent),
                mpv_render_context_create: sym!(
                    b"mpv_render_context_create\0",
                    FnMpvRenderContextCreate
                ),
                mpv_render_context_set_update_callback: sym!(
                    b"mpv_render_context_set_update_callback\0",
                    FnMpvRenderContextSetUpdateCallback
                ),
                mpv_render_context_render: sym!(
                    b"mpv_render_context_render\0",
                    FnMpvRenderContextRender
                ),
                mpv_render_context_free: sym!(b"mpv_render_context_free\0", FnMpvRenderContextFree),
                _lib: lib,
            })
        });
        res.as_ref().map_err(|e| e.clone())
    }
}

// ---------------------------------------------------------------------------
// OpenGL symbol resolution (Wayland EGL + X11 GLX)
// ---------------------------------------------------------------------------

struct GlProcs {
    _egl: Option<libloading::Library>,
    _gl: Option<libloading::Library>,
    egl_get_proc: Option<unsafe extern "C" fn(*const c_char) -> *mut c_void>,
    egl_get_ctx: Option<unsafe extern "C" fn() -> *mut c_void>,
    glx_get_proc: Option<unsafe extern "C" fn(*const c_char) -> *mut c_void>,
    gl_get_integerv: Option<unsafe extern "C" fn(c_int, *mut c_int)>,
}

unsafe impl Send for GlProcs {}
unsafe impl Sync for GlProcs {}

fn gl_procs() -> &'static GlProcs {
    static PROCS: OnceLock<GlProcs> = OnceLock::new();
    PROCS.get_or_init(|| unsafe {
        let egl = libloading::Library::new("libEGL.so.1").ok();
        let gl = libloading::Library::new("libGL.so.1")
            .ok()
            .or_else(|| libloading::Library::new("libOpenGL.so.0").ok());

        let egl_get_proc = egl
            .as_ref()
            .and_then(|l| l.get::<unsafe extern "C" fn(*const c_char) -> *mut c_void>(b"eglGetProcAddress\0").ok())
            .map(|s| *s);
        let egl_get_ctx = egl
            .as_ref()
            .and_then(|l| l.get::<unsafe extern "C" fn() -> *mut c_void>(b"eglGetCurrentContext\0").ok())
            .map(|s| *s);
        let glx_get_proc = gl
            .as_ref()
            .and_then(|l| {
                l.get::<unsafe extern "C" fn(*const c_char) -> *mut c_void>(b"glXGetProcAddressARB\0")
                    .ok()
                    .or_else(|| l.get(b"glXGetProcAddress\0").ok())
            })
            .map(|s| *s);
        let gl_get_integerv = gl
            .as_ref()
            .and_then(|l| l.get::<unsafe extern "C" fn(c_int, *mut c_int)>(b"glGetIntegerv\0").ok())
            .map(|s| *s)
            .or_else(|| {
                egl_get_proc.and_then(|f| {
                    let p = f(c"glGetIntegerv".as_ptr());
                    if p.is_null() {
                        None
                    } else {
                        Some(std::mem::transmute::<*mut c_void, unsafe extern "C" fn(c_int, *mut c_int)>(p))
                    }
                })
            });

        GlProcs {
            _egl: egl,
            _gl: gl,
            egl_get_proc,
            egl_get_ctx,
            glx_get_proc,
            gl_get_integerv,
        }
    })
}

unsafe extern "C" fn mpv_get_proc_address(_ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    if name.is_null() {
        return ptr::null_mut();
    }
    let procs = gl_procs();
    let use_egl = procs.egl_get_ctx.map(|f| !f().is_null()).unwrap_or(false);
    if use_egl {
        if let Some(f) = procs.egl_get_proc {
            let p = f(name);
            if !p.is_null() {
                return p;
            }
        }
    }
    if let Some(f) = procs.glx_get_proc {
        let p = f(name);
        if !p.is_null() {
            return p;
        }
    }
    if let Some(f) = procs.egl_get_proc {
        let p = f(name);
        if !p.is_null() {
            return p;
        }
    }
    ptr::null_mut()
}

// ---------------------------------------------------------------------------
// Public request / state types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct MpvEmbedSubtitle {
    pub url: String,
    pub label: Option<String>,
    pub lang: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MpvEmbedPlayRequest {
    pub url: String,
    pub title: Option<String>,
    pub start_position: Option<f64>,
    pub subtitles: Option<Vec<MpvEmbedSubtitle>>,
    pub volume: Option<f64>,
    pub speed: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct MpvTrackItem {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub lang: String,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct BuiltinMpvState {
    pub available: bool,
    pub active: bool,
    pub paused: bool,
    pub buffering: bool,
    pub eof: bool,
    pub position: f64,
    pub duration: f64,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub sub_visible: bool,
    pub current_aid: Option<i64>,
    pub current_sid: Option<i64>,
    pub audio_tracks: Vec<MpvTrackItem>,
    pub subtitle_tracks: Vec<MpvTrackItem>,
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------
// Global player state
// ---------------------------------------------------------------------------

struct MpvCore {
    lib: &'static LibMpv,
    handle: *mut MpvHandle,
    render_ctx: Mutex<Option<usize>>, // *mut MpvRenderContext as usize (GTK thread only)
    active: AtomicBool,
    buffering: AtomicBool,
    eof: AtomicBool,
    last_error: Mutex<Option<String>>,
    pending_subtitles: Mutex<Vec<MpvEmbedSubtitle>>,
    gl_area_attached: AtomicBool,
    gl_area_ptr: Mutex<Option<glib::SendWeakRef<gtk::GLArea>>>,
    webview_ptr: Mutex<Option<glib::SendWeakRef<webkit2gtk::WebView>>>,
    shutdown: AtomicBool,
}

unsafe impl Send for MpvCore {}
unsafe impl Sync for MpvCore {}

static CORE: OnceLock<Mutex<Option<Arc<MpvCore>>>> = OnceLock::new();

fn core_slot() -> &'static Mutex<Option<Arc<MpvCore>>> {
    CORE.get_or_init(|| Mutex::new(None))
}

pub fn is_available() -> bool {
    LibMpv::load().is_ok()
}

fn mpv_set_opt(lib: &LibMpv, handle: *mut MpvHandle, key: &str, val: &str) {
    if let (Ok(k), Ok(v)) = (CString::new(key), CString::new(val)) {
        unsafe {
            (lib.mpv_set_option_string)(handle, k.as_ptr(), v.as_ptr());
        }
    }
}

fn mpv_cmd(lib: &LibMpv, handle: *mut MpvHandle, args: &[&str]) -> Result<(), String> {
    let c_args: Vec<CString> = args
        .iter()
        .map(|s| CString::new(*s).map_err(|e| format!("invalid arg: {e}")))
        .collect::<Result<_, _>>()?;
    let mut ptrs: Vec<*const c_char> = c_args.iter().map(|c| c.as_ptr()).collect();
    ptrs.push(ptr::null());
    let rc = unsafe { (lib.mpv_command)(handle, ptrs.as_mut_ptr()) };
    if rc < 0 {
        Err(format!("mpv command {:?} failed ({rc})", args.first()))
    } else {
        Ok(())
    }
}

fn mpv_set_prop(lib: &LibMpv, handle: *mut MpvHandle, key: &str, val: &str) -> Result<(), String> {
    let k = CString::new(key).map_err(|e| e.to_string())?;
    let v = CString::new(val).map_err(|e| e.to_string())?;
    let rc = unsafe { (lib.mpv_set_property_string)(handle, k.as_ptr(), v.as_ptr()) };
    if rc < 0 {
        Err(format!("mpv set_property {key} failed ({rc})"))
    } else {
        Ok(())
    }
}

fn mpv_get_f64(lib: &LibMpv, handle: *mut MpvHandle, key: &str) -> Option<f64> {
    let k = CString::new(key).ok()?;
    let mut out: c_double = 0.0;
    let rc = unsafe {
        (lib.mpv_get_property)(
            handle,
            k.as_ptr(),
            MPV_FORMAT_DOUBLE,
            &mut out as *mut c_double as *mut c_void,
        )
    };
    if rc >= 0 && out.is_finite() {
        Some(out)
    } else {
        None
    }
}

fn mpv_get_i64(lib: &LibMpv, handle: *mut MpvHandle, key: &str) -> Option<i64> {
    let k = CString::new(key).ok()?;
    let mut out: i64 = 0;
    let rc = unsafe {
        (lib.mpv_get_property)(
            handle,
            k.as_ptr(),
            MPV_FORMAT_INT64,
            &mut out as *mut i64 as *mut c_void,
        )
    };
    if rc >= 0 {
        Some(out)
    } else {
        None
    }
}

fn mpv_get_flag(lib: &LibMpv, handle: *mut MpvHandle, key: &str) -> Option<bool> {
    let k = CString::new(key).ok()?;
    let mut out: c_int = 0;
    let rc = unsafe {
        (lib.mpv_get_property)(
            handle,
            k.as_ptr(),
            MPV_FORMAT_FLAG,
            &mut out as *mut c_int as *mut c_void,
        )
    };
    if rc >= 0 {
        Some(out != 0)
    } else {
        None
    }
}

fn mpv_get_string(lib: &LibMpv, handle: *mut MpvHandle, key: &str) -> Option<String> {
    let k = CString::new(key).ok()?;
    let raw = unsafe { (lib.mpv_get_property_string)(handle, k.as_ptr()) };
    if raw.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(raw) }.to_string_lossy().into_owned();
    unsafe { (lib.mpv_free)(raw as *mut c_void) };
    Some(s)
}

unsafe extern "C" fn on_mpv_render_update(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    let core = &*(ctx as *const MpvCore);
    if core.shutdown.load(Ordering::Relaxed) || !core.active.load(Ordering::Relaxed) {
        return;
    }
    if let Ok(guard) = core.gl_area_ptr.lock() {
        if let Some(weak) = guard.as_ref() {
            let weak = weak.clone();
            glib::idle_add_once(move || {
                if let Some(area) = weak.upgrade() {
                    if area.is_visible() {
                        area.queue_render();
                    }
                }
            });
        }
    }
}

extern "C" {
    fn setlocale(category: c_int, locale: *const c_char) -> *mut c_char;
}

const LC_NUMERIC: c_int = 1;

fn ensure_core() -> Result<Arc<MpvCore>, String> {
    let mut slot = core_slot().lock().map_err(|_| "mpv_embed lock poisoned")?;
    if let Some(existing) = slot.as_ref() {
        return Ok(existing.clone());
    }

    // GTK's gtk_init() sets LC_ALL="" from the OS locale, which causes libmpv's
    // mpv_create() to return NULL unless LC_NUMERIC is reset to "C".
    unsafe {
        setlocale(LC_NUMERIC, c"C".as_ptr());
    }

    let lib = LibMpv::load()?;
    let handle = unsafe { (lib.mpv_create)() };
    if handle.is_null() {
        return Err("mpv_create returned null".to_string());
    }

    mpv_set_opt(lib, handle, "vo", "libmpv");
    mpv_set_opt(lib, handle, "hwdec", "auto-safe");
    mpv_set_opt(lib, handle, "keep-open", "yes");
    mpv_set_opt(lib, handle, "idle", "yes");
    mpv_set_opt(lib, handle, "ytdl", "no");
    mpv_set_opt(lib, handle, "input-default-bindings", "no");
    mpv_set_opt(lib, handle, "input-vo-keyboard", "no");
    mpv_set_opt(lib, handle, "osc", "no");
    mpv_set_opt(lib, handle, "osd-level", "0");
    mpv_set_opt(lib, handle, "cache", "yes");
    mpv_set_opt(lib, handle, "demuxer-max-bytes", "64MiB");
    mpv_set_opt(lib, handle, "demuxer-max-back-bytes", "32MiB");

    let rc = unsafe { (lib.mpv_initialize)(handle) };
    if rc < 0 {
        unsafe { (lib.mpv_terminate_destroy)(handle) };
        return Err(format!("mpv_initialize failed ({rc})"));
    }

    let core = Arc::new(MpvCore {
        lib,
        handle,
        render_ctx: Mutex::new(None),
        active: AtomicBool::new(false),
        buffering: AtomicBool::new(false),
        eof: AtomicBool::new(false),
        last_error: Mutex::new(None),
        pending_subtitles: Mutex::new(Vec::new()),
        gl_area_attached: AtomicBool::new(false),
        gl_area_ptr: Mutex::new(None),
        webview_ptr: Mutex::new(None),
        shutdown: AtomicBool::new(false),
    });

    // Event pump thread: keeps libmpv's event queue drained and attaches
    // queued external subtitles right after file load.
    let event_core = Arc::clone(&core);
    std::thread::Builder::new()
        .name("playora-libmpv-events".to_string())
        .spawn(move || {
            while !event_core.shutdown.load(Ordering::Relaxed) {
                let ev = unsafe { (event_core.lib.mpv_wait_event)(event_core.handle, 0.25) };
                if ev.is_null() {
                    continue;
                }
                let ev_ref = unsafe { &*ev };
                match ev_ref.event_id {
                    MPV_EVENT_NONE => {}
                    MPV_EVENT_SHUTDOWN => break,
                    MPV_EVENT_START_FILE => {
                        event_core.buffering.store(true, Ordering::Relaxed);
                        event_core.eof.store(false, Ordering::Relaxed);
                        if let Ok(mut err) = event_core.last_error.lock() {
                            *err = None;
                        }
                    }
                    MPV_EVENT_FILE_LOADED => {
                        event_core.buffering.store(false, Ordering::Relaxed);
                        let subs = event_core
                            .pending_subtitles
                            .lock()
                            .map(|mut g| std::mem::take(&mut *g))
                            .unwrap_or_default();
                        for sub in subs {
                            let label = sub.label.as_deref().unwrap_or("");
                            let lang = sub.lang.as_deref().unwrap_or("");
                            let _ = mpv_cmd(
                                event_core.lib,
                                event_core.handle,
                                &["sub-add", &sub.url, "auto", label, lang],
                            );
                        }
                    }
                    MPV_EVENT_END_FILE => {
                        event_core.buffering.store(false, Ordering::Relaxed);
                        if ev_ref.error < 0 {
                            if let Ok(mut err) = event_core.last_error.lock() {
                                *err = Some(format!("Playback error ({})", ev_ref.error));
                            }
                        } else if event_core.active.load(Ordering::Relaxed) {
                            event_core.eof.store(true, Ordering::Relaxed);
                        }
                    }
                    _ => {}
                }
            }
        })
        .map_err(|e| format!("Failed to spawn mpv event thread: {e}"))?;

    *slot = Some(Arc::clone(&core));
    Ok(core)
}

fn ensure_gtk_overlay(app: &tauri::AppHandle, core: &Arc<MpvCore>, visible: bool) -> Result<(), String> {
    let win = app
        .get_webview_window("main")
        .ok_or_else(|| "Main window not found".to_string())?;

    if core.gl_area_attached.load(Ordering::Acquire) {
        let gl_weak = core.gl_area_ptr.lock().ok().and_then(|g| g.clone());
        let wv_weak = core.webview_ptr.lock().ok().and_then(|g| g.clone());
        if let (Some(gl_weak), Some(wv_weak)) = (gl_weak, wv_weak) {
            glib::idle_add_once(move || {
                if let Some(area) = gl_weak.upgrade() {
                    area.set_visible(visible);
                    if visible {
                        area.queue_render();
                    }
                }
                if let Some(wv) = wv_weak.upgrade() {
                    let bg = if visible {
                        gdk::RGBA::new(0.0, 0.0, 0.0, 0.0)
                    } else {
                        gdk::RGBA::new(0.0314, 0.0353, 0.0392, 1.0)
                    };
                    wv.set_background_color(&bg);
                }
            });
            return Ok(());
        }
    }

    let core_init = Arc::clone(core);
    win.with_webview(move |wv| {
        let webview = wv.inner();

        if !core_init.gl_area_attached.swap(true, Ordering::AcqRel) {
            if let Some(parent) = webview.parent().and_then(|p| p.downcast::<gtk::Container>().ok()) {
                let overlay = gtk::Overlay::new();
                overlay.set_hexpand(true);
                overlay.set_vexpand(true);

                let gl_area = gtk::GLArea::new();
                gl_area.set_hexpand(true);
                gl_area.set_vexpand(true);
                gl_area.set_auto_render(false);
                gl_area.set_has_alpha(false);
                gl_area.set_use_es(false);

                let core_realize = Arc::clone(&core_init);
                gl_area.connect_realize(move |area| {
                    area.make_current();
                    if let Some(err) = area.error() {
                        if let Ok(mut e) = core_realize.last_error.lock() {
                            *e = Some(format!("GLArea error: {err}"));
                        }
                        return;
                    }
                    let mut rc_guard = match core_realize.render_ctx.lock() {
                        Ok(g) => g,
                        Err(_) => return,
                    };
                    if rc_guard.is_some() {
                        return;
                    }

                    let api = c"opengl".as_ptr() as *mut c_void;
                    let mut init_params = MpvOpenGlInitParams {
                        get_proc_address: Some(mpv_get_proc_address),
                        get_proc_address_ctx: ptr::null_mut(),
                    };
                    let mut params = [
                        MpvRenderParam {
                            type_: MPV_RENDER_PARAM_API_TYPE,
                            data: api,
                        },
                        MpvRenderParam {
                            type_: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                            data: &mut init_params as *mut MpvOpenGlInitParams as *mut c_void,
                        },
                        MpvRenderParam {
                            type_: MPV_RENDER_PARAM_INVALID,
                            data: ptr::null_mut(),
                        },
                    ];

                    let mut ctx: *mut MpvRenderContext = ptr::null_mut();
                    let rc = unsafe {
                        (core_realize.lib.mpv_render_context_create)(
                            &mut ctx,
                            core_realize.handle,
                            params.as_mut_ptr(),
                        )
                    };
                    if rc < 0 || ctx.is_null() {
                        if let Ok(mut e) = core_realize.last_error.lock() {
                            *e = Some(format!("mpv_render_context_create failed ({rc})"));
                        }
                        return;
                    }

                    let core_ptr = Arc::as_ptr(&core_realize) as *mut c_void;
                    unsafe {
                        (core_realize.lib.mpv_render_context_set_update_callback)(
                            ctx,
                            Some(on_mpv_render_update),
                            core_ptr,
                        );
                    }
                    *rc_guard = Some(ctx as usize);
                    area.queue_render();
                });

                let core_unrealize = Arc::clone(&core_init);
                gl_area.connect_unrealize(move |area| {
                    area.make_current();
                    if let Ok(mut rc_guard) = core_unrealize.render_ctx.lock() {
                        if let Some(ctx_addr) = rc_guard.take() {
                            let ctx = ctx_addr as *mut MpvRenderContext;
                            unsafe {
                                (core_unrealize.lib.mpv_render_context_set_update_callback)(
                                    ctx,
                                    None,
                                    ptr::null_mut(),
                                );
                                (core_unrealize.lib.mpv_render_context_free)(ctx);
                            }
                        }
                    }
                });

                let core_render = Arc::clone(&core_init);
                gl_area.connect_render(move |area, _gl_ctx| {
                    let ctx_addr = core_render
                        .render_ctx
                        .lock()
                        .ok()
                        .and_then(|g| *g);
                    let Some(ctx_addr) = ctx_addr else {
                        return glib::Propagation::Proceed;
                    };
                    let ctx = ctx_addr as *mut MpvRenderContext;

                    let mut fbo_id: c_int = 0;
                    if let Some(gl_get_integerv) = gl_procs().gl_get_integerv {
                        unsafe { gl_get_integerv(GL_FRAMEBUFFER_BINDING, &mut fbo_id) };
                    }
                    let scale = area.scale_factor().max(1);
                    let w = (area.allocated_width() * scale).max(1);
                    let h = (area.allocated_height() * scale).max(1);

                    let mut fbo = MpvOpenGlFbo {
                        fbo: fbo_id,
                        w,
                        h,
                        internal_format: 0,
                    };
                    let mut flip_y: c_int = 1;
                    let mut params = [
                        MpvRenderParam {
                            type_: MPV_RENDER_PARAM_OPENGL_FBO,
                            data: &mut fbo as *mut MpvOpenGlFbo as *mut c_void,
                        },
                        MpvRenderParam {
                            type_: MPV_RENDER_PARAM_FLIP_Y,
                            data: &mut flip_y as *mut c_int as *mut c_void,
                        },
                        MpvRenderParam {
                            type_: MPV_RENDER_PARAM_INVALID,
                            data: ptr::null_mut(),
                        },
                    ];

                    unsafe {
                        (core_render.lib.mpv_render_context_render)(ctx, params.as_mut_ptr());
                    }
                    glib::Propagation::Stop
                });

                parent.remove(&webview);
                overlay.add(&gl_area);
                overlay.add_overlay(&webview);
                if let Some(gtk_box) = parent.downcast_ref::<gtk::Box>() {
                    gtk_box.pack_start(&overlay, true, true, 0);
                } else {
                    parent.add(&overlay);
                }
                overlay.show();
                webview.show();
                gl_area.set_visible(visible);

                if let Ok(mut g) = core_init.gl_area_ptr.lock() {
                    *g = Some(glib::SendWeakRef::from(gl_area.downgrade()));
                }
                if let Ok(mut g) = core_init.webview_ptr.lock() {
                    *g = Some(glib::SendWeakRef::from(webview.downgrade()));
                }
            }
        }

        let bg = if visible {
            gdk::RGBA::new(0.0, 0.0, 0.0, 0.0)
        } else {
            gdk::RGBA::new(0.0314, 0.0353, 0.0392, 1.0)
        };
        webview.set_background_color(&bg);
    })
    .map_err(|e| format!("with_webview failed: {e}"))?;

    Ok(())
}

pub fn play(app: &tauri::AppHandle, req: MpvEmbedPlayRequest) -> Result<(), String> {
    let core = ensure_core()?;
    core.active.store(true, Ordering::Release);
    core.eof.store(false, Ordering::Release);
    core.buffering.store(true, Ordering::Release);
    if let Ok(mut err) = core.last_error.lock() {
        *err = None;
    }
    if let Ok(mut subs) = core.pending_subtitles.lock() {
        *subs = req.subtitles.unwrap_or_default();
    }

    ensure_gtk_overlay(app, &core, true)?;

    if let Some(vol) = req.volume {
        let _ = mpv_set_prop(core.lib, core.handle, "volume", &format!("{:.1}", vol.clamp(0.0, 200.0)));
    }
    if let Some(speed) = req.speed {
        let _ = mpv_set_prop(core.lib, core.handle, "speed", &format!("{:.2}", speed.clamp(0.25, 4.0)));
    }
    if let Some(title) = req.title.as_deref() {
        let _ = mpv_set_prop(core.lib, core.handle, "force-media-title", title);
    }
    if let Some(pos) = req.start_position {
        if pos > 1.0 {
            let _ = mpv_set_prop(core.lib, core.handle, "start", &format!("{:.1}", pos));
        } else {
            let _ = mpv_set_prop(core.lib, core.handle, "start", "none");
        }
    } else {
        let _ = mpv_set_prop(core.lib, core.handle, "start", "none");
    }

    let _ = mpv_set_prop(core.lib, core.handle, "pause", "no");
    mpv_cmd(core.lib, core.handle, &["loadfile", &req.url, "replace"])?;
    Ok(())
}

pub fn stop(app: &tauri::AppHandle) -> Result<(), String> {
    let core = {
        let slot = core_slot().lock().map_err(|_| "mpv_embed lock poisoned")?;
        slot.clone()
    };
    if let Some(core) = core {
        core.active.store(false, Ordering::Release);
        core.buffering.store(false, Ordering::Release);
        let _ = mpv_cmd(core.lib, core.handle, &["stop"]);
        let _ = ensure_gtk_overlay(app, &core, false);
    }
    Ok(())
}

pub fn command(action: &str, value: Option<serde_json::Value>) -> Result<(), String> {
    let core = {
        let slot = core_slot().lock().map_err(|_| "mpv_embed lock poisoned")?;
        slot.clone().ok_or_else(|| "libmpv player not initialized".to_string())?
    };

    match action {
        "toggle_pause" => mpv_cmd(core.lib, core.handle, &["cycle", "pause"]),
        "set_pause" => {
            let paused = value.as_ref().and_then(|v| v.as_bool()).unwrap_or(true);
            mpv_set_prop(core.lib, core.handle, "pause", if paused { "yes" } else { "no" })
        }
        "seek" => {
            let pos = value.as_ref().and_then(|v| v.as_f64()).unwrap_or(0.0).max(0.0);
            mpv_cmd(core.lib, core.handle, &["seek", &format!("{pos:.3}"), "absolute"])
        }
        "seek_relative" => {
            let delta = value.as_ref().and_then(|v| v.as_f64()).unwrap_or(0.0);
            mpv_cmd(core.lib, core.handle, &["seek", &format!("{delta:.3}"), "relative"])
        }
        "set_volume" => {
            let vol = value.as_ref().and_then(|v| v.as_f64()).unwrap_or(100.0).clamp(0.0, 200.0);
            mpv_set_prop(core.lib, core.handle, "volume", &format!("{vol:.1}"))
        }
        "set_mute" => {
            let muted = value.as_ref().and_then(|v| v.as_bool()).unwrap_or(false);
            mpv_set_prop(core.lib, core.handle, "mute", if muted { "yes" } else { "no" })
        }
        "set_speed" => {
            let speed = value.as_ref().and_then(|v| v.as_f64()).unwrap_or(1.0).clamp(0.25, 4.0);
            mpv_set_prop(core.lib, core.handle, "speed", &format!("{speed:.2}"))
        }
        "set_audio" => {
            let aid = value.as_ref().and_then(|v| v.as_i64()).unwrap_or(1);
            mpv_set_prop(core.lib, core.handle, "aid", &aid.to_string())
        }
        "set_subtitle" => {
            if let Some(sid) = value.as_ref().and_then(|v| v.as_i64()) {
                let _ = mpv_set_prop(core.lib, core.handle, "sub-visibility", "yes");
                mpv_set_prop(core.lib, core.handle, "sid", &sid.to_string())
            } else {
                mpv_set_prop(core.lib, core.handle, "sid", "no")
            }
        }
        "set_sub_visible" => {
            let vis = value.as_ref().and_then(|v| v.as_bool()).unwrap_or(true);
            mpv_set_prop(core.lib, core.handle, "sub-visibility", if vis { "yes" } else { "no" })
        }
        "add_subtitle" => {
            let url = value
                .as_ref()
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing subtitle url".to_string())?;
            mpv_cmd(core.lib, core.handle, &["sub-add", url, "select"])
        }
        "load_url" => {
            let url = value
                .as_ref()
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing stream url".to_string())?;
            core.buffering.store(true, Ordering::Release);
            core.eof.store(false, Ordering::Release);
            mpv_cmd(core.lib, core.handle, &["loadfile", url, "replace"])
        }
        "set_aspect" => {
            let mode = value.as_ref().and_then(|v| v.as_str()).unwrap_or("contain");
            match mode {
                "cover" => {
                    let _ = mpv_set_prop(core.lib, core.handle, "keepaspect", "yes");
                    mpv_set_prop(core.lib, core.handle, "panscan", "1.0")
                }
                "fill" => {
                    let _ = mpv_set_prop(core.lib, core.handle, "panscan", "0.0");
                    mpv_set_prop(core.lib, core.handle, "keepaspect", "no")
                }
                _ => {
                    let _ = mpv_set_prop(core.lib, core.handle, "panscan", "0.0");
                    mpv_set_prop(core.lib, core.handle, "keepaspect", "yes")
                }
            }
        }
        "set_color" => {
            if let Some(obj) = value.as_ref().and_then(|v| v.as_object()) {
                let map_pct = |key: &str| -> Option<i64> {
                    obj.get(key)
                        .and_then(|v| v.as_f64())
                        .map(|n| (n - 100.0).round().clamp(-100.0, 100.0) as i64)
                };
                if let Some(b) = map_pct("brightness") {
                    let _ = mpv_set_prop(core.lib, core.handle, "brightness", &b.to_string());
                }
                if let Some(c) = map_pct("contrast") {
                    let _ = mpv_set_prop(core.lib, core.handle, "contrast", &c.to_string());
                }
                if let Some(s) = map_pct("saturation") {
                    let _ = mpv_set_prop(core.lib, core.handle, "saturation", &s.to_string());
                }
            }
            Ok(())
        }
        other => Err(format!("Unknown libmpv command: {other}")),
    }
}

pub fn get_state() -> BuiltinMpvState {
    let available = is_available();
    let core = core_slot().lock().ok().and_then(|g| g.clone());
    let Some(core) = core else {
        return BuiltinMpvState {
            available,
            volume: 100.0,
            speed: 1.0,
            sub_visible: true,
            ..Default::default()
        };
    };

    let active = core.active.load(Ordering::Acquire);
    let paused = mpv_get_flag(core.lib, core.handle, "pause").unwrap_or(false);
    let cache_paused = mpv_get_flag(core.lib, core.handle, "paused-for-cache").unwrap_or(false);
    let buffering = core.buffering.load(Ordering::Acquire) || cache_paused;
    let eof = core.eof.load(Ordering::Acquire)
        || mpv_get_flag(core.lib, core.handle, "eof-reached").unwrap_or(false);
    let position = mpv_get_f64(core.lib, core.handle, "time-pos").unwrap_or(0.0);
    let duration = mpv_get_f64(core.lib, core.handle, "duration").unwrap_or(0.0);
    let volume = mpv_get_f64(core.lib, core.handle, "volume").unwrap_or(100.0);
    let muted = mpv_get_flag(core.lib, core.handle, "mute").unwrap_or(false);
    let speed = mpv_get_f64(core.lib, core.handle, "speed").unwrap_or(1.0);
    let sub_visible = mpv_get_flag(core.lib, core.handle, "sub-visibility").unwrap_or(true);
    let current_aid = mpv_get_i64(core.lib, core.handle, "aid");
    let current_sid = mpv_get_i64(core.lib, core.handle, "sid");
    let error = core.last_error.lock().ok().and_then(|g| g.clone());

    let mut audio_tracks = Vec::new();
    let mut subtitle_tracks = Vec::new();
    if let Some(count) = mpv_get_i64(core.lib, core.handle, "track-list/count") {
        for i in 0..count.min(64) {
            let kind = mpv_get_string(core.lib, core.handle, &format!("track-list/{i}/type"))
                .unwrap_or_default();
            if kind != "audio" && kind != "sub" {
                continue;
            }
            let id = mpv_get_i64(core.lib, core.handle, &format!("track-list/{i}/id")).unwrap_or(0);
            let title = mpv_get_string(core.lib, core.handle, &format!("track-list/{i}/title"))
                .unwrap_or_default();
            let lang = mpv_get_string(core.lib, core.handle, &format!("track-list/{i}/lang"))
                .unwrap_or_default();
            let selected =
                mpv_get_flag(core.lib, core.handle, &format!("track-list/{i}/selected"))
                    .unwrap_or(false);
            let item = MpvTrackItem {
                id,
                kind: kind.clone(),
                title: if title.is_empty() {
                    if lang.is_empty() {
                        format!("Track {id}")
                    } else {
                        lang.to_uppercase()
                    }
                } else {
                    title
                },
                lang,
                selected,
            };
            if kind == "audio" {
                audio_tracks.push(item);
            } else {
                subtitle_tracks.push(item);
            }
        }
    }

    BuiltinMpvState {
        available,
        active,
        paused,
        buffering,
        eof,
        position,
        duration,
        volume,
        muted,
        speed,
        sub_visible,
        current_aid,
        current_sid,
        audio_tracks,
        subtitle_tracks,
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libmpv_loads_and_initializes_core() {
        assert!(is_available(), "libmpv.so.2 should be loadable on this system");
        let core = ensure_core().expect("ensure_core should initialize libmpv");
        assert!(!core.handle.is_null());
        let st = get_state();
        assert!(st.available);
        assert!(!st.active);
        assert_eq!(st.error, None);
    }
}
