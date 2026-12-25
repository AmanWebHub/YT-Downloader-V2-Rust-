# YTDownloader V2 Rust

## Browser extension 2.3.0

The extension adds an in-player media picker and a **YTDownloader** video context-menu action. Version 2.3.0 observes HLS/DASH and extensionless media endpoints, forwards only non-secret Referer/Origin/User-Agent request context, and offers a quality ceiling for universal media downloads.

The desktop app uses bridge API v6. Rebuild the desktop app from this Phase 2 source to enable User-Agent forwarding; the extension keeps the existing extension ID and localhost bridge port.

## Testing

Run from this project directory:

```powershell
cargo fmt --check
cargo test
cargo run
```

Then reload the unpacked `extension` folder in Chrome/Edge and confirm version 2.3.0. Test an ordinary HTML5 video and an HLS site whose manifest request is observed by the extension.

## Limitations

The extension can only discover URLs exposed to the page/frame. Some sites require cookies, custom authorization, or player-specific decryption logic. DRM-protected streams are not supported.

`repomix-output.xml` is the prior reference snapshot and has not been regenerated; source files in this archive are authoritative.


## Browser extension 2.3.0 – network-observed playlist discovery

The extension now observes HTTPS requests for HLS (`.m3u8`, including proxied routes such as
`/proxy/m3u8?d=...`) and DASH (`.mpd`) manifests. This supplements page-level Resource Timing
inspection, which can omit cross-origin player requests. The latest matching playlist is kept
in extension session storage per tab for up to 10 minutes and preferred when the user right-clicks
a video. Playlist URLs are not written to extension storage.

This capability requires the `webRequest` permission and `<all_urls>` host access so it can
observe manifests on arbitrary websites and their CDN domains. Chrome/Edge will display a
broader permission warning. It does not use `webRequestBlocking` and does not modify or block
requests. The extension continues to send only the selected playlist URL plus Referer/Origin to
the local YTDownloader bridge.

The desktop API remains version 6; no Rust desktop rebuild is required for this extension-only
change. The desktop app already accepts the `media_url`, `referer`, and `origin` fields.

## External media and HLS support (extension v1.8.0)

Browser-extension media URLs are handled separately from ordinary website URLs. For these direct media/manifest downloads, yt-dlp is allowed to select the available container and codecs (`bv*+ba/b`) instead of being restricted to MP4/M4A. HLS downloads use MPEG-TS segment handling and are not forcibly remuxed to MP4, so MPEG-TS sources can remain in their native container. Ordinary website downloads retain the existing MP4-focused quality selectors.

## v1.9.0 — HLS fragment performance and temporary files

- Extension-supplied external video/manifest URLs use four concurrent HLS/DASH fragments (`--concurrent-fragments 4`) to improve throughput on supported native fragment downloaders.
- Normal YouTube format selection is unchanged.
- yt-dlp intermediate files are directed to a per-download workspace under `<selected video folder>/.temp/`.
- Completed output files are moved to the selected output folder and the successful run's temporary workspace is removed.
- If a download fails, non-empty temporary data is retained inside `.temp` to aid troubleshooting; empty run folders are removed.
- Each active download gets a unique workspace so simultaneous downloads do not share partial files.

## v2.0.0 — Floating player button and MKV discovery

- Adds an in-player Download button for visible HTML5 video elements, including dynamically added players and embedded frames.
- Discovers direct MKV, MP4, WebM, MOV, AVI and other exposed video URLs, with a network-request fallback for cross-origin media.
- Uses the selected player's direct source when available; blob-based HLS/DASH players continue to use discovered manifests.
- Preserves the existing desktop bridge API (v6), playlist workflow, Referer/Origin handling, HLS/DASH support and `.temp` workspace behavior.
- No output-container conversion option was added: direct MKV sources are passed to yt-dlp as supplied.

See [FLOATING_DOWNLOAD_MKV_TESTING.md](FLOATING_DOWNLOAD_MKV_TESTING.md) for installation and testing steps.

## V2.0.5 notes

- Unknown websites use the in-player Download button or the video context menu for universal media discovery; the popup remains the page-link workflow for configured yt-dlp-supported sites.
- Detected HLS manifest URLs use FFmpeg as yt-dlp's external downloader for both video and MP3 extraction. Direct media files do not receive HLS-only options.
- When no media source is found, the extension no longer sends the webpage URL as a fake direct-media URL.


## V2.1.0 — Universal Media Picker

For websites without a dedicated yt-dlp extractor, the floating player Download control now opens a source-selection panel. The extension combines page-visible media candidates with browser-observed request/response metadata, including MIME types for extensionless video/audio endpoints. Choose a detected source before sending it to the desktop application. HLS/DASH manifest variants continue to be handled by yt-dlp/FFmpeg. Supported yt-dlp sites keep their existing page-link workflow.

See `CHANGELOG_v2.1.0.md` and `TESTING_v2.1.0.md` for details and test steps.


## V2.1.1 — Universal Media Picker consistency

V2.1.1 aligns popup and right-click source selection, forwards the detected media type to the Rust downloader, and recognizes opaque HLS proxy endpoints from browser response metadata. See `CHANGELOG_v2.1.1.md` and `TESTING_v2.1.1.md`.


## V2.2.0 — Phase Two Intelligent Media Detection

The extension now uses shared candidate collection and ranking for the floating picker and video context menu. It prioritises the selected player source, merges MIME/size metadata from network responses, filters standalone stream fragments, and explains where each candidate was detected. See `CHANGELOG_v2.2.0.md` and `TESTING_v2.2.0.md`.

## V2.3.0 — Advanced Stream Engine (Phase 1 + Phase 2 attempt)

Extension media links are identified by their real content (not only their extension). Direct files use a native Rust HTTP engine with parallel ranges and resume; HLS/DASH that yt-dlp cannot handle fall back to a built-in stream engine. Phase 2 adds browser request-context forwarding, more extensionless XHR endpoint discovery, Content-Disposition detection, and a quality ceiling in the universal picker. DRM-protected streams are refused. N_m3u8DL-RE is not yet integrated. See `CHANGELOG_V2.3.0.md`, `CHANGELOG_V2.3.0_PHASE2.md`, and `TESTING_v2.3.0.md`.

Build on Windows: install Rust (MSVC), then `cargo build --release`. Put `yt-dlp.exe`, `ffmpeg.exe` and `deno.exe` in the `bin` folder as before. Environment overrides for testing: `YTDOWNLOADER_ENGINE=ytdlp`, `YTDOWNLOADER_CONNECTIONS=1..16`.
