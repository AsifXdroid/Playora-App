<div align="center">
  <img src="src/assets/playora-logo.webp" alt="Playora Logo" width="88" />
  <h1>Playora</h1>
  <p>
    <strong>Cross-platform streaming, torrent playback, Live TV, and offline media app built with Tauri 2, React, Rust, and Android Media3.</strong>
  </p>
  <p>
    <img src="https://img.shields.io/badge/version-1.0.4-white?style=flat-square" alt="Version 1.0.4" />
    <img src="https://img.shields.io/badge/Tauri-2.x-24C8DB?style=flat-square&logo=tauri&logoColor=white" alt="Tauri 2" />
    <img src="https://img.shields.io/badge/React-18-61DAFB?style=flat-square&logo=react&logoColor=black" alt="React 18" />
    <img src="https://img.shields.io/badge/Rust-1.92%2B-000000?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
    <img src="https://img.shields.io/badge/Platforms-Linux%20%7C%20Windows%20%7C%20Android-34D399?style=flat-square" alt="Platforms" />
  </p>
</div>

---

## Overview

Playora brings unified search, multi-provider streaming with automatic fallback, in-app torrent streaming, Live TV (M3U/M3U8), and offline downloads into a single Liquid Glass interface across **Linux (Wayland & X11)**, **Windows**, and **Android**.

## Key Features

### Built-in In-App Video Player
- **Desktop (Linux Wayland/X11 & Windows):**
  - Full-window HTML5 `<video>` player powered by **`hls.js`** (HLS `.m3u8`), **`dashjs`** (MPEG-DASH `.mpd`), and **`LocalStreamProxy`** (`src-tauri/src/stream_proxy.rs`).
  - **On-the-fly FFmpeg remuxing & probing:** Automatically probes MKV/AVI/TS streams via `ffprobe` and remuxes containers/audio (AC-3, E-AC-3, DTS, TrueHD → AAC) via `ffmpeg` with seek support, audio track switching, and embedded subtitle extraction.
  - **Customisable UI:** Choose accent colors (`White`, `Sky`, `Amber`, `Rose`, `Emerald`), control bar themes (`Liquid Glass`, `Minimal`, `Solid`), seek step (`5s`–`30s`), aspect ratio (`Fit`, `Zoom`, `Fill`), video filters (Brightness, Contrast, Saturation), and subtitle styles (`Default`, `Yellow`, `Boxed`, `Cinema`).
  - **Audio Boost & Extras:** Web Audio `GainNode` volume boost up to **200%**, Picture-in-Picture, true OS fullscreen, auto-next episode countdown, and one-click external **`mpv`** / **`vlc`** fallback.
- **Android:**
  - Native **Media3 / ExoPlayer** (`PlayerActivity.kt`) with Jellyfin FFmpeg audio decoder extension, Picture-in-Picture, swipe brightness & volume boost gestures, track/quality switching, and auto-next episode.

### Streaming, Torrents & Live TV
- **Unified Search & Browse:** Aggregates MovieBox, 4KHDHub, Dramachi, and Stremio addons (`moviebox-core`) with automatic provider switching when a source only has a 15-minute preview or no streams.
- **In-App Torrent Streaming:** Powered by `librqbit` (`src-tauri/src/torrent_stream.rs`) with sequential piece prioritization and Wi-Fi-only gating on cellular connections.
- **Live TV:** Import `.m3u` / `.m3u8` playlists and watch channels directly in the built-in player.
- **Downloads & Offline Library:** Resumable background downloads (with Android foreground service) and an offline library playable directly via HTTP Range streaming.
- **Watch History & Favorites:** Tracks progress across episodes and movies with Continue Watching and Favorites shelves.

---

## Preview & Architecture

```mermaid
flowchart LR
    UI["React + Tailwind + Liquid Glass UI"] -->|"Tauri Commands / Events"| Core["Rust Backend (src-tauri + moviebox-core)"]
    Core -->|"HTTP Range / HLS / DASH / FFmpeg Remux"| Proxy["LocalStreamProxy (127.0.0.1)"]
    Proxy -->|"Desktop Built-in"| WebPlayer["HTML5 + hls.js + dashjs Player"]
    Proxy -->|"Android Built-in"| AndroidPlayer["Media3 / ExoPlayer (PlayerActivity.kt)"]
    Core -->|"Optional Fallback"| External["MPV / VLC"]
    Core -->|"Magnet Streams"| Torrent["librqbit Engine"]
```

> **Tip:** Add screenshots or GIFs of the Home, Detail, and Player views under `docs/previews/` and link them here to showcase the UI on GitHub.

---

## Desktop Player Keyboard Shortcuts

| Key | Action |
| :--- | :--- |
| `Space` / `K` | Play / Pause |
| `←` / `→` or `J` / `L` | Seek backward / forward (configurable step) |
| `↑` / `↓` | Volume up / down (up to 200%) |
| `M` | Mute / Unmute |
| `F` | Toggle OS Fullscreen |
| `C` | Toggle Captions |
| `[` / `]` | Decrease / Increase playback speed |
| `Esc` | Close settings, exit fullscreen, or close player |

---

## Getting Started (Development)

### Prerequisites
- **Node.js** 20+ & **npm**
- **Rust** toolchain (`1.92.0+` recommended)
- **Linux system dependencies** (for Tauri / WebKitGTK):
  - Arch / CachyOS: `webkit2gtk-4.1`, `gtk3`, `ffmpeg` (optional, for MKV/AC-3/DTS remuxing in the built-in player)
  - Ubuntu / Debian: `libwebkit2gtk-4.1-dev`, `libappindicator3-dev`, `librsvg2-dev`, `patchelf`, `ffmpeg`
- **Android builds:** Android SDK, NDK `r26d`, Java 17, and Rust target `aarch64-linux-android`

### Run in Development

```bash
npm ci
npm run tauri dev
```

### Build Production Bundles

```bash
# Desktop (AppImage / deb / exe)
npm run tauri build

# Android APK (arm64)
npm run tauri android build -- --target aarch64 --apk
```

### Run Checks & Tests

```bash
# Frontend typecheck + production bundle
npm run build

# Rust backend unit tests
cd src-tauri && cargo test
```

---

## Preview & Release Channels

- **Preview APKs (`muse` branch):** Every push to `muse` triggers `.github/workflows/android-preview.yml`, building a signed preview APK (`VITE_MOVIEBOX_PREVIEW=1`) uploaded as a GitHub Actions workflow artifact. Preview builds include the **Tester previews** section in Settings for in-app preview updates.
- **Desktop & Stable Releases:** Handled by `.github/workflows/desktop-release.yml` and `.github/workflows/android-release.yml`.

---

## Project Structure

```text
Playora-App/
├── src/                        # React + TypeScript frontend
│   ├── App.tsx                 # Main app shell, navigation, detail & settings views
│   ├── api/moviebox.ts         # Tauri IPC bindings
│   └── components/
│       ├── BuiltinVideoPlayer.tsx  # Customisable desktop HTML5/HLS/DASH/FFmpeg player
│       ├── LiquidGlass.tsx     # Liquid Glass surface component
│       └── ...
├── src-tauri/                  # Tauri 2 Rust backend & Android native layer
│   ├── src/lib.rs              # Tauri commands & playback routing
│   ├── src/stream_proxy.rs     # Local HTTP proxy, Range server, FFmpeg remux/probe, VTT converter
│   ├── src/torrent_stream.rs   # librqbit in-app torrent streaming server
│   └── gen/android/            # Android Kotlin plugin & ExoPlayer PlayerActivity
├── moviebox-core/              # Core Rust library (providers, matcher, downloader, history)
└── docs/                       # Architecture & player notes
```

---

## License

See [src/assets/apache-2.0.txt](src/assets/apache-2.0.txt) and the in-app **Settings → About → Licences** section for third-party licence details.
