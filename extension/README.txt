YTDownloader browser extension (Chrome, Edge, Brave)

Install while developing:
1. Open chrome://extensions (or edge://extensions)
2. Turn on Developer mode
3. Click "Load unpacked" and choose this "extension" folder

The popup lets you choose MP4 or MP3, the quality (MP4 only), the folder, and (for YouTube videos that belong to a playlist) whether to download the current video or the entire playlist.
Format and quality start from what the app has selected. The folder always starts at the default
(Downloads\Video for video, Downloads\Music for audio); a Recent or Browse choice applies to that
download only. Browse opens the Windows folder window; if the popup closes while it is open,
choose your folder and click the extension icon again (the app remembers it for one minute).
Right-click > "Download with YTDownloader" downloads the clicked video/link (or the whole item when the link itself is a playlist). Use the popup when you want to choose between a video and its containing playlist.

The YTDownloader app must be running. The extension only talks to
http://127.0.0.1:47653 on your own computer.

The "key" in manifest.json keeps the extension ID fixed
(aeafojgppecfanlbjiokfeecekcmddfb). The app only accepts requests from that ID.
To add a site, put its domain in SUPPORTED_SITES (extension/app.js) and ALLOWED_HOSTS
(src/local_server.rs). The site must also be supported by yt-dlp.

If you ever publish to the Chrome Web Store, add the store's ID to
ALLOWED_ORIGINS in src/local_server.rs.
