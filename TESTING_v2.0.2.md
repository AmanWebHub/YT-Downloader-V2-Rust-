# Testing YTDownloader 2.0.2

## Automated
```
cargo test            # includes the new filename, protocol and argument tests
```
JavaScript: `node --check extension/*.js` and open `extension/manifest.json` in any JSON validator.

## Manual: YouTube floating button
1. Reload the unpacked extension (chrome://extensions, the key keeps the same extension ID), reload open YouTube tabs.
2. Open a video. Pause it, or move the mouse over the player: a red **Download** button appears at the player's top-right.
3. Click it: the app receives the video's normal YouTube link (playlist `list=` removed) and downloads it as before.
4. Click another video in the sidebar / autoplay to the next one (no page reload): still one button, and it downloads the new video.
5. Home page / search results: no button on hover previews. Shorts: button on the video you are watching.
6. Theater mode and fullscreen: button stays at the player's top-right.

## Manual: external-site filenames
1. Play a video on a site that streams `master.m3u8` / `index.m3u8`; click the floating button or right-click > YTDownloader > Download Video.
2. Expected file: `<video title>.<ext>` in your download folder, not `master.mp4` / `index.mp4`.
3. Download the same video twice: second file is `<title> (2).<ext>`.
4. YouTube downloads still produce yt-dlp's normal names.
