# 2.0.4 validation and manual test plan

## Automated checks performed
- `node --check extension/background.js`
- `node --check extension/content.js`
- `python -m json.tool extension/manifest.json`
- ZIP archive integrity check after packaging

## Manual tests to perform in Chrome/Edge
1. Reload the unpacked extension from `chrome://extensions` / `edge://extensions`.
2. On Flixer, start playback and wait until the video is actually playing; right-click the video and choose YTDownloader MP4.
3. Repeat with MP3.
4. Repeat using the floating Download button if the player displays it.
5. Confirm Facebook, Instagram, X, and YouTube still use their existing yt-dlp workflows.
6. Try an unknown site with a direct MP4 and another with HLS/DASH playback.

Live website testing was not performed during this source update. Sites may change their player or media delivery at any time; the extension can only download sources it can observe and access.
