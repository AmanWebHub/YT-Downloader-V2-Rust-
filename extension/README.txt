Version 2.0.2
- The floating Download button now works on YouTube (watch pages, Shorts, embeds, SPA navigation, fullscreen) and sends the normal YouTube link.
- External-site downloads now send the page/video title so the app can name files after the video instead of master/index.m3u8.
- The floating Download button now opens a dropdown with MP4 and MP3, like the right-click menu.
- Bridge API is still v6; the new title field is optional.

YTDownloader browser extension (Chrome, Edge, Brave)

Install while developing:
1. Open chrome://extensions (or edge://extensions)
2. Turn on Developer mode
3. Click "Load unpacked" and choose this "extension" folder

The popup lets you choose video or MP3 audio, the quality (video only), the folder, and (for YouTube videos that belong to a playlist) whether to download the current video or the entire playlist.
Format and quality start from what the app has selected. The folder always starts at the default
(Downloads\Video for video, Downloads\Music for audio); a Recent or Browse choice applies to that
download only. Browse opens the Windows folder window; if the popup closes while it is open,
choose your folder and click the extension icon again (the app remembers it for one minute).
Right-click > "Download with YTDownloader" downloads the clicked video/link (or the whole item when the link itself is a playlist). Use the popup when you want to choose between a video and its containing playlist.

The app must be running. The extension only talks to http://127.0.0.1:47653 on your own computer.

The "key" in manifest.json keeps the extension ID fixed
(aeafojgppecfanlbjiokfeecekcmddfb). The app only accepts requests from that ID.
To add a site to the popup/page-link workflow, put its domain in SUPPORTED_SITES
(extension/app.js) and ALLOWED_HOSTS (src/local_server.rs). The site must also be supported
by yt-dlp. Video context-menu actions can send direct HTTPS media/manifest URLs from other
domains without adding those CDN domains to either list.

Version 2.3.0
- Prioritizes HLS/DASH manifests discovered in the clicked frame over the currently buffered segment.
- Recognizes proxied HLS endpoints such as /proxy/m3u8?d=... even when the URL has no .m3u8 suffix.
- Recognizes disguised segment paths such as /proxy/segment/v.jpg as segments, not complete videos.
- Sends the page Referer and HTTPS Origin to the desktop bridge so yt-dlp can request protected manifests with the expected context.
- Requires desktop app API version 6.

Limitations
- Discovery is limited to URLs exposed to the page/frame through media elements or Resource Timing.
- Some players hide manifests, use authenticated fetches, or require browser cookies/temporary authorization; those may still fail.
- DRM-protected streams are not supported.


Version 2.3.0 – network-observed playlist discovery
- Captures HLS (.m3u8, including /proxy/m3u8?d=...) and DASH (.mpd) request URLs per tab.
- Prefers a recently observed playlist over the page URL or an individual TS segment.
- Keeps candidates in session storage for up to 10 minutes; they are cleared when the browser session ends.
- Requires webRequest plus <all_urls> host permission to support arbitrary sites/CDN hosts.
  The browser will show a broader permission warning. Requests are observed, never blocked.
- Desktop API remains v6; no desktop rebuild is required for this extension update.


Version 1.7.0 – video manifest selection fix
- Excludes subtitle playlists, including paths such as /subs/en.m3u8, /subtitles/, and /captions/, from captured video candidates.
- Reclassifies saved session entries so a subtitle playlist captured by v2.3.0 cannot be selected after upgrading.
- Prioritizes AniSrc-style /proxy/m3u8?d=... video manifests over generic HLS playlists.
- Prefers likely master/index/playlist manifests, then uses request recency as a tie-breaker.
- Keeps the desktop bridge API at v6; no Rust rebuild is required.


V2.1.0: On unknown websites, the floating player Download button opens a media source picker. It uses page media discovery plus response MIME metadata to identify extensionless video/audio endpoints. Select the source before sending it to the desktop app. Supported yt-dlp sites retain their previous page-URL workflow.

V2.1.1: Popup and right-click source selection are aligned; detected HLS/DASH/media kind is forwarded to the desktop app.


V2.2.0: popup and context menu share intelligent media candidate ranking. Player sources are prioritised, response metadata is merged, and standalone HLS/DASH fragments are filtered from the picker.

V2.3.0 Phase 2 attempt
- Captures request-specific Referer, Origin and User-Agent for media/XHR endpoints and forwards only those non-secret headers to the desktop app.
- Captures likely extensionless XHR media endpoints for bounded content inspection by the native engine.
- Accepts generic MIME responses when Content-Disposition identifies a media filename.
- The in-player picker includes Best / 1080p / 720p quality ceilings.
- Does not capture or forward cookies, Authorization, or proxy credentials.
- The existing extension key and bridge API v6 are retained. Rebuild the desktop app from this source to enable User-Agent forwarding.
