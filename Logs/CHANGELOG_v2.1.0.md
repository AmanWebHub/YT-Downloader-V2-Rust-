# YTDownloader V2.1.0 — Universal Media Picker

## Added
- Added an IDM-style media selection panel to the floating player Download control on sites without a dedicated yt-dlp extractor.
- The panel lists detected direct media, HLS and DASH candidates and lets the user choose the source before sending it to the desktop app.
- Added response-header observation for media MIME types, including extensionless `video/*` and `audio/*` endpoints.
- Captures descriptive response metadata (MIME type, content length, content disposition and HTTP status) for candidate display and diagnostics.
- Deduplicates candidates and keeps recent per-tab/per-frame media context, with a bounded list and a two-minute lifetime.

## Preserved
- YouTube and configured yt-dlp-supported sites retain their existing page-URL extractor workflow, including playlists.
- Existing desktop bridge API v6, Rust download pipeline, `.temp` workspaces, Referer/Origin handling, and extension key are unchanged.
- No DRM bypass or protected-stream decryption is attempted.

## Limitations
- The picker shows sources observable by Chrome's extension APIs and the page's accessible media elements. It cannot guarantee discovery on every site.
- Resolution/bitrate variants inside HLS or DASH manifests are still selected/handled by yt-dlp/FFmpeg; this first picker version lists the manifest source rather than expanding every variant into a separate row.
- Response metadata is not a substitute for session cookies or other authentication. Existing request context forwarding remains unchanged.

## Validation
- JavaScript syntax checks and manifest JSON validation passed.
- ZIP integrity and project structure checks passed.
- Rust source was not changed; no Rust build was required for this extension-only update.
- Live Chrome/Edge and website playback tests must still be performed on Windows.
