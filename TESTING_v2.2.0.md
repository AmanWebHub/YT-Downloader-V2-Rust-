# V2.2.0 Phase Two test plan

1. Reload the unpacked extension from this package and restart the desktop app.
2. On a site with a normal HTML5 MP4/WebM video, start playback and use the floating picker. Confirm the player source is recommended.
3. Repeat on the same video using right-click → YTDownloader → Download Video. Confirm it selects the same source.
4. Test a blob-based HLS player. Confirm the HLS manifest appears, while individual `.ts`/`.m4s` fragments are not offered as standalone choices.
5. Test a page with multiple video elements. Confirm the currently playing/selected video's direct source is preferred over unrelated page requests.
6. Test a known yt-dlp-supported site and confirm its existing page-extractor workflow still runs.
7. Test MP3 extraction from a direct media source and from HLS.

If a site fails, capture the page hostname, the selected picker row (including its detection source and MIME type), and the complete desktop error. Redact opaque URL tokens and credentials before sharing.

Limitations: candidate ranking cannot guarantee download access. Expiring URLs, required cookies/headers, custom player protocols, inaccessible frames and server-side restrictions may still require site-specific handling. DRM circumvention is not supported.
