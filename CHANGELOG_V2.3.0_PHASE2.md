# YTDownloader V2.3.0 — Phase 2 implementation notes

This build continues directly from the supplied Phase 1 archive. It does not replace the native HTTP, HLS, DASH, segment, resume, or `.temp` engine modules.

## Changes in this Phase 2 attempt

### Browser request-context forwarding
- The extension now observes the browser's actual `Referer`, `Origin`, and `User-Agent` for media and XHR requests.
- Only these three non-secret headers are retained. `Cookie`, `Authorization`, `Proxy-Authorization`, and arbitrary request headers are never captured or forwarded.
- The desktop bridge validates and bounds the optional User-Agent value.
- The native HTTP probe, direct-file downloader, HLS/DASH manifest requests, segment requests, and yt-dlp invocation use the captured User-Agent when supplied. Existing default behavior remains when it is absent.
- Candidate-specific request context is preferred over the top-level page URL, which matters for embedded players and cross-origin CDNs.

### More extensionless endpoint discovery
- XHR endpoints with media-like URL patterns (`proxy`, `getvid`, `manifest`, `stream`, `video`, `m3u8`, `mpd`, etc.) are now retained as low-confidence candidates.
- The app still inspects the actual response bytes before selecting a native download engine. A matching URL pattern alone does not make an endpoint a media file.
- Response headers with a media filename in `Content-Disposition` are accepted even when the MIME type is generic.
- Candidate metadata is merged across request and response observation, including the original request context.
- The floating picker filters segment-only URLs and now includes a maximum quality choice (Best, 1080p, 720p) for the selected source.
- An opaque playlist fallback is normalized to `hls` or `dash`; it no longer sends the unsupported generic `manifest` kind to the desktop bridge.

### Compatibility and safety
- The existing extension ID, bridge port, API version, yt-dlp extractor flow, playlists, and output folder behavior are retained.
- The extension manifest version is updated to 2.3.0.
- DRM detection/refusal in the Phase 1 engine is unchanged. This phase does not attempt to bypass DRM or extract protected keys.

## Validation performed for this archive
- Node syntax checks for all extension JavaScript files.
- JSON parse validation for `extension/manifest.json`.
- Static source consistency checks for the new optional `user_agent` field and `NetOptions` constructor call sites.

## Not independently validated
- Rust compilation and `cargo test` were not run because Cargo/rustc are not installed in the editing environment.
- No live website download was performed. Browser-specific behavior, CDN header requirements, and real stream compatibility still require Windows/Chrome testing.
- N_m3u8DL-RE is not bundled or invoked in this build. It should be integrated only after its exact release CLI and redistribution terms are verified; the Phase 1 built-in HLS/DASH engine remains the stream fallback.

## Windows test plan
1. Build with `cargo test` and `cargo build --release` on the Windows development machine.
2. Reload the unpacked `extension` folder in Chrome/Edge and restart YTDownloader.
3. Test the same non-DRM URLs that Ghost Downloader can download. Start playback first, wait for the player to load, then use the in-player picker or right-click video menu.
4. In the picker, compare candidates and try Best, 1080p, and 720p.
5. If a site still fails, record the exact page URL, selected candidate hostname/path (redact query tokens), the app's complete error message, and whether Ghost Downloader succeeds. Do not share signed query strings, cookies, or authorization headers.
6. Repeat YouTube single-video, YouTube playlist, MP3, and direct MP4 tests to check for regressions.
