# Testing V2.3.0 Phase 1

## Automated (`cargo test`)
Run on Linux with a local test server; HLS/DASH tests use FFmpeg 6.1 to generate real streams. FFmpeg tests need `bin\ffmpeg.exe` (or `bin/ffmpeg`) next to the project and `ffprobe` on PATH, otherwise they print `SKIPPED`.

| Case | Result in this build |
|---|---|
| 1 direct MP4, parallel ranges, byte-exact | passed |
| 2 WebM identified by content | passed |
| 3 extensionless direct URL (`getvid?evid=...`) | passed |
| 4 HLS master (resolution choice, separate audio merged) | passed |
| 5 HLS media playlist (AES-128, `proxy?data=...` style URL) | passed |
| 6 DASH MPD (real FFmpeg-generated, merged) | passed |
| 7 separate video and audio tracks | passed (HLS and DASH) |
| 8 different resolutions (cap picks smaller rendition) | passed |
| 9 interrupted download then resume (only unfinished chunks requested) | passed |
| 10 server without Range support, and a server that lies about ranges | passed |
| 11 failed segment retry and flaky chunk retry | passed |
| 12 missing Referer reported, forwarding it works | passed |
| 13 expired URL message, query string never shown | passed |
| DRM HLS and DASH refused, nothing downloaded | passed |
| truncated file never published | passed |
| direct audio converted to MP3 | passed |

## Not tested in this build
- Windows: no `cargo check --target x86_64-pc-windows-*` was possible here (no Windows target in this environment). The Windows-specific code is the `seek_write` helper in `http.rs`. Please run `cargo build --release` on Windows.
- 14 YouTube, 15 playlist, 16 yt-dlp MP3 conversion, 17 context-menu download, 18 popup download: these need yt-dlp, the network and a browser. Their code paths were not changed, the existing unit tests still pass, but they were **not run end to end**. Please repeat your usual checks.
- Real websites (no live testing). Real CDN behaviour may differ from the test server.

## Manual checks on Windows
1. Build, start the app, download a direct MP4 from a site you may download from, and watch the status line: it should say "MP4 video detected ... using the built-in downloader".
2. Start a large direct download, close the app mid-way, start the same link again: it should resume from `.temp\resume-...`.
3. `set YTDOWNLOADER_ENGINE=ytdlp` and repeat to compare with the old behaviour.

## Phase 2 extension and request-context checks

The Phase 2 attempt adds optional browser User-Agent forwarding and more extensionless endpoint discovery. On Windows, reload the unpacked extension and rebuild the desktop app from the same source before testing.

1. Open a non-DRM site whose player uses an embedded iframe or an extensionless `/proxy?...` or `/getvid?...` endpoint.
2. Start playback and wait for the media request to occur.
3. Open the in-player picker. Confirm the selected candidate is from the active player/frame, not a `.ts`/`.m4s` segment or unrelated API request.
4. Choose Best, 1080p, or 720p and start the download.
5. If the request requires browser headers, confirm the app uses the observed Referer/Origin/User-Agent. The extension deliberately does not forward cookies or Authorization headers.
6. Repeat with the video context menu and verify the same selected source works.
7. Test normal YouTube video, playlist, MP3 extraction, and direct MP4 to check for regressions.

If a URL still fails while Ghost Downloader succeeds, collect the page URL, the selected media hostname/path with query tokens removed, and the complete YTDownloader error. Do not export cookies, signed query strings, or authorization headers.
