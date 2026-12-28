<div align="center">
  <img src="src/assets/playora-logo.webp" alt="Playora Logo" width="88" />
  <h1>Playora</h1>
  <p>
    <strong>Minimal-dark Android streaming, torrent playback, and offline media app built with Tauri 2, React, Rust (<code>playora-core</code>), and Media3 / ExoPlayer.</strong>
  </p>
  <p>
    <img src="https://img.shields.io/badge/version-1.2.0-white?style=flat-square" alt="Version 1.2.0" />
    <img src="https://img.shields.io/badge/Tauri-2.x-24C8DB?style=flat-square&logo=tauri&logoColor=white" alt="Tauri 2" />
    <img src="https://img.shields.io/badge/React-19-61DAFB?style=flat-square&logo=react&logoColor=black" alt="React 19" />
    <img src="https://img.shields.io/badge/Rust-1.92%2B-000000?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
    <img src="https://img.shields.io/badge/Platform-Android-34D399?style=flat-square&logo=android&logoColor=white" alt="Android" />
  </p>
  <p>
    Looking for the dedicated <strong>Windows &amp; Linux</strong> desktop app? Check out <a href="https://github.com/AsifXdroid/Playora-Pc"><strong>AsifXdroid/Playora-Pc</strong></a>.
  </p>
</div>

---

## Overview

As of **`v1.2.0`**, **Playora-App** focuses on the **Android mobile experience** powered by the rebuilt **`playora-core`** Rust engine, a lightweight minimal-dark UI built for smooth scrolling even on low-spec devices, and native **Media3 / ExoPlayer** playback.

The **Windows & Linux** desktop client now lives in its own repository: [**AsifXdroid/Playora-Pc**](https://github.com/AsifXdroid/Playora-Pc).

## Key Features

### Native Android Playback
- **Media3 / ExoPlayer (`PlayerActivity.kt`):** Hardware-accelerated playback with Jellyfin FFmpeg audio decoder support, Picture-in-Picture, swipe brightness & volume gestures, track/quality switching, and auto-next episode.
- **Background Torrent Streaming:** Powered by `librqbit` (`src-tauri/src/torrent_stream.rs`) with sequential piece prioritization, background peer discovery, and Wi-Fi-only gating on cellular connections.
- **Resumable Offline Downloads:** Android foreground download service with option confirmation sheet (`DownloadSheet.tsx`), batch episode selection, and local HTTP Range playback.

### Smart Source Classification & Minimal-Dark UI
- **Cross-Provider Search & Auto-Switch:** Aggregates **MovieBox**, **4KHDHub**, **Dramachi**, and **Stremio / Torrentio addons** via `playora-core` with automatic provider fallback when a source only has a 15-minute preview or no streams.
- **Smart Source Picker (`src/redesign/smartPick.ts`):** Ranks Hindi audio first, scores quality (`4K`/`1080p`/`720p`) and file size (`1.5–5 GB` sweet spot), favors healthy torrent seeders, filters out MovieBox `[Preview]` clips, and excludes non-downloadable HLS/DASH manifests.
- **Source Folding (`src/redesign/components/SourceFolding.tsx`):** Pins the cross-provider **Best** release at the top, accounts for every provider (`checking` / `found` / `none`) without layout jumping, folds past 6 options, and hides files over `8 GB` behind `Show larger files`.
- **Fast Mobile-First Screens:** `Home` (hero + **Continue Watching**, **Trending**, **Movies**, **Series**, **Anime** rows + Explore grid), `Saved`, `Library` (History & Downloads), `Detail` (ambient poster-tinted hero with auto-loaded sources), and `Settings`.
- **Cache-First Loading:** Instant snapshot/poster caching tuned for low-RAM devices.

---

## Architecture

```mermaid
flowchart LR
    UI["React 19 + Minimal-Dark Mobile UI<br/>(src/redesign/)"] -->|"Tauri Commands / Events"| Core["Rust Backend<br/>(src-tauri + playora-core)"]
    Core -->|"HTTP Range / Proxy"| Proxy["LocalStreamProxy (127.0.0.1)"]
    Proxy -->|"Native Playback"| AndroidPlayer["Media3 / ExoPlayer<br/>(PlayerActivity.kt)"]
    Core -->|"Magnet Streams"| Torrent["librqbit Engine"]
```

---

## Getting Started (Development)

### Prerequisites
- **Node.js** 20+ & **npm**
- **Rust** toolchain (`1.92.0+` recommended) with `aarch64-linux-android` target
- **Android SDK**, **NDK**, and **JDK 17/21**

### Build & Test

```bash
# Install dependencies
npm ci

# Frontend typecheck + production bundle
npm run build

# Rust core unit tests (212 tests)
cd playora-core && cargo test

# Build Android APK (arm64)
npm run tauri android build -- --target aarch64 --apk
```

---

## Release & Preview Channels

- **Stable Android Releases (`main` / `v*` tags):** Published by `.github/workflows/android-release.yml` as `Playora-Android-<version>.apk` (mobile-only since `v1.2.0`).
- **Preview APKs (`muse` branch):** Built by `.github/workflows/android-preview.yml` as GitHub Actions workflow artifacts for tester previews.
- **PC Releases (Windows & Linux):** Moved to [**AsifXdroid/Playora-Pc**](https://github.com/AsifXdroid/Playora-Pc).

---

## Project Structure

```text
Playora-App/
├── src/
│   ├── App.tsx                       # Mobile app shell, navigation & background torrent pill
│   ├── api/moviebox.ts               # Tauri IPC bindings
│   ├── components/                   # PosterArt, WatchlistMorphButton, TorrentStatusWidgets
│   └── redesign/
│       ├── types.ts                  # Types & canonical isSeriesMedia()
│       ├── smartPick.ts              # Cross-provider scoring, preview & manifest filters
│       ├── components/               # SourceFolding, DownloadSheet, SqueezingDock, FilterPill, ...
│       └── screens/                  # Home, Browse, Detail, Saved, Library, Settings
├── src-tauri/
│   ├── src/lib.rs                    # Tauri commands & playback routing
│   ├── src/stream_proxy.rs           # Local HTTP proxy & Range server
│   ├── src/torrent_stream.rs         # librqbit in-app torrent streaming server
│   └── gen/android/                  # Android Kotlin plugin & Media3 ExoPlayer activity
├── playora-core/                     # Core Rust library (providers, matcher, cache, history)
└── .github/workflows/                # android-release.yml & android-preview.yml
```

---

## License

See [src/assets/apache-2.0.txt](src/assets/apache-2.0.txt) and the in-app **Settings → About → Licences** section for third-party licence details.
