# YTDownloader V2.0.5

## Fixes

- Use yt-dlp's FFmpeg external downloader for detected HLS manifest URLs, including extensionless proxy routes such as `/proxy/m3u8`. This addresses live/rolling HLS sources rejected by the native downloader.
- Apply the same HLS downloader handling to MP3 extraction, not only video downloads.
- Keep direct MP4/MKV/WebM downloads on their normal path; HLS-specific flags are not added to ordinary direct-file URLs.
- Treat extension-discovered media URLs as single streams rather than playlists, preventing playlist probing and accidental `NA` playlist folders.
- Improve context-menu source fallback by checking recent network-observed direct media requests when page inspection does not expose a source.
- Stop passing an ordinary webpage URL to yt-dlp as though it were a direct media URL when no stream was found. The extension now reports that no supported source was found instead of producing a misleading generic `Unsupported URL` error.

## Preserved behavior

- YouTube and configured yt-dlp-supported site workflows remain page-URL based.
- The Rust desktop UI, local bridge API, playlist workflow for supported page URLs, output folder behavior, and per-download `.temp` workspaces are unchanged.
- The extension manifest key is unchanged so the installed extension identity is preserved.

## Validation

- JavaScript syntax checks: passed.
- Extension manifest JSON validation: passed.
- ZIP archive integrity: checked after packaging.
- Rust unit tests/build: not run in this environment because the Rust toolchain (`cargo`) is unavailable.
- Live Flixer testing: not performed; the user should verify against the same video and site session.
