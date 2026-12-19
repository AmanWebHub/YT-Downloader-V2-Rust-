# Floating player button and MKV discovery — extension 2.0.0

## What's new

- Adds a Download button in the upper-right of visible HTML5 video players.
- The button appears while a video is playing or when the player is hovered.
- Supports multiple players and dynamically inserted players; it also runs in embedded frames.
- Uses the selected player's direct source when available, including `.mkv`, `.mp4`, `.webm`, `.mov`, and `.avi` URLs.
- For blob-based players, it falls back to the frame's discovered HLS/DASH manifest.
- Existing right-click context-menu actions, YouTube playlist workflow, Referer/Origin forwarding, HLS/DASH handling, and `.temp` handling in the desktop app remain in place.

## Install/update

1. Extract the project ZIP.
2. Open `chrome://extensions` (or `edge://extensions`).
3. Enable Developer mode.
4. Click **Load unpacked** and select the `extension` folder (or click **Reload** on the existing unpacked extension after replacing its files).
5. Keep the existing extension folder/key so the extension ID remains unchanged.
6. Run the updated desktop app as usual. No desktop API change is required for this extension feature.

## Test checklist

1. Open a page with an ordinary HTML5 video and start playback. Confirm the Download button appears at the top-right of the player.
2. Hover a paused video. Confirm the button appears, then click it and confirm the desktop app receives the URL.
3. Test two video players on one page. Confirm the button follows each player and the selected player's direct source is used.
4. Test an embedded player/iframe.
5. Test a direct `.mkv` source if available. Confirm the downloaded file is handled by yt-dlp without forcing MP4 conversion.
6. Test MP4/WebM direct sources and an HLS/DASH blob player.
7. Test an existing YouTube video and playlist using the popup/context menu.
8. Confirm temporary fragments still go into the app's `.temp` workspace and not the visible output folder.

## Limitations

- The button targets HTML5 `<video>` elements. Canvas-only players, inaccessible browser-internal pages, closed shadow roots, DRM-protected streams, and streams not exposed to the browser's media/network interfaces may not be discoverable.
- MKV discovery depends on the site exposing an MKV URL or browser-visible media request. A site may use a different URL extension or proxy the stream through a manifest.
