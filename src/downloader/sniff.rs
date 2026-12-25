//! Content-aware identification of what a URL really serves.
//!
//! Decides from the *bytes* (manifest signatures, container magic numbers), using the
//! `Content-Type` only as a hint, so extensionless endpoints such as `proxy?data=…` or
//! `getvid?evid=…` are recognised correctly.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Hls,
    Dash,
    /// Microsoft Smooth Streaming manifest (not supported by the built-in engine).
    Smooth,
    Mp4,
    WebM,
    Matroska,
    MpegTs,
    Mp3,
    Ogg,
    Flac,
    Flv,
    Wav,
    /// A web page: usually an expired link, a login wall or a block page.
    Html,
    Json,
    Unknown,
}

impl MediaKind {
    /// A single media file that can be downloaded as it is.
    pub fn is_direct_media(self) -> bool {
        matches!(
            self,
            Self::Mp4
                | Self::WebM
                | Self::Matroska
                | Self::MpegTs
                | Self::Mp3
                | Self::Ogg
                | Self::Flac
                | Self::Flv
                | Self::Wav
        )
    }

    pub fn is_manifest(self) -> bool {
        matches!(self, Self::Hls | Self::Dash)
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::WebM => "webm",
            Self::Matroska => "mkv",
            Self::MpegTs => "ts",
            Self::Mp3 => "mp3",
            Self::Ogg => "ogg",
            Self::Flac => "flac",
            Self::Flv => "flv",
            Self::Wav => "wav",
            Self::Hls => "m3u8",
            Self::Dash => "mpd",
            _ => "bin",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Hls => "HLS playlist",
            Self::Dash => "DASH manifest",
            Self::Smooth => "Smooth Streaming manifest",
            Self::Mp4 => "MP4 video",
            Self::WebM => "WebM video",
            Self::Matroska => "Matroska video",
            Self::MpegTs => "MPEG-TS video",
            Self::Mp3 => "MP3 audio",
            Self::Ogg => "Ogg media",
            Self::Flac => "FLAC audio",
            Self::Flv => "FLV video",
            Self::Wav => "WAV audio",
            Self::Html => "web page",
            Self::Json => "JSON data",
            Self::Unknown => "unknown data",
        }
    }
}

/// Classifies a response from its first bytes. `content_type` is only a tie-breaker.
pub fn classify(bytes: &[u8], content_type: Option<&str>) -> MediaKind {
    let text_start = skip_text_prefix(bytes);
    let head = &bytes[text_start..bytes.len().min(text_start + 4096)];
    if head.len() >= 7 && head[..7].eq_ignore_ascii_case(b"#EXTM3U") {
        return MediaKind::Hls;
    }
    if head.first() == Some(&b'<') {
        let lower: Vec<u8> = head.iter().map(u8::to_ascii_lowercase).collect();
        let has = |needle: &[u8]| lower.windows(needle.len()).any(|window| window == needle);
        if has(b"<mpd") {
            return MediaKind::Dash;
        }
        if has(b"<smoothstreamingmedia") {
            return MediaKind::Smooth;
        }
        if has(b"<!doctype html") || has(b"<html") || has(b"<head") || has(b"<body") {
            return MediaKind::Html;
        }
    }
    if matches!(head.first(), Some(b'{') | Some(b'[')) {
        return MediaKind::Json;
    }

    if bytes.len() >= 12 {
        match &bytes[4..8] {
            b"ftyp" | b"styp" | b"moov" | b"mdat" | b"free" | b"wide" | b"skip" => {
                return MediaKind::Mp4
            }
            _ => {}
        }
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        let window = &bytes[..bytes.len().min(64)];
        return if window.windows(4).any(|part| part == b"webm") {
            MediaKind::WebM
        } else {
            MediaKind::Matroska
        };
    }
    if bytes.len() >= 189 + 188 && bytes[0] == 0x47 && bytes[188] == 0x47 && bytes[376] == 0x47 {
        return MediaKind::MpegTs;
    }
    if bytes.starts_with(b"OggS") {
        return MediaKind::Ogg;
    }
    if bytes.starts_with(b"fLaC") {
        return MediaKind::Flac;
    }
    if bytes.starts_with(b"FLV\x01") {
        return MediaKind::Flv;
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return MediaKind::Wav;
    }
    if bytes.starts_with(b"ID3") || (bytes.len() > 2 && bytes[0] == 0xFF && bytes[1] & 0xE0 == 0xE0)
    {
        return MediaKind::Mp3;
    }

    // Too little data to say: let a precise Content-Type decide.
    if bytes.len() < 12 {
        match content_type {
            Some("video/mp4") | Some("audio/mp4") => return MediaKind::Mp4,
            Some("video/webm") | Some("audio/webm") => return MediaKind::WebM,
            Some("audio/mpeg") => return MediaKind::Mp3,
            _ => {}
        }
    }
    MediaKind::Unknown
}

fn skip_text_prefix(bytes: &[u8]) -> usize {
    let mut index = 0;
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        index = 3;
    }
    while index < bytes.len() && bytes[index].is_ascii_whitespace() {
        index += 1;
    }
    // An XML prolog and comments may come before <MPD.
    loop {
        let rest = &bytes[index..];
        if rest.starts_with(b"<?") {
            match rest.windows(2).position(|pair| pair == b"?>") {
                Some(end) => index += end + 2,
                None => break,
            }
        } else if rest.starts_with(b"<!--") {
            match rest.windows(3).position(|pair| pair == b"-->") {
                Some(end) => index += end + 3,
                None => break,
            }
        } else {
            break;
        }
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
    }
    index
}

#[allow(dead_code)] // used by the Phase 2 extension/picker work
/// Should a URL with this path/extension be fetched as a stand-alone media segment? Used to refuse
/// users selecting one fragment as if it were a video.
pub fn looks_like_segment_name(url: &str) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    path.ends_with(".ts")
        || path.ends_with(".m4s")
        || path.ends_with(".cmfv")
        || path.ends_with(".cmfa")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mp4() -> Vec<u8> {
        let mut data = vec![0, 0, 0, 0x20];
        data.extend_from_slice(b"ftypisom");
        data.resize(64, 0);
        data
    }

    #[test]
    fn identifies_manifests_by_content_not_by_extension() {
        assert_eq!(
            classify(b"#EXTM3U\n#EXT-X-VERSION:3\n", Some("text/plain")),
            MediaKind::Hls
        );
        assert_eq!(classify(b"\xEF\xBB\xBF\n#EXTM3U\n", None), MediaKind::Hls);
        let mpd = b"<?xml version=\"1.0\"?>\n<!-- generated -->\n<MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\" type=\"static\">";
        assert_eq!(
            classify(mpd, Some("application/octet-stream")),
            MediaKind::Dash
        );
        assert_eq!(
            classify(b"<SmoothStreamingMedia MajorVersion=\"2\">", None),
            MediaKind::Smooth
        );
    }

    #[test]
    fn identifies_container_signatures() {
        assert_eq!(
            classify(&mp4(), Some("application/octet-stream")),
            MediaKind::Mp4
        );
        let mut webm = vec![
            0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x86, 0x81, 0x01, 0x42, 0x82, 0x84,
        ];
        webm.extend_from_slice(b"webm");
        webm.resize(64, 0);
        assert_eq!(classify(&webm, None), MediaKind::WebM);
        let mut mkv = vec![0x1A, 0x45, 0xDF, 0xA3];
        mkv.extend_from_slice(b"matroska");
        mkv.resize(64, 0);
        assert_eq!(classify(&mkv, None), MediaKind::Matroska);
        let mut ts = vec![0u8; 1000];
        for index in (0..1000).step_by(188) {
            ts[index] = 0x47;
        }
        assert_eq!(classify(&ts, None), MediaKind::MpegTs);
        assert_eq!(
            classify(b"ID3\x04\x00\x00\x00\x00\x00\x00abcdef", None),
            MediaKind::Mp3
        );
    }

    #[test]
    fn web_pages_and_json_are_not_media() {
        assert_eq!(
            classify(b"<!DOCTYPE html><html>", Some("video/mp4")),
            MediaKind::Html
        );
        assert_eq!(
            classify(b"{\"error\":\"expired\"}", Some("video/mp4")),
            MediaKind::Json
        );
        assert_eq!(
            classify(
                b"\x00\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\x0c",
                None
            ),
            MediaKind::Unknown
        );
    }

    #[test]
    fn segments_are_recognised_by_name() {
        assert!(looks_like_segment_name(
            "https://x.example/a/seg-12.ts?token=1"
        ));
        assert!(looks_like_segment_name("https://x.example/a/chunk.m4s"));
        assert!(!looks_like_segment_name("https://x.example/getvid?evid=1"));
    }
}
