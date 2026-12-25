# YTDownloader V2.3.2 — Popup candidate selection and picker cleanup

## Fixed
- The browser-action popup now uses the same recommended-candidate selector as the right-click workflow instead of taking the first non-segment URL.
- Popup discovery merges recent media observations from embedded frames when its request originates in the top frame. This addresses pages whose actual player is inside an iframe.
- The candidate list filters known tiny direct-media responses (under 64 KiB), standalone segment URLs, and audio-only side requests in the video picker. HLS/DASH manifests are retained even when their playlist files are small.
- The picker now describes choices as HLS, DASH, or direct media and displays only measured MIME/size metadata. It does not invent a resolution label when no resolution was detected.
- MP3 extraction mode continues to retain audio-only candidates.

## Not fixed by this extension update
- This does not repair a server endpoint that returns a non-media response to the native downloader.
- This does not resolve FFmpeg rejecting the concatenated `video.track` file. That failure occurs after segment acquisition and needs track/segment diagnostics or a compatible stream-specific mux path.
- No cookies or Authorization headers are captured or forwarded. DRM circumvention is not supported.

## Validation
- Node syntax checks passed for all extension JavaScript files.
- `manifest.json` parses successfully.
- ZIP integrity and required project structure checked after packaging.
- Rust source was not changed; Rust compilation and live browser/site tests were not run.

## Stream-engine diagnostics
- HLS segment responses that are recognizably HTML or JSON error payloads are rejected with a clearer message rather than being concatenated and failing later in FFmpeg.
- Segment files are retained inside the per-download `.temp` workspace until FFmpeg muxing succeeds. If muxing fails, the original fragments remain available for diagnosis and retry.
- FFmpeg failure messages now include the assembled track's byte size and detected container signature, without exposing signed query strings.
- Successful muxes still remove intermediate track and segment workspaces.
