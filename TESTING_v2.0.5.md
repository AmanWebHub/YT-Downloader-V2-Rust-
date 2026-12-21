# V2.0.5 testing checklist

1. Install the unpacked `extension` folder from this ZIP and reload the extension.
2. Start YTDownloader with its `bin` folder beside the executable (or in the project directory when using `cargo run`).
3. Test YouTube MP4 and MP3, plus one supported site such as Instagram.
4. On Flixer, start playback before using the right-click YTDownloader menu. Test both MP4 and MP3.
5. Confirm HLS downloads use FFmpeg and complete without `Live HLS streams are not supported by the native downloader` / `Did not get any data blocks`.
6. Test a normal direct MP4 URL on an unknown site to confirm it does not receive HLS-specific options.
7. Test a random unsupported page with no detectable media request. The extension should report that no supported video source was found rather than passing the page URL to yt-dlp.
8. Confirm final files are named from the page/player title where available and temporary files stay under the output folder's `.temp` directory.
9. Test a single MP3 download from a playlist page to confirm no `NA` folder is created.

Note: The popup's page-link workflow is intentionally limited to configured yt-dlp-supported sites. For unknown sites, use the in-player Download button or right-click the video.
