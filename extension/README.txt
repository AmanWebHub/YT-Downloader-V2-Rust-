YTDownloader browser extension (Chrome, Edge, Brave)

Install while developing:
1. Open chrome://extensions (or edge://extensions)
2. Turn on Developer mode
3. Click "Load unpacked" and choose this "extension" folder

The popup lets you choose MP4 or MP3, the quality (MP4 only) and the folder before sending.
It starts from what the app currently has selected, and your choices become the app's choices.
Right-click > "Download with YTDownloader" uses the app's current settings.

The YTDownloader app must be running. The extension only talks to
http://127.0.0.1:47653 on your own computer.

The "key" in manifest.json keeps the extension ID fixed
(aeafojgppecfanlbjiokfeecekcmddfb). The app only accepts requests from that ID.
To add a site, put its domain in SUPPORTED_SITES (extension/app.js) and ALLOWED_HOSTS
(src/local_server.rs). The site must also be supported by yt-dlp.

If you ever publish to the Chrome Web Store, add the store's ID to
ALLOWED_ORIGINS in src/local_server.rs.
