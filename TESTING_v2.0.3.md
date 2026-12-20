# Testing YTDownloader 2.0.3

## Regression checks
1. On YouTube, use the floating button for MP4 and MP3. Confirm the page URL (not a blob/media URL) is sent to yt-dlp. Test a Shorts URL and a regular watch URL.
2. On Facebook, Instagram, X, and TikTok, use the floating button and video context menu. Confirm the page URL is sent to the desktop app without `media_url: true`; yt-dlp should use its site extractor.
3. On an unknown website with an HTML5 player, use the floating button. Confirm media discovery still selects the direct URL or HLS/DASH manifest and sends it with `media_url: true`.
4. Test MP4 and MP3 separately on both supported and unknown sites.
5. Confirm external-site title handling remains active for unknown sites.
6. Confirm playlists, automatic start, quality/folder settings, and `.temp` workspaces are unchanged.

## Validation
Run `node --check extension/background.js` and `node --check extension/content.js`, then reload the unpacked extension. Rust files are unchanged, so no Rust rebuild is required for this extension-only routing change.
