# Playlist integration test plan

Run these checks from the project root on Windows after placing the normal `bin` tools beside the executable or in the project directory.

## Build checks

```powershell
cargo fmt --check
cargo test
cargo run
```

## Manual regression checks

1. Download one MP4 video with playlist downloads disabled. Confirm it saves directly in the selected folder.
2. Download one MP3 video with playlist downloads disabled. Confirm MP3 conversion still works.
3. Paste a pure YouTube playlist URL. Confirm it downloads the playlist without showing the video-versus-playlist dialog.
4. Enable full playlists and paste a YouTube video URL containing both `v=` and `list=`. Choose **Download this video only** and confirm only that video is saved.
5. Repeat and choose **Download entire playlist**. Confirm all items are saved under a playlist-title subfolder.
6. Repeat the playlist test in MP3 mode. Confirm each item is converted to MP3.
7. During a playlist download, confirm the progress bar advances across playlist items and the status identifies the current item when yt-dlp reports item counts.
8. After completion, click **Open Download Folder** and confirm Explorer opens the selected output root.
9. Send a single video and a playlist URL from the browser extension. Confirm the existing extension handoff, selected format, quality, and one-off folder selection still work.
10. Verify cookies-file and browser-cookie downloads continue to work for both single videos and playlists.

The package was source-reviewed and statically checked in this environment. Rust compilation and tests still need to be run on the Windows development machine because `cargo` and `rustc` are not installed in this environment.
