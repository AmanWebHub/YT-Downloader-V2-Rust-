# Auto-start / stale-link fix testing

1. Start YTDownloader and leave **Start download automatically when a link arrives from the extension** enabled.
2. Open a video on Site A and send it using the extension. Confirm Site A's video starts downloading.
3. After that download finishes, navigate to a different video on Site B.
4. Start playback on Site B, then click the floating YTDownloader button. Confirm the new video's URL is downloaded, not Site A's previous URL.
5. Repeat quickly: click the extension action and, if the page/player produces multiple source requests, confirm only the latest incoming link is auto-started.
6. Try a page with an HLS/DASH player and one with a direct MKV/MP4 source.
7. While a download is running, send another link. It should still update the app's link field and wait for the current download to finish; it should not interrupt the active download.

Expected behavior: when idle, the app waits about 850 ms after the latest extension link arrives before starting. This small settling window allows rapid messages to coalesce and helps the extension use the current page's newest media request.
