# AniSrc / MPEG-TS external-media test

This update changes only downloads explicitly submitted by the browser extension with `media_url: true`. Ordinary website downloads (including YouTube) retain the existing MP4-focused selectors and MP4 merge setting.

## What changed

- Carries the extension's `media_url` flag through the local bridge into the Rust download request.
- Uses yt-dlp's best available video/audio fallback (`bv*+ba/b`) for external media instead of requiring MP4 video and M4A audio.
- Preserves the selected resolution ceiling for the 1080p and 720p settings without filtering by container extension.
- Enables HLS MPEG-TS handling and does not force an MP4 merge/remux for external media.
- Keeps the original selectors and `--merge-output-format mp4` behavior for normal website downloads.

## Test steps on Windows

1. Build and run the updated Rust application with its normal `bin` folder (`yt-dlp.exe`, `ffmpeg.exe`, and `deno.exe`).
2. Reload the existing v1.7.0 browser extension (no extension source change is required).
3. Open an AniSrc episode, start playback, and wait for the player to request the video manifest/segments.
4. Right-click the HTML5 video and choose **YTDownloader → Download as MP4**.
5. Check the app's output folder. The downloaded file may have a `.ts` extension if the selected stream is MPEG-TS; that is expected and preferable to failing because MP4/M4A formats were unavailable.
6. Confirm a normal YouTube download still produces the usual MP4 output.

## Important limitations

- This does not bypass DRM, encryption, authentication, or site access controls. The stream must be accessible to yt-dlp/FFmpeg with the captured URL and Referer/Origin headers.
- The extension must capture the actual video manifest, not a subtitle manifest or an individual `.ts` segment.
- This environment did not have Cargo installed, so `cargo test` and a Windows build could not be run here. Run `cargo test` and `cargo build --release` on the Windows development machine before replacing the working executable.
