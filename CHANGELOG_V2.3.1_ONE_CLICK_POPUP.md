# YTDownloader V2.3.1 — One-click popup handoff

## Changes
- The extension popup can now request media candidates for the active tab, including pages outside the built-in yt-dlp supported-site list.
- The popup inspects the active tab's top-frame video element for `currentSrc` and `<source>` URLs, then uses the same background candidate ranking and recent network-capture data as the context-menu workflow.
- A single click on **Download video** (or **Download MP3 audio**) submits the best available non-segment candidate to the desktop app.
- Popup-originated requests now pass the active tab ID to the background worker, which previously expected a content-script sender with `sender.tab`.
- Selected candidate Referer, Origin and User-Agent metadata are preserved through the popup handoff.
- Existing supported-site yt-dlp handling, YouTube playlist selection, format, quality and destination-folder settings are retained.
- Context-menu behavior is unchanged.

## Validation
- Node syntax checks passed for `popup.js`, `background.js` and `content.js`.
- `manifest.json` parsed successfully.
- ZIP integrity check passed.
- Not tested in a live Chrome/Edge session; Rust build and HLS engine behavior were not changed or verified by this patch.
