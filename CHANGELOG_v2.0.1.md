# YTDownloader 2.0.1

## Fixes

- Added an 850 ms auto-start settling window for browser-extension links. Rapid incoming link messages are coalesced and the latest URL is used.
- Manual Download actions cancel a pending browser auto-start, preventing an unexpected duplicate launch.
- Clear captured playlist and direct-media caches when a full page navigation begins, preventing a previous page's stream from being reused.
- Reduced cached media/playlist lifetime to two minutes.
- Changed playlist selection to prefer the newest valid request; playlist priority is now only a tie-breaker rather than a reason to select an older stream.

## Compatibility

- Local bridge API remains v6; no desktop/extension protocol change is required.
- Existing playlist, floating-player button, MKV detection, HLS/DASH, and `.temp` workspace behavior are retained.
