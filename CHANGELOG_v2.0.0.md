# YTDownloader V2 Rust — extension v2.0.0

## Added
- Floating Download button at the upper-right of visible HTML5 video players.
- Dynamic player detection and support for multiple players and embedded frames.
- Direct video source discovery for MKV, MP4, M4V, WebM, MOV, OGV and AVI URLs.
- Direct media request capture through `webRequest` to help find cross-origin MKV sources.
- HLS/DASH manifest fallback for blob-based players.

## Preserved
- Existing extension ID/key and desktop bridge API v6.
- Existing YouTube playlist and context-menu workflows.
- HLS/DASH handling, subtitle-playlist filtering, Referer/Origin forwarding and desktop `.temp` workspace behavior.

## Notes
- MKV is detected and downloaded as a source format; this update does not add format conversion.
- DRM-protected or otherwise inaccessible streams are not bypassed.
