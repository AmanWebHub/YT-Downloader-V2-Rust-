//! HLS (RFC 8216) master/media playlist parsing.

use super::manifest::*;
use std::sync::Arc;

pub fn resolve(base: &str, reference: &str) -> Result<String, StreamError> {
    let base = url::Url::parse(base).map_err(|_| StreamError::Invalid(format!("bad base URL")))?;
    base.join(reference.trim())
        .map(|joined| joined.to_string())
        .map_err(|_| StreamError::Invalid("a playlist entry is not a valid URL".to_owned()))
}

/// `KEY=value,KEY2="quoted, value"` → pairs. Keys are upper-cased.
pub fn parse_attributes(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        while index < chars.len() && (chars[index] == ',' || chars[index].is_whitespace()) {
            index += 1;
        }
        let key_start = index;
        while index < chars.len() && chars[index] != '=' && chars[index] != ',' {
            index += 1;
        }
        if index >= chars.len() || chars[index] != '=' {
            continue;
        }
        let key: String = chars[key_start..index]
            .iter()
            .collect::<String>()
            .trim()
            .to_ascii_uppercase();
        index += 1;
        let mut value = String::new();
        if index < chars.len() && chars[index] == '"' {
            index += 1;
            while index < chars.len() && chars[index] != '"' {
                value.push(chars[index]);
                index += 1;
            }
            index += 1;
        } else {
            while index < chars.len() && chars[index] != ',' {
                value.push(chars[index]);
                index += 1;
            }
        }
        out.push((key, value.trim().to_owned()));
    }
    out
}

fn attribute<'a>(attributes: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

fn parse_resolution(value: &str) -> (u32, u32) {
    value
        .split_once(['x', 'X'])
        .and_then(|(width, height)| Some((width.trim().parse().ok()?, height.trim().parse().ok()?)))
        .unwrap_or((0, 0))
}

fn has_video_codec(codecs: &str) -> bool {
    codecs.split(',').any(|codec| {
        let codec = codec.trim().to_ascii_lowercase();
        [
            "avc", "hvc", "hev", "vp0", "vp8", "vp9", "av01", "dvh", "mp4v", "theora",
        ]
        .iter()
        .any(|prefix| codec.starts_with(prefix))
    })
}

fn drm_system_from_key(attributes: &[(String, String)]) -> Option<String> {
    let method = attribute(attributes, "METHOD")
        .unwrap_or("NONE")
        .to_ascii_uppercase();
    let format = attribute(attributes, "KEYFORMAT")
        .unwrap_or("identity")
        .to_ascii_lowercase();
    if method == "NONE" {
        return None;
    }
    if format.contains("edef8ba9") {
        return Some("Widevine".to_owned());
    }
    if format.contains("streamingkeydelivery")
        || format.contains("fps")
        || format.contains("94ce86fb")
    {
        return Some("FairPlay".to_owned());
    }
    if format.contains("9a04f079") || format.contains("playready") {
        return Some("PlayReady".to_owned());
    }
    if method.starts_with("SAMPLE-AES") {
        return Some(format!("{method} sample encryption"));
    }
    if method != "AES-128" || format != "identity" {
        return Some(format!("{method}, key format {format}"));
    }
    None
}

pub fn is_master(text: &str) -> bool {
    text.lines()
        .any(|line| line.trim_start().starts_with("#EXT-X-STREAM-INF"))
}

/// Parses either a master playlist (variants and renditions) or a media playlist.
pub fn parse(text: &str, url: &str) -> Result<StreamManifest, StreamError> {
    if !text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("#EXTM3U")
    {
        return Err(StreamError::Invalid(
            "the playlist does not start with #EXTM3U".to_owned(),
        ));
    }
    if is_master(text) {
        parse_master(text, url)
    } else {
        let plan = parse_media(text, url)?;
        Ok(StreamManifest {
            kind: ManifestKind::Hls,
            url: url.to_owned(),
            video: Vec::new(),
            audio: Vec::new(),
            subtitles: Vec::new(),
            live: plan.live,
            drm_systems: Vec::new(),
            direct_plan: Some(plan),
        })
    }
}

fn parse_master(text: &str, url: &str) -> Result<StreamManifest, StreamError> {
    let mut video = Vec::new();
    let mut audio = Vec::new();
    let mut subtitles = Vec::new();
    let mut drm_systems: Vec<String> = Vec::new();
    let mut pending: Option<Vec<(String, String)>> = None;

    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if let Some(rest) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            pending = Some(parse_attributes(rest));
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA:") {
            let attributes = parse_attributes(rest);
            let kind = attribute(&attributes, "TYPE")
                .unwrap_or("")
                .to_ascii_uppercase();
            let uri = attribute(&attributes, "URI")
                .map(|uri| resolve(url, uri))
                .transpose()?;
            let language = attribute(&attributes, "LANGUAGE").map(str::to_owned);
            let name = attribute(&attributes, "NAME").unwrap_or("").to_owned();
            match kind.as_str() {
                "AUDIO" => audio.push(AudioTrack {
                    id: format!("hls-audio-{}", audio.len()),
                    group: attribute(&attributes, "GROUP-ID").map(str::to_owned),
                    language,
                    name,
                    codecs: String::new(),
                    bandwidth: 0,
                    channels: attribute(&attributes, "CHANNELS").map(str::to_owned),
                    is_default: attribute(&attributes, "DEFAULT")
                        .is_some_and(|v| v.eq_ignore_ascii_case("YES")),
                    protected: false,
                    source: uri.map(TrackSource::HlsPlaylist),
                }),
                "SUBTITLES" => subtitles.push(SubtitleTrack {
                    id: format!("hls-sub-{}", subtitles.len()),
                    language,
                    name,
                    url: uri,
                }),
                _ => {}
            }
        } else if let Some(rest) = line.strip_prefix("#EXT-X-SESSION-KEY:") {
            if let Some(system) = drm_system_from_key(&parse_attributes(rest)) {
                if !drm_systems.contains(&system) {
                    drm_systems.push(system);
                }
            }
        } else if !line.starts_with('#') {
            if let Some(attributes) = pending.take() {
                let (width, height) = attribute(&attributes, "RESOLUTION")
                    .map(parse_resolution)
                    .unwrap_or((0, 0));
                let codecs = attribute(&attributes, "CODECS").unwrap_or("").to_owned();
                let bandwidth = attribute(&attributes, "BANDWIDTH")
                    .or_else(|| attribute(&attributes, "AVERAGE-BANDWIDTH"))
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0);
                let audio_only = width == 0 && !codecs.is_empty() && !has_video_codec(&codecs);
                video.push(VideoTrack {
                    id: format!("hls-{}", video.len()),
                    width,
                    height,
                    bandwidth,
                    codecs,
                    frame_rate: attribute(&attributes, "FRAME-RATE")
                        .and_then(|value| value.parse().ok()),
                    audio_group: attribute(&attributes, "AUDIO").map(str::to_owned),
                    audio_only,
                    protected: false,
                    source: TrackSource::HlsPlaylist(resolve(url, line)?),
                });
            }
        }
    }
    if video.is_empty() {
        return Err(StreamError::Invalid(
            "the master playlist lists no streams".to_owned(),
        ));
    }
    Ok(StreamManifest {
        kind: ManifestKind::Hls,
        url: url.to_owned(),
        video,
        audio,
        subtitles,
        live: false,
        drm_systems,
        direct_plan: None,
    })
}

/// Parses a media playlist into a segment plan. DRM key formats are refused.
pub fn parse_media(text: &str, url: &str) -> Result<SegmentPlan, StreamError> {
    let mut plan = SegmentPlan {
        live: true,
        ..SegmentPlan::default()
    };
    let mut sequence: u64 = 0;
    let mut duration = 0.0f64;
    let mut key: Option<Arc<KeyInfo>> = None;
    let mut byte_range: Option<(u64, u64)> = None;
    let mut next_offset: u64 = 0;
    let mut pending_duration: Option<f64> = None;
    let mut vod = false;

    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            sequence = rest.trim().parse().unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("#EXT-X-PLAYLIST-TYPE:") {
            vod = rest.trim().eq_ignore_ascii_case("VOD");
        } else if line.starts_with("#EXT-X-ENDLIST") {
            plan.live = false;
        } else if let Some(rest) = line.strip_prefix("#EXTINF:") {
            pending_duration = rest
                .split(',')
                .next()
                .and_then(|value| value.trim().parse().ok());
        } else if let Some(rest) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            let (length, offset) = match rest.trim().split_once('@') {
                Some((length, offset)) => (
                    length.parse().unwrap_or(0),
                    offset.parse().unwrap_or(next_offset),
                ),
                None => (rest.trim().parse().unwrap_or(0), next_offset),
            };
            byte_range = Some((offset, length));
            next_offset = offset + length;
        } else if let Some(rest) = line.strip_prefix("#EXT-X-KEY:") {
            let attributes = parse_attributes(rest);
            if let Some(system) = drm_system_from_key(&attributes) {
                return Err(StreamError::Drm(system));
            }
            let method = attribute(&attributes, "METHOD")
                .unwrap_or("NONE")
                .to_ascii_uppercase();
            key = if method == "AES-128" {
                let uri = attribute(&attributes, "URI")
                    .ok_or_else(|| StreamError::Invalid("an AES-128 key has no URI".to_owned()))?;
                let key_url = resolve(url, uri)?;
                if !key_url.starts_with("http://") && !key_url.starts_with("https://") {
                    return Err(StreamError::Unsupported(
                        "the key is not delivered over HTTP(S)".to_owned(),
                    ));
                }
                Some(Arc::new(KeyInfo {
                    uri: key_url,
                    iv: attribute(&attributes, "IV").and_then(parse_iv),
                }))
            } else {
                None
            };
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            let attributes = parse_attributes(rest);
            let uri = attribute(&attributes, "URI")
                .ok_or_else(|| StreamError::Invalid("EXT-X-MAP without URI".to_owned()))?;
            let range = attribute(&attributes, "BYTERANGE").and_then(|value| {
                let (length, offset) = value.split_once('@')?;
                Some((offset.parse().ok()?, length.parse().ok()?))
            });
            plan.init = Some(SegmentRef {
                url: resolve(url, uri)?,
                range,
                duration: 0.0,
                sequence: 0,
                key: key.clone(),
            });
        } else if !line.starts_with('#') {
            let length = pending_duration.take().unwrap_or(0.0);
            plan.segments.push(SegmentRef {
                url: resolve(url, line)?,
                range: byte_range.take(),
                duration: length,
                sequence,
                key: key.clone(),
            });
            duration += length;
            sequence += 1;
        }
    }
    if vod {
        plan.live = false;
    }
    if plan.segments.is_empty() {
        return Err(StreamError::Invalid(
            "the media playlist lists no segments".to_owned(),
        ));
    }
    plan.duration = duration;
    Ok(plan)
}

fn parse_iv(value: &str) -> Option<[u8; 16]> {
    let hex = value
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    if hex.is_empty() || hex.len() > 32 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let padded = format!("{hex:0>32}");
    let mut iv = [0u8; 16];
    for (index, byte) in iv.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&padded[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(iv)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MASTER: &str = "#EXTM3U\n#EXT-X-VERSION:6\n\
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"English\",LANGUAGE=\"en\",DEFAULT=YES,URI=\"audio_en.m3u8\"\n\
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"Deutsch\",LANGUAGE=\"de\",URI=\"audio_de.m3u8\"\n\
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"English\",LANGUAGE=\"en\",URI=\"subs_en.m3u8\"\n\
#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360,CODECS=\"avc1.4d401e,mp4a.40.2\",FRAME-RATE=24,AUDIO=\"aud\"\nv360.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=2800000,RESOLUTION=1280x720,CODECS=\"avc1.4d401f,mp4a.40.2\",AUDIO=\"aud\"\nv720.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080,CODECS=\"avc1.640028,mp4a.40.2\",AUDIO=\"aud\"\nhttps://cdn.example/v1080.m3u8?t=abc\n\
#EXT-X-STREAM-INF:BANDWIDTH=64000,CODECS=\"mp4a.40.2\"\naudio_only.m3u8\n";

    #[test]
    fn master_playlist_tracks_resolutions_audio_and_subtitles() {
        let manifest = parse(MASTER, "https://host.example/path/master.m3u8").unwrap();
        assert_eq!(manifest.video.len(), 4);
        assert_eq!(manifest.video[0].height, 360);
        assert_eq!(manifest.video[0].frame_rate, Some(24.0));
        assert_eq!(
            manifest.video[2].source,
            TrackSource::HlsPlaylist("https://cdn.example/v1080.m3u8?t=abc".to_owned())
        );
        assert_eq!(
            manifest.video[1].source,
            TrackSource::HlsPlaylist("https://host.example/path/v720.m3u8".to_owned())
        );
        assert!(manifest.video[3].audio_only);
        assert_eq!(manifest.audio.len(), 2);
        assert_eq!(manifest.audio[1].language.as_deref(), Some("de"));
        assert_eq!(manifest.subtitles.len(), 1);
    }

    #[test]
    fn quality_selection_honours_the_cap_and_ignores_audio_only() {
        let manifest = parse(MASTER, "https://host.example/path/master.m3u8").unwrap();
        assert_eq!(pick_video(&manifest.video, None).unwrap().height, 1080);
        assert_eq!(pick_video(&manifest.video, Some(720)).unwrap().height, 720);
        assert_eq!(pick_video(&manifest.video, Some(480)).unwrap().height, 360);
        assert_eq!(pick_video(&manifest.video, Some(100)).unwrap().height, 360);
        let audio = pick_audio(&manifest.audio, Some("aud")).unwrap();
        assert_eq!(audio.language.as_deref(), Some("en"));
    }

    #[test]
    fn media_playlist_with_aes128_and_map() {
        let text = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-MEDIA-SEQUENCE:7\n\
#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\",IV=0x000102030405060708090A0B0C0D0E0F\n\
#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:4.0,\nseg0.m4s\n#EXTINF:3.5,\nseg1.m4s\n#EXT-X-ENDLIST\n";
        let plan = parse_media(text, "https://h.example/a/media.m3u8").unwrap();
        assert!(!plan.live);
        assert_eq!(plan.segments.len(), 2);
        assert_eq!(plan.segments[0].sequence, 7);
        assert_eq!(plan.segments[1].url, "https://h.example/a/seg1.m4s");
        assert_eq!(
            plan.init.as_ref().unwrap().url,
            "https://h.example/a/init.mp4"
        );
        let key = plan.segments[0].key.as_ref().unwrap();
        assert_eq!(key.uri, "https://h.example/a/key.bin");
        assert_eq!(key.iv.unwrap()[15], 0x0f);
        assert!((plan.duration - 7.5).abs() < 1e-9);
    }

    #[test]
    fn drm_protected_playlists_are_refused() {
        let sample = "#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://x\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n#EXTINF:4,\na.ts\n#EXT-X-ENDLIST\n";
        assert!(matches!(
            parse_media(sample, "https://h.example/m.m3u8"),
            Err(StreamError::Drm(_))
        ));
        let widevine = "#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES-CTR,URI=\"data:text/plain;base64,AAAA\",KEYFORMAT=\"urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed\"\n#EXTINF:4,\na.ts\n";
        assert!(matches!(
            parse_media(widevine, "https://h.example/m.m3u8"),
            Err(StreamError::Drm(_))
        ));
    }

    #[test]
    fn byte_ranges_live_flag_and_errors() {
        let text = "#EXTM3U\n#EXTINF:2,\n#EXT-X-BYTERANGE:100@0\nf.ts\n#EXTINF:2,\n#EXT-X-BYTERANGE:50\nf.ts\n";
        let plan = parse_media(text, "https://h.example/m.m3u8").unwrap();
        assert!(plan.live);
        assert_eq!(plan.segments[0].range, Some((0, 100)));
        assert_eq!(plan.segments[1].range, Some((100, 50)));
        assert!(matches!(
            parse("<html>", "https://h.example/x"),
            Err(StreamError::Invalid(_))
        ));
        assert!(matches!(
            parse_media("#EXTM3U\n", "https://h.example/x"),
            Err(StreamError::Invalid(_))
        ));
    }
}
