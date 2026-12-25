# Fix: files named `pieces.mp4` / `m.mp3` instead of the video's title

## Cause
For a downloaded media URL such as `.../pieces.m3u8` or `.../m.m3u8`, yt-dlp can only title the file
after the URL's file name ("pieces", "m"). The 2.0.2 naming rule treated any word that was not on its
"generic" list as a real title and ranked it above the page title sent by the extension.

## Fix
Name priority for extension downloads from sites without a dedicated yt-dlp extractor:
1. the page's title sent by the extension (og:title, then the tab/page title, then the player title)
2. yt-dlp's title (only when the browser sent nothing usable; the yt-dlp lookup is skipped otherwise)
3. a descriptive file name in the URL
4. a generic page title, then `video_<time>`

Characters Windows forbids are still replaced (`:` -> ` - ` etc.), so
`BLEACH: Thousand-Year Blood War - The Calamity Episode 10` is saved as
`BLEACH - Thousand-Year Blood War - The Calamity Episode 10.mp4`.
YouTube and other sites with a dedicated extractor are unchanged. Duplicates still get ` (2)`, ` (3)`.

Files changed: `src/filename.rs`, `src/downloader.rs`, `CHANGELOG_page_title_naming_fix.md` (new)
