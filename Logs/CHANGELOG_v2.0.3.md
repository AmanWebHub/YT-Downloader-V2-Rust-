# YTDownloader 2.0.3 — supported-site routing fix

## Fix
- Floating-player MP4/MP3 actions now detect supported page domains before invoking universal media discovery.
- Supported sites (YouTube, Facebook, Instagram, TikTok, X, Vimeo, and the other configured `SUPPORTED_SITES`) send the page URL to yt-dlp's site extractor.
- Video context-menu actions use the same supported-site routing.
- Universal player/media URL discovery remains enabled for sites outside the supported-domain list.
- YouTube retains its video-only URL normalization and playlist behaviour.

## Compatibility
- No Rust source changes.
- Local bridge API remains v6.
- Manifest key and extension identity are unchanged.
- The universal scanner and external-media metadata/title handling remain available for unknown sites.
