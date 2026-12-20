# YTDownloader 2.0.2

Targeted maintenance release on top of 2.0.1. Local bridge API stays at **v6**.

## Fixes

### 1. Floating Download button now works on YouTube
- YouTube draws its controls in sibling layers above `<video>`, so the video itself was never `:hover`, and a paused or
  freshly loaded player never showed the button. On YouTube the button now follows the player container
  (`.html5-video-player`): shown while paused, while the pointer is over the player, and while YouTube shows its own control bar.
- Positioned in the player's top-right corner from the player container's rectangle, inside the extension's own overlay.
  The `<video>` element and YouTube's markup are not modified or wrapped.
- Handles YouTube's single-page navigation (`yt-navigate-*`, `yt-page-data-updated`, `popstate`) and replaced `<video>` elements.
  Buttons and listeners for removed players are cleaned up (this also removes leaked buttons on other sites), and re-attached
  if the element returns. Never more than one button per player.
- Only the main watch / Shorts / live / embed player gets a button; home-page hover previews and mini-players do not.
- Moves its overlay into the fullscreen element while YouTube is fullscreen (otherwise the browser hides it).
- Clicking it uses the existing YouTube workflow (same as the right-click page menu): the page URL is sent, `list=` is
  stripped so only the current video downloads, and yt-dlp names the file exactly as before.

### 2. Meaningful filenames for external websites
- The extension now sends an optional `title` (og:title, then the page's title, then the player's own title) with external
  media downloads (floating button and right-click video menu).
- The desktop app asks yt-dlp for the title first (same Referer/Origin/cookie settings, 30 s limit), ignores generic results such as
  `master`, `index`, `playlist`, `MU8`, `video_12345`, IDs/hashes, then uses the browser title, then a descriptive name found in
  the media URL, and finally `video_<unix time>`.
- Names are sanitized for Windows (invalid characters, reserved device names, trailing dots/spaces, length limit, `%` escaped
  for yt-dlp's template).
- Duplicates never overwrite or skip: `Title`, `Title (2)`, `Title (3)` ... (checks the folder and running downloads).
- Unchanged: YouTube and every site yt-dlp has its own extractor for, playlists, and downloads without `media_url`
  keep yt-dlp's `%(title)s` naming.

## Compatibility
- API version unchanged (6). `title` is an optional JSON field: older apps ignore it, older extensions simply do not send it.
- Extension ID unchanged (manifest `key` preserved). Extension version is now 2.0.2.
- Not touched: auto-download timing (850 ms settle) and latest-link selection, playlist selection, audio-only, quality selection,
  HLS/DASH discovery, MPEG-TS/AniSrc handling, Referer/Origin forwarding, 4 concurrent fragments, `.temp` workspaces and cleanup.

## Files changed
- New: `src/filename.rs`, `CHANGELOG_v2.0.2.md`, `TESTING_v2.0.2.md`
- Rust: `src/main.rs`, `src/local_server.rs`, `src/app.rs`, `src/downloader.rs`
- Extension: `extension/content.js`, `extension/background.js`, `extension/manifest.json`, `extension/README.txt`
