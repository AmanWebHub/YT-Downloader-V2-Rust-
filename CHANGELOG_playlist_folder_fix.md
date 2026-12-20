# Fix: single downloads from a playlist created a folder named `NA`

## Cause
The output template was chosen from the app's "download playlists" setting alone
(`request.playlist`). With the setting on, a single video was still downloaded with
`--yes-playlist` and `%(playlist_title)s/%(playlist_index)03d - %(title)s.%(ext)s`.
A single video has no `playlist_title`, so yt-dlp wrote `NA/NA - <title>.<ext>`.
(Reproduced with real yt-dlp: audio and video both produce it; the template never looked at the format.)

## Fix
- `app.rs`: a YouTube link with one video and no `list=` is never a playlist download, whatever the setting.
- `downloader.rs`: for non-YouTube links, when the playlist setting is on, a short yt-dlp probe (same
  Referer/Origin/cookies, 30 s limit) checks whether the link really is a playlist. A single video uses the
  normal single-file layout. If yt-dlp cannot tell, behaviour is unchanged.
- Real playlists still use the real playlist title and `001 - Title` numbering.
- No hardcoded folder name replaces `NA`; the template itself is unchanged.

## Files changed
`src/downloader.rs`, `src/app.rs`, `CHANGELOG_playlist_folder_fix.md` (new)
