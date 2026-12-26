# Yoink v1.0.0

## What's New
- Rebranded from Flux to **Yoink — Video Downloader** (`v1.0.0`) with new logo and dark/light theme.
- **Parallel Fetching**: Up to 10 links can be fetched concurrently in the queue with live status.
- **Playlist Folders & Resume**: Playlists save into `<Playlist Name>/` and skip already-downloaded videos.
- **Smart Network Mode & Retry**: Automatically throttles parallel threads on low speeds and retries 10 times every 30 seconds on network loss.
- **Clipboard Auto-Download**: Copied YouTube links auto-download with Smart Mode settings when clipboard watching is enabled.
- **System Tray & Temp Cleanup**: Background tray icon (`Open` / `Exit`), per-video `.flux_temp` cleanup, and full process/temp cleanup on exit.
- **About & Update Notes**: Checks GitHub Releases & `version.md` 1 minute after launch.
