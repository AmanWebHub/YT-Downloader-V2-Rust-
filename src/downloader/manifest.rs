//! Types shared by the HLS and DASH parsers and the stream engine.

use super::http::HttpError;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamError {
    Network(HttpError),
    /// The manifest could not be understood.
    Invalid(String),
    /// A valid feature that the built-in engine does not implement yet.
    Unsupported(String),
    /// DRM-protected media. YTDownloader never bypasses DRM.
    Drm(String),
    /// A required external program is missing.
    MissingTool(String),
    Ffmpeg(String),
    Io(String),
    Cancelled,
}

impl std::fmt::Display for StreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(error) => write!(f, "{error}"),
            Self::Invalid(text) => write!(f, "Invalid manifest: {text}"),
            Self::Unsupported(text) => write!(f, "Not supported yet: {text}"),
            Self::Drm(text) => write!(
                f,
                "This stream is DRM-protected ({text}). YTDownloader does not bypass DRM, so it cannot be downloaded."
            ),
            Self::MissingTool(text) => write!(f, "{text}"),
            Self::Ffmpeg(text) => write!(f, "FFmpeg failed: {text}"),
            Self::Io(text) => write!(f, "File error: {text}"),
            Self::Cancelled => write!(f, "The download was cancelled."),
        }
    }
}

impl From<HttpError> for StreamError {
    fn from(error: HttpError) -> Self {
        match error {
            HttpError::Cancelled => Self::Cancelled,
            other => Self::Network(other),
        }
    }
}

impl From<std::io::Error> for StreamError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// HLS `EXT-X-KEY` for AES-128 (the only encryption the engine decrypts, and only with a key the
/// server hands out through ordinary authorised access).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInfo {
    pub uri: String,
    pub iv: Option<[u8; 16]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SegmentRef {
    pub url: String,
    /// `(offset, length)` when the segment is a byte range of a larger file.
    pub range: Option<(u64, u64)>,
    pub duration: f64,
    pub sequence: u64,
    pub key: Option<Arc<KeyInfo>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SegmentPlan {
    /// fMP4 initialisation segment (`EXT-X-MAP` / DASH `initialization`).
    pub init: Option<SegmentRef>,
    pub segments: Vec<SegmentRef>,
    pub duration: f64,
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TrackSource {
    /// An HLS media playlist that still has to be downloaded and parsed.
    HlsPlaylist(String),
    /// Segments already known (DASH).
    Planned(SegmentPlan),
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoTrack {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub bandwidth: u64,
    pub codecs: String,
    pub frame_rate: Option<f64>,
    /// HLS: the `AUDIO` group whose renditions belong to this variant.
    pub audio_group: Option<String>,
    /// True for audio-only variants listed in a master playlist.
    pub audio_only: bool,
    pub protected: bool,
    pub source: TrackSource,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioTrack {
    pub id: String,
    pub group: Option<String>,
    pub language: Option<String>,
    pub name: String,
    pub codecs: String,
    pub bandwidth: u64,
    pub channels: Option<String>,
    pub is_default: bool,
    pub protected: bool,
    /// `None`: the audio is multiplexed inside the video variant.
    pub source: Option<TrackSource>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleTrack {
    pub id: String,
    pub language: Option<String>,
    pub name: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestKind {
    Hls,
    Dash,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreamManifest {
    pub kind: ManifestKind,
    pub url: String,
    pub video: Vec<VideoTrack>,
    pub audio: Vec<AudioTrack>,
    pub subtitles: Vec<SubtitleTrack>,
    pub live: bool,
    /// DRM systems named by the manifest (empty when none).
    pub drm_systems: Vec<String>,
    /// A media playlist that was given directly (no master): its plan.
    pub direct_plan: Option<SegmentPlan>,
}

/// Highest resolution allowed by the user's quality choice.
pub fn pick_video(tracks: &[VideoTrack], max_height: Option<u32>) -> Option<&VideoTrack> {
    let candidates: Vec<&VideoTrack> = tracks.iter().filter(|track| !track.audio_only).collect();
    let rank = |track: &&VideoTrack| (track.height, track.bandwidth);
    match max_height {
        None => candidates.iter().copied().max_by_key(rank),
        Some(cap) => candidates
            .iter()
            .copied()
            .filter(|track| track.height > 0 && track.height <= cap)
            .max_by_key(rank)
            // Nothing small enough, or no sizes known: take the closest sensible choice.
            .or_else(|| {
                candidates
                    .iter()
                    .copied()
                    .filter(|track| track.height == 0)
                    .max_by_key(|track| track.bandwidth)
            })
            .or_else(|| candidates.iter().copied().min_by_key(rank)),
    }
}

/// The audio rendition to use alongside a video track.
pub fn pick_audio<'a>(tracks: &'a [AudioTrack], group: Option<&str>) -> Option<&'a AudioTrack> {
    let in_group: Vec<&AudioTrack> = tracks
        .iter()
        .filter(|track| group.is_none() || track.group.as_deref() == group || track.group.is_none())
        .collect();
    let pool = if in_group.is_empty() {
        tracks.iter().collect()
    } else {
        in_group
    };
    pool.iter()
        .copied()
        .max_by_key(|track| (track.is_default, track.bandwidth))
}

pub fn max_height_for(quality: super::Quality) -> Option<u32> {
    match quality {
        super::Quality::Best => None,
        super::Quality::Up1080 => Some(1080),
        super::Quality::Up720 => Some(720),
    }
}
