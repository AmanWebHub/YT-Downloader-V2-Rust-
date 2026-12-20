# Fix: titles with characters Windows does not allow

Windows file names cannot contain  : / \ | ? * < > "  (and cannot end in a dot or space).
Previously yt-dlp swapped them for full-width look-alikes (`：` `？` `＜` `⧸` `＂`), which looked wrong or
broke the name. They are now replaced with plain text before the file/folder name is built:

| Character | Becomes | Example |
|---|---|---|
| `:` | ` - ` | `Re:Zero: Ep 1` -> `Re - Zero - Ep 1` |
| `/` `\` `|` | `-` | `Fate/Zero` -> `Fate-Zero` |
| `"` | `'` | `"Cut"` -> `'Cut'` |
| `<` `>` `?` `*` | removed | `Ep 1?` -> `Ep 1` |
| control characters, repeated spaces | single space | |
| leading/trailing dots and spaces | removed | |

Commas, apostrophes, parentheses, `&`, `#`, `!` and non-Latin letters are valid on Windows and are kept.

Applies to single videos and playlists (title and playlist folder name), video and audio.
`--windows-filenames` is now always on as a safety net. External-site names (extension downloads)
already used the same rules via `src/filename.rs`.

Files changed: `src/downloader.rs`, `CHANGELOG_filename_characters_fix.md` (new)
