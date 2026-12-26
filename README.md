# Yoink — Video Downloader

A fast, modern Windows desktop YouTube & media video downloader built with **Tauri v2**, **Rust**, **Tokio**, **SQLite**, **yt-dlp**, and **FFmpeg**.

## Features

- **Smart Mode & Parallel Fetching**: Paste multiple links at once—up to 10 metadata fetches run in parallel in the queue, auto-downloading with your Smart Mode defaults or prompting for quality.
- **Playlist Support**: Downloads playlists into a dedicated `<Playlist Name>` subfolder and automatically skips videos already downloaded on disk.
- **Smart Network Mode & Auto-Retry**: Monitors download speed to pause extra threads during network slowdowns and automatically retries up to 10 times (every 30s) with a live countdown when offline.
- **Clipboard Auto-Download**: When *Watch the clipboard* is enabled, copied YouTube links automatically start downloading using your Smart Mode settings.
- **Subtitles & Format Controls**: Choose between **Separate** (`.srt`/`.vtt`) or **Embed with video** subtitles, plus customizable video/audio output formats.
- **System Tray & Clean Temp Handling**: Minimizes to the Windows system tray (`Open` / `Exit`) when background mode is enabled; cleans up per-video `.flux_temp` folders on completion and all child processes/temp files on full exit.
- **Auto Update Notes**: Checks [GitHub Releases](https://github.com/santhanam-15/yoink/releases) and `version.md` 1 minute after launch and displays release notes in-app.

## Installation

Download from [Releases](https://github.com/santhanam-15/yoink/releases):
- **Installer**: `Yoink_1.0.0_x64-setup.exe` (Windows x64 NSIS installer)
- **Portable**: `Yoink-Portable.exe` (single-file portable bundle including `yoink.exe`, `WebView2Loader.dll`, `yt-dlp.exe`, `ffmpeg.exe`, and `ffprobe.exe`)

## Project Structure

- `frontend/` — Single-file HTML/CSS/JS UI (`index.html`) + `logo.png`
- `src-tauri/` — Rust backend:
  - `commands/` — Tauri IPC command handlers
  - `core/` — Shared DTOs, `AppState`, validation, and typed events
  - `extractor/` — `ExtractorProvider` trait + `YtDlpProvider`
  - `downloader/` — Queue, parallel scheduler, smart network monitor, retry loop, progress parser
  - `media/` — FFmpeg locator, transcoding/remuxing, subtitle handling
  - `network/` — Shared aggregate `BandwidthManager`
  - `storage/` — Bundled SQLite persistence & startup recovery
  - `integrations/` — Clipboard URL monitor

## Development & Build

Run Rust unit tests:
```powershell
$env:CARGO_TARGET_DIR="D:/yoink-target"
cd src-tauri
cargo test
```

Run in desktop dev mode:
```powershell
$env:CARGO_TARGET_DIR="D:/yoink-target"
npx tauri dev
```

Build release executable & Windows NSIS installer:
```powershell
$env:CARGO_TARGET_DIR="D:/yoink-target"
npm run tauri build
```
