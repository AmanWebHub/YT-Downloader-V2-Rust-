# YTDownloader V2.3.0 — Advanced Stream Engine (Phase 1 of 2)

Phase 1 adds the engine layer. Phase 2 (extension picker, N_m3u8DL-RE, settings UI) is not in this build.

## What is new

### Content-aware link identification (`sniff.rs`, `route.rs`)
- For extension-supplied media URLs the app makes **one bounded request** (`Range: bytes=0-65535`, never more than 64 KB read) and decides from the **bytes**, not the extension or `Content-Type`.
- Recognises HLS (`#EXTM3U`), DASH (`<MPD`), Smooth Streaming (reported, not downloaded), MP4/fMP4, WebM, Matroska, MPEG-TS, MP3, Ogg, FLAC, FLV, WAV, plus web pages and JSON (expired or blocked links).
- `proxy?data=...` and `getvid?evid=...` style URLs therefore work when they really serve a manifest or a media file.

### Native Rust HTTP engine (`http.rs`)
- Parallel `Range` chunks (default 8 connections, 1-16), chunks pulled dynamically so faster connections take more.
- Parallel mode starts only after the server proved range support (`206` plus a matching `Content-Range`). Otherwise: sequential download. A server that lies about ranges is detected mid-download and the download restarts sequentially.
- Resume: a small state file in the per-download workspace records finished chunks; identity (size, ETag, Last-Modified) must match or the partial file is discarded.
- Retries with back-off (5 attempts); HTTP 429/503 reduce the number of active connections.
- The final file appears only after its size is validated (atomic rename). Failures keep the partial data.
- Direct media requested as audio is converted to MP3 with FFmpeg.

### HLS and DASH parsing (`hls.rs`, `dash.rs`, `manifest.rs`)
- HLS master and media playlists: resolution, bandwidth, codecs, frame rate, separate audio renditions and languages, subtitle track listing, byte ranges, fMP4 `EXT-X-MAP`, AES-128 with an HTTP(S) key.
- DASH (static, single period): `SegmentTemplate` (number/time/timeline), `SegmentList`, single-file `BaseURL`, separate audio/video, language, codecs, bandwidth, frame rate. XML DTDs are refused.
- **DRM is detected and refused** (Widevine, PlayReady, FairPlay, SAMPLE-AES, CENC `ContentProtection`). Nothing is downloaded and the message says so.

### Built-in stream engine (`segment.rs`, `stream_engine.rs`)
- Picks the track by the existing quality setting, downloads segments in parallel with per-segment retry and resume, decrypts AES-128 only when the server hands out the key normally, then merges video and audio with FFmpeg (`-c copy`) into MP4, or MKV when the codecs (VP8/VP9/Opus/Vorbis...) require it.
- A segment that answers with a web page is reported as an expired or blocked link.

### Routing (no regressions by design)
| Request | Engine |
|---|---|
| Page URLs, YouTube, playlists, everything not an extension media URL | yt-dlp, unchanged |
| Extension media URL, direct file | built-in HTTP engine; failures are reported, **no silent fallback** |
| Extension media URL, HLS/DASH | yt-dlp first (unchanged); if it fails and the stream is not DRM, the built-in stream engine is tried and the user is told |
| Web page / unknown / inspection failed | yt-dlp as before, with the reason shown |

`YTDOWNLOADER_ENGINE=ytdlp` switches the built-in engines off. `YTDOWNLOADER_CONNECTIONS=1..16` sets the connection count until the settings control arrives in Phase 2.

### Temporary files
- Intermediate data lives in `<download folder>/.temp/resume-<hash of URL>/`, locked per URL so two tasks cannot share it. It is deleted after success and kept after failure. Only files inside that folder are ever deleted.

### Diagnostics
- Specific messages for expired links, rejected requests (Referer/session), no-Range servers, interrupted downloads, invalid manifests, missing FFmpeg, FFmpeg failures, live streams and DRM.
- Error text never contains URL query strings (signed tokens) and no cookies are ever sent or logged.

## Not in this build (Phase 2)
- Extension changes (grouping, deduplication, iframe handling, User-Agent forwarding) and the IDM-style picker with audio/subtitle/container choices.
- N_m3u8DL-RE integration and bundling.
- Settings control for the connection count.
- Subtitle download (tracks are parsed and listed only).
- Live streams, multi-period DASH, Smooth Streaming.
- Cancel button (the engines honour a cancel flag; the UI does not expose one yet).

The extension and its manifest key are byte-for-byte unchanged; the bridge API stays at v6.

## Added dependencies
`ureq 2` (rustls, blocking HTTP, no async runtime), `url 2`, `roxmltree 0.20` (XML), `aes 0.8` and `cbc 0.1` (AES-128-CBC for HLS). No new external programs: FFmpeg and yt-dlp are used as before.

## Licensing notes
- Ghost Downloader 3.4.7 is GPL-3.0. It was read as a design reference only. **No Ghost Downloader code was copied or adapted**; the modules were written from the HTTP, HLS (RFC 8216) and DASH (ISO/IEC 23009-1) specifications. Ideas that informed the design: range splitting with a persisted progress record, retry/back-off, header forwarding, manifest-to-track modelling.
- Not implemented on purpose: Ghost's key-based decryption of DRM-protected streams and its browser-fingerprint-emulating proxy.
- New crates are permissively licensed (MIT/Apache-2.0); confirm with `cargo license` before distributing binaries.

## Tests
Run `cargo test`. 83 tests passed in this build (51 existing + 32 new), on Linux. New tests include a local test server and, for HLS/DASH, real streams generated with FFmpeg. See `TESTING_v2.3.0.md` for exactly what was and was not tested.
