# Testing YTDownloader V2.1.0 — Universal Media Picker

## Install
1. Extract the ZIP.
2. Open `chrome://extensions` or `edge://extensions`.
3. Enable Developer mode and reload the unpacked `extension` folder. Keep the existing extension identity/key.
4. Start the matching YTDownloader desktop application (bridge API v6).

## IDM-style picker checks
1. Open an unknown website with an ordinary HTML5 MP4/WebM player and start playback.
2. Click the floating YTDownloader button, choose MP4, and confirm a source-selection panel appears.
3. Confirm the panel lists the detected direct media URL as a media candidate and displays MIME/size when the server supplies them.
4. Select a candidate and click Download video; confirm the selected URL reaches the desktop app.
5. Repeat with MP3 and confirm audio extraction is requested from the selected source.
6. Test an extensionless URL whose response has `Content-Type: video/mp4` or `audio/*`; it should appear even without a media extension.
7. Test HLS and DASH players. Confirm manifests appear as HLS/DASH candidates and yt-dlp/FFmpeg handles their variants/segments.
8. Test multiple players on one page and an embedded frame; confirm candidates are scoped to the clicked frame where possible.

## Regression checks
1. Test YouTube video and playlist downloads; they must retain the existing yt-dlp page-URL workflow.
2. Test Facebook, Instagram, Vimeo and another configured supported site.
3. Test direct MP4, HLS and DASH on unknown sites.
4. Confirm context-menu actions still work.
5. Confirm downloads, output naming, `.temp` workspaces and cleanup remain unchanged.

## Validation performed during packaging
- `node --check` on extension JavaScript files.
- JSON parse validation for `extension/manifest.json`.
- ZIP integrity check.

Live browser/site tests are not performed by the packaging checks and should be completed on the target Windows machine.
