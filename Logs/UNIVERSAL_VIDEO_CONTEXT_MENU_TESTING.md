# Universal Video Context Menu — v1.6.0 testing

## Changes
- Extension version: 1.6.0.
- Desktop bridge API: 6.
- Detects proxied HLS manifest routes such as `/proxy/m3u8?d=...`.
- Detects disguised TS segment routes such as `/proxy/segment/v.jpg` and assigns them a low priority.
- Selects HLS/DASH manifests before the clicked segment URL.
- Sends page Referer and HTTPS Origin to yt-dlp using `--referer` and `--add-headers`.

## Test steps
1. Rebuild and run the desktop app from this project source.
2. Reload the unpacked `extension` folder and verify version 1.6.0.
3. Open the test page, start playback, and right-click directly on the video.
4. Choose YTDownloader > Download as MP4.
5. Confirm that the URL sent to the app is the discovered `/proxy/m3u8?...` manifest, not `/proxy/segment/...`.
6. If yt-dlp still fails, record the complete error text but redact token values in URLs.

## Expected behavior
The extension should prefer an HLS/DASH manifest over individual media segments. The app should pass the originating page as Referer and its HTTPS origin as Origin.

## Limitations
This does not extract hidden manifests from arbitrary JavaScript/player internals, forward browser cookies, or bypass DRM. The manifest must be exposed in the clicked frame's Resource Timing entries or video element sources.

Rust formatting, tests, compilation, and live browser playback must be run on a machine with the Rust toolchain and the target browser.


## v1.6.0 network-observed playlist test

1. Update/reload the extension and accept its `webRequest` / all-sites permission prompt.
2. Open the target episode page in a fresh tab and reload it after the extension is enabled.
3. Start playback and let it run for several seconds so the player requests its manifest.
4. Right-click directly on the video and choose YTDownloader → Download as MP4.
5. The extension should use the most recently observed HLS/DASH manifest for that tab/frame,
   rather than the episode page URL or a single `/proxy/segment/...` chunk.

The observer only stores manifest-looking HTTPS URLs in session storage (per tab, max 30, 10-minute TTL; cleared when the browser session ends).
It does not capture cookies or authorization headers. If the playlist itself requires a browser
session cookie, yt-dlp may still receive HTTP 401/403; cookie forwarding is a separate future task.
