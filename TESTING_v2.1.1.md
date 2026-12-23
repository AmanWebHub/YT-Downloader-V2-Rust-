# V2.1.1 testing

1. Reload the unpacked extension from the updated `extension` folder and restart YTDownloader with the updated Rust build.
2. On a page with an HTML5 video whose `currentSrc` is a normal HTTP(S) URL, compare the floating popup and right-click → YTDownloader → Download Video. Both should select the same direct source first.
3. On a page whose media endpoint is an opaque HLS proxy URL (for example `/proxy?data=...`) and whose response declares an HLS MIME type, choose that candidate in the popup. The desktop downloader should use its FFmpeg HLS path.
4. Test a normal MP4 URL and a known yt-dlp-supported site to check that existing workflows remain unchanged.

## Validation performed for this source package
- JavaScript syntax checks: run on all extension JavaScript files.
- Manifest JSON validation: run.
- ZIP integrity and required-file checks: run.
- Rust compilation and live website tests: not run in this environment (Rust toolchain and target browser/site sessions are unavailable).
