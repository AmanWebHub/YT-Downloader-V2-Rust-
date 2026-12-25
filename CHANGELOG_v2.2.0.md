# YTDownloader V2.2.0 — Phase Two Intelligent Media Detection

## Extension improvements

- Unified popup and right-click candidate selection through the same candidate collection and ranking logic.
- Prioritises the exact source exposed by the selected HTML5 video element, rather than automatically preferring any HLS/DASH request elsewhere on the page.
- Ranks candidates using player-source preference, source type, MIME type, known content length and recency.
- Merges page discovery and network response metadata for the same URL, preserving MIME type and Content-Length.
- Filters standalone transport-stream/fMP4 segments from the picker so users are less likely to select an individual fragment instead of its HLS/DASH manifest.
- Shows the detection source in the picker (for example, player source, response headers or browser discovery) to make candidate selection easier to understand.
- Keeps HLS/DASH manifests available as candidates when the player uses a blob URL.

## Compatibility

- Existing yt-dlp supported-site page URL workflow remains unchanged.
- Desktop bridge API remains version 6; Rust download engine and existing download options are unchanged.
- No new browser permissions were added.

## Validation

JavaScript syntax, manifest JSON and ZIP integrity were checked. Live website tests and a Rust build were not performed in this environment.
