# HLS Performance and Temporary Workspace Testing

## What changed

- External media video downloads request four concurrent HLS/DASH fragments.
- Normal YouTube format selection remains unchanged.
- yt-dlp receives a relative output template plus explicit `home:` and `temp:` paths. This is important because yt-dlp ignores `--paths` when `-o` is an absolute path.
- Each download uses a unique folder under `<selected output folder>/.temp/`.
- On success, the run workspace is removed after yt-dlp exits. On failure, non-empty temporary data is retained in `.temp`; empty workspaces are removed.

## Test steps

1. Build and run the updated application.
2. Start a large HLS video download from a site handled by the browser extension.
3. While it downloads, open the selected output folder. Intermediate `.part` and fragment files should be inside `.temp`, not beside completed videos.
4. Confirm the final video appears directly in the selected output folder after completion.
5. Confirm the per-run temporary folder disappears after a successful download. The shared `.temp` folder should also disappear when no other download is using it.
6. Run two downloads at the same time and confirm they use different child folders under `.temp`.
7. Test a normal YouTube download and confirm its MP4-focused format selection is unchanged.
8. If practical, compare the same large HLS video before and after the update using the same network and quality. Record total time and whether the server throttles concurrent requests.

## Notes

- Four fragments is a conservative starting point, not a guaranteed fourfold speed increase. Actual gains depend on the site's server, network, and whether yt-dlp uses its native HLS/DASH fragment downloader.
- If a server throttles or rejects concurrent requests, lower the value to 2. If stable and still slow, test 6.
- A failed download may leave recoverable partial data under `.temp`; inspect or remove it after confirming no download is active.
