# YTDownloader 2.0.4

## Fixes
- Improved the unknown-site right-click video download path to use the same source-selection fallback order as the floating Download button.
- Added use of recently observed direct media requests (including direct MP4/MKV/WebM-style URLs) before falling back to an observed HLS/DASH manifest.
- Stopped sending an unsupported unknown-site HTML page URL to the desktop downloader as though it were a media URL. If no actual media source is discovered, the extension now fails locally instead of producing a misleading yt-dlp `Unsupported URL` error.
- Kept the configured yt-dlp-supported-site routing, YouTube handling, desktop bridge API, and Rust application unchanged.
