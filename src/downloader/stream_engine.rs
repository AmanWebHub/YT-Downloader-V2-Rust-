//! Built-in HLS/DASH engine: parse → choose tracks → download segments → mux with FFmpeg.
//!
//! This engine never decrypts DRM. It is used for streams yt-dlp could not handle, and it reports
//! precise errors instead of silently switching to another engine.

use super::dash;
use super::hls;
use super::http::{self, fetch_text, NetOptions};
use super::manifest::*;
use super::segment::{download_track, SegmentProgress};
use super::sniff::MediaKind;
use super::tools::{bundled_bin_dir, bundled_tool, new_command};
use super::{DownloadFormat, Message, Quality};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;

const MAX_MANIFEST_BYTES: u64 = 8 * 1024 * 1024;

pub struct StreamJob<'a> {
    pub url: &'a str,
    pub kind: MediaKind,
    pub format: DownloadFormat,
    pub quality: Quality,
    pub opts: &'a NetOptions,
    /// Per-download resume workspace (inside `.temp`).
    pub workspace: &'a Path,
    pub output_folder: &'a Path,
    pub stem: &'a str,
}

/// What the engine chose (also useful for diagnostics and the future picker).
#[derive(Debug, Clone, Default)]
pub struct Choice {
    pub video: Option<String>,
    pub audio: Option<String>,
    pub container: &'static str,
}

pub fn describe_video(track: &VideoTrack) -> String {
    let mut parts = Vec::new();
    if track.height > 0 {
        parts.push(format!("{}x{}", track.width, track.height));
    }
    if track.bandwidth > 0 {
        parts.push(format!("{} kbps", track.bandwidth / 1000));
    }
    if !track.codecs.is_empty() {
        parts.push(track.codecs.clone());
    }
    if parts.is_empty() {
        track.id.clone()
    } else {
        parts.join(", ")
    }
}

pub fn run(job: &StreamJob, report: &dyn Fn(Message)) -> Result<PathBuf, StreamError> {
    let agent = http::agent();
    let say = |text: &str, fraction: Option<f32>| {
        report(Message::Progress {
            text: text.to_owned(),
            fraction,
        })
    };

    say("Reading the stream manifest…", None);
    let text = fetch_text(&agent, job.url, job.opts, MAX_MANIFEST_BYTES)?;
    let manifest = match job.kind {
        MediaKind::Dash => dash::parse(&text, job.url)?,
        _ => hls::parse(&text, job.url)?,
    };
    if manifest.kind == ManifestKind::Hls && !manifest.drm_systems.is_empty() {
        return Err(StreamError::Drm(manifest.drm_systems.join(", ")));
    }
    if manifest.live {
        return Err(StreamError::Unsupported(
            "live streams are not supported by the built-in engine".to_owned(),
        ));
    }

    // Choose the tracks.
    let audio_only_request = job.format == DownloadFormat::Audio;
    let mut video_plan: Option<SegmentPlan> = None;
    let mut audio_plan: Option<SegmentPlan> = None;
    let mut choice = Choice {
        container: "mp4",
        ..Choice::default()
    };
    let mut codec_hint = String::new();

    if let Some(plan) = manifest.direct_plan.clone() {
        video_plan = Some(plan);
    } else {
        let video = pick_video(&manifest.video, max_height_for(job.quality));
        let audio_only_variant = manifest.video.iter().find(|track| track.audio_only);
        let selected = match (video, audio_only_request) {
            (Some(track), false) => Some(track),
            (Some(track), true) if audio_only_variant.is_none() && manifest.audio.is_empty() => {
                Some(track)
            }
            _ => None,
        };
        if let Some(track) = selected {
            if track.protected {
                return Err(StreamError::Drm(manifest.drm_systems.join(", ")));
            }
            choice.video = Some(describe_video(track));
            codec_hint.push_str(&track.codecs);
            video_plan = Some(resolve_plan(&agent, job, &track.source)?);
            let audio = pick_audio(&manifest.audio, track.audio_group.as_deref());
            if let Some(audio) = audio.filter(|audio| audio.source.is_some()) {
                if audio.protected {
                    return Err(StreamError::Drm(manifest.drm_systems.join(", ")));
                }
                choice.audio = Some(
                    format!(
                        "{} {}",
                        audio.language.as_deref().unwrap_or("default"),
                        audio.name
                    )
                    .trim()
                    .to_owned(),
                );
                codec_hint.push(',');
                codec_hint.push_str(&audio.codecs);
                audio_plan = Some(resolve_plan(
                    &agent,
                    job,
                    audio.source.as_ref().expect("checked"),
                )?);
            }
        } else {
            // Audio-only output: an audio rendition, or an audio-only variant.
            let audio = pick_audio(&manifest.audio, None).filter(|audio| audio.source.is_some());
            if let Some(audio) = audio {
                codec_hint.push_str(&audio.codecs);
                audio_plan = Some(resolve_plan(
                    &agent,
                    job,
                    audio.source.as_ref().expect("checked"),
                )?);
            } else if let Some(variant) = audio_only_variant {
                audio_plan = Some(resolve_plan(&agent, job, &variant.source)?);
            } else {
                return Err(StreamError::Invalid(
                    "the manifest lists no usable audio or video stream".to_owned(),
                ));
            }
        }
    }
    for plan in video_plan.iter().chain(audio_plan.iter()) {
        if plan.live {
            return Err(StreamError::Unsupported(
                "live streams are not supported by the built-in engine".to_owned(),
            ));
        }
    }

    let detail = match (&choice.video, &choice.audio) {
        (Some(video), Some(audio)) => format!("video {video}; audio {audio}"),
        (Some(video), None) => format!("video {video}"),
        (None, Some(audio)) => format!("audio {audio}"),
        _ => "stream".to_owned(),
    };
    say(&format!("Downloading {detail}…"), Some(0.0));

    // Download each track; progress is shared between them.
    std::fs::create_dir_all(job.workspace)?;
    let track_count = video_plan.is_some() as usize + audio_plan.is_some() as usize;
    let mut track_files: Vec<PathBuf> = Vec::new();
    let mut index = 0usize;
    for (label, plan) in [("video", &video_plan), ("audio", &audio_plan)] {
        let Some(plan) = plan else { continue };
        let out = job.workspace.join(format!("{label}.track"));
        let base = index as f32 / track_count as f32;
        let span = 0.9 / track_count as f32;
        let sub_workspace = job.workspace.join(label);
        download_track(
            &agent,
            job.opts,
            plan,
            &sub_workspace,
            &out,
            &|p: SegmentProgress| {
                let fraction = base * 0.9 + span * p.done as f32 / p.total.max(1) as f32;
                report(Message::Progress {
                    text: format!("Downloading {label}: segment {} of {}", p.done, p.total),
                    fraction: Some(fraction.min(0.9)),
                });
            },
        )?;
        // Keep downloaded segment files until FFmpeg has successfully muxed the tracks.
        // If muxing fails, the .temp workspace then contains the original fragments for
        // diagnosis and a retry does not have to fetch every segment again.
        track_files.push(out);
        index += 1;
    }

    say("Merging with FFmpeg…", Some(0.92));
    let has_video = video_plan.is_some();
    let container = if audio_only_request {
        "mp3"
    } else {
        choose_container(&codec_hint)
    };
    choice.container = container;
    let final_path = mux(
        &track_files,
        has_video && !audio_only_request,
        audio_only_request,
        container,
        job,
        &codec_hint,
    )?;
    // The joined tracks are intermediate files; the finished file is in place.
    for file in &track_files {
        let _ = std::fs::remove_file(file);
    }
    for label in ["video", "audio"] {
        let _ = std::fs::remove_dir_all(job.workspace.join(label));
    }
    Ok(final_path)
}

fn resolve_plan(
    agent: &ureq::Agent,
    job: &StreamJob,
    source: &TrackSource,
) -> Result<SegmentPlan, StreamError> {
    match source {
        TrackSource::Planned(plan) => Ok(plan.clone()),
        TrackSource::HlsPlaylist(url) => {
            let text = fetch_text(agent, url, job.opts, MAX_MANIFEST_BYTES)?;
            hls::parse_media(&text, url)
        }
    }
}

/// MP4 when every known codec fits in it, otherwise Matroska. Unknown codecs (plain MPEG-TS) → MP4.
pub fn choose_container(codecs: &str) -> &'static str {
    let lower = codecs.to_ascii_lowercase();
    let needs_mkv = [
        "vp8", "vp9", "vp09", "vorbis", "opus", "theora", "flac", "wvtt", "stpp",
    ]
    .iter()
    .any(|codec| lower.contains(codec));
    if needs_mkv {
        "mkv"
    } else {
        "mp4"
    }
}

fn describe_track(path: &Path) -> String {
    let name = path.file_name().and_then(|value| value.to_str()).unwrap_or("track");
    let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    let mut prefix = vec![0u8; 1024];
    let read = std::fs::File::open(path)
        .and_then(|mut file| file.read(&mut prefix))
        .unwrap_or(0);
    prefix.truncate(read);
    let kind = super::sniff::classify(&prefix, None);
    format!("{name}: {size} bytes, detected {}", kind.label())
}

fn mux(
    tracks: &[PathBuf],
    has_video: bool,
    audio_only: bool,
    container: &str,
    job: &StreamJob,
    codecs: &str,
) -> Result<PathBuf, StreamError> {
    let bin_dir = bundled_bin_dir().ok_or_else(|| {
        StreamError::MissingTool(
            "Could not find the bin folder that contains ffmpeg.exe.".to_owned(),
        )
    })?;
    let ffmpeg = bundled_tool(&bin_dir, "ffmpeg").ok_or_else(|| {
        StreamError::MissingTool(format!("ffmpeg.exe was not found in {}", bin_dir.display()))
    })?;
    let attempt = |container: &str| -> Result<PathBuf, StreamError> {
        let temp_out = job.workspace.join(format!("mux-output.{container}"));
        let _ = std::fs::remove_file(&temp_out);
        let mut command = new_command(&ffmpeg);
        command.args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin"]);
        for track in tracks {
            command.arg("-i").arg(track);
        }
        if audio_only {
            command.args(["-vn", "-map", "0:a:0", "-c:a", "libmp3lame", "-q:a", "2"]);
        } else if tracks.len() >= 2 {
            command.args(["-map", "0:v:0", "-map", "1:a:0", "-c", "copy"]);
        } else if has_video {
            command.args(["-map", "0:v:0", "-map", "0:a:0?", "-c", "copy"]);
        } else {
            command.args(["-map", "0:a:0", "-c", "copy"]);
        }
        if container == "mp4" {
            command.args(["-movflags", "+faststart"]);
        }
        command
            .arg(&temp_out)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let output = command.output().map_err(|error| {
            StreamError::MissingTool(format!("Could not start FFmpeg: {error}"))
        })?;
        if !output.status.success() {
            let text = String::from_utf8_lossy(&output.stderr);
            let lines: Vec<&str> = text
                .lines()
                .filter(|line| !line.trim().is_empty())
                .collect();
            let tail = lines[lines.len().saturating_sub(3)..].join(" | ");
            let _ = std::fs::remove_file(&temp_out);
            let input_details = tracks
                .iter()
                .map(|path| describe_track(path))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(StreamError::Ffmpeg(if tail.is_empty() {
                format!("unknown error; input details: {input_details}")
            } else {
                format!("{tail}; input details: {input_details}")
            }));
        }
        let size = std::fs::metadata(&temp_out)
            .map(|meta| meta.len())
            .unwrap_or(0);
        if size == 0 {
            return Err(StreamError::Ffmpeg("it produced an empty file".to_owned()));
        }
        let final_path = job
            .output_folder
            .join(format!("{}.{}", job.stem, container));
        std::fs::create_dir_all(job.output_folder)?;
        if std::fs::rename(&temp_out, &final_path).is_err() {
            std::fs::copy(&temp_out, &final_path)?;
            let _ = std::fs::remove_file(&temp_out);
        }
        Ok(final_path)
    };
    match attempt(container) {
        Err(StreamError::Ffmpeg(first))
            if container == "mp4" && !audio_only && codecs.trim().is_empty() =>
        {
            // Unknown codecs may not fit MP4; Matroska accepts nearly everything. Say so openly.
            attempt("mkv")
                .map_err(|second| StreamError::Ffmpeg(format!("MP4: {first}; MKV: {second}")))
        }
        other => other,
    }
}
