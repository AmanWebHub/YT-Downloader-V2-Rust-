# YTDownloader V2.1.1 — Universal Media Picker consistency fix

## Fixed
- The floating popup now prioritizes the exact HTTP(S) source exposed by the active video element, matching the right-click video action instead of automatically preferring an unrelated HLS/DASH candidate.
- The selected candidate type (`hls`, `dash`, `media`, etc.) is now passed through the extension-to-desktop bridge and retained by the Rust downloader.
- Opaque HLS proxy URLs (for example `/proxy?data=...`) can now be recognized as HLS from the browser-detected response type even when the URL has no `.m3u8` suffix. The existing FFmpeg HLS path is selected for these URLs.
- Both the popup and right-click media actions pass the detected media kind to the desktop app.

## Notes
- This does not bypass DRM or authentication. A site may still require cookies, request headers, or a dedicated extractor.
- Opaque DASH and arbitrary extensionless direct-media URLs are preserved as detected types, but this release does not add a separate raw-FFmpeg downloader for those endpoints.
