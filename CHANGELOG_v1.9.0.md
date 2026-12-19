# YTDownloader V2 Rust — v1.9.0

## Performance

- External-media video downloads now request four concurrent HLS/DASH fragments with `--concurrent-fragments 4`.
- This is a conservative starting value intended to improve throughput while avoiding an overly aggressive request rate against CDNs.
- Normal YouTube format selection and its MP4-focused output behavior are unchanged.

## Temporary-file organization

- Each download receives a unique workspace under `<selected output folder>/.temp/`.
- yt-dlp receives a relative output template plus explicit `home:` and `temp:` paths. This avoids yt-dlp's documented behavior of ignoring `--paths` when `-o` is absolute.
- Completed files still land in the selected output folder (and playlist subfolders where applicable).
- A successful download removes its own temporary workspace after yt-dlp exits.
- A failed download preserves non-empty temporary data inside `.temp` for diagnosis; empty run folders are removed.
- Concurrent downloads do not share temporary workspaces.

## Validation

- Added Rust unit tests for external-media fragment concurrency, unchanged normal-video format selection, home/temp path arguments, and unique temporary workspaces.
- Static source checks and ZIP integrity checks were run for this package.
- `cargo test` and a Windows release build still need to be run on a machine with the Rust toolchain installed.
