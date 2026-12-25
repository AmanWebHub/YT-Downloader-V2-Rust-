//! Chooses between yt-dlp and the built-in engines for extension-supplied media URLs.
//!
//! Policy (V2.3.0 Phase 1):
//! - Page URLs, YouTube, playlists and every other non-media request: unchanged, yt-dlp only.
//! - Extension media URL → inspect the real content with one bounded range request:
//!   * a direct media file → built-in HTTP engine (parallel ranges, resume, size validation);
//!   * an HLS/DASH manifest → yt-dlp first (unchanged); if it fails, the built-in stream engine
//!     is tried and the user is told so;
//!   * anything else (web page, unknown) → yt-dlp as before, with the reason shown.
//! - `YTDOWNLOADER_ENGINE=ytdlp` switches the built-in engines off (kill switch for testing).

use super::http::{self, format_bytes, FileProgress, NetOptions, Probe};
use super::manifest::StreamError;
use super::sniff::{classify, MediaKind};
use super::stream_engine::{self, StreamJob};
use super::tools::{bundled_bin_dir, bundled_tool, new_command};
use super::{DownloadFormat, Message, Request};
use std::path::{Path, PathBuf};
use std::process::Stdio;

const SNIFF_BYTES: usize = 64 * 1024;

pub enum Inspection {
    Direct {
        probe: Probe,
        kind: MediaKind,
    },
    Manifest {
        kind: MediaKind,
    },
    /// Hand over to yt-dlp unchanged. `note` is shown to the user when present.
    Defer {
        note: Option<String>,
    },
}

pub fn native_engines_enabled() -> bool {
    !std::env::var("YTDOWNLOADER_ENGINE").is_ok_and(|value| value.eq_ignore_ascii_case("ytdlp"))
}

pub fn net_options(request: &Request) -> NetOptions {
    NetOptions::new(
        request.referer.clone(),
        request.origin.clone(),
        request.user_agent.clone(),
        request.connections,
    )
}

/// One bounded request that identifies what the URL really is.
pub fn inspect(request: &Request, opts: &NetOptions) -> Inspection {
    let agent = http::agent();
    match http::probe(&agent, &request.url, opts, SNIFF_BYTES) {
        Ok(probe) => {
            let kind = classify(&probe.first_bytes, probe.content_type.as_deref());
            match kind {
                kind if kind.is_direct_media() => Inspection::Direct { probe, kind },
                kind if kind.is_manifest() => Inspection::Manifest { kind },
                MediaKind::Html => Inspection::Defer {
                    note: Some(
                        "The link returned a web page, not a media file. Trying yt-dlp…".to_owned(),
                    ),
                },
                _ => Inspection::Defer { note: None },
            }
        }
        // Never fatal here: yt-dlp may still manage (for example through browser cookies).
        Err(error) => Inspection::Defer {
            note: Some(format!(
                "Could not inspect the link ({error}) Trying yt-dlp…"
            )),
        },
    }
}

fn fnv1a(text: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// A resumable workspace: the same URL maps to the same folder, so an interrupted download can
/// continue after a restart. It lives inside `.temp`, never in the final folder.
pub fn resume_workspace(output_folder: &str, key: &str) -> PathBuf {
    Path::new(output_folder)
        .join(".temp")
        .join(format!("resume-{:016x}", fnv1a(key)))
}

/// Keeps two downloads of the same URL from using one workspace at the same time.
pub struct WorkspaceLock(PathBuf);

impl WorkspaceLock {
    pub fn acquire(workspace: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(workspace)
            .map_err(|error| format!("Could not create the temporary folder: {error}"))?;
        let path = workspace.join(".lock");
        for _ in 0..2 {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(_) => return Ok(Self(path)),
                Err(_) => {
                    // A lock untouched for ten minutes belongs to a crashed run.
                    let stale = std::fs::metadata(&path)
                        .and_then(|meta| meta.modified())
                        .ok()
                        .and_then(|time| time.elapsed().ok())
                        .is_some_and(|age| age.as_secs() > 600);
                    if stale {
                        let _ = std::fs::remove_file(&path);
                    } else {
                        return Err(
                            "This link is already being downloaded by another YTDownloader task."
                                .to_owned(),
                        );
                    }
                }
            }
        }
        Err("This link is already being downloaded by another YTDownloader task.".to_owned())
    }
}

impl Drop for WorkspaceLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn ok_message(output_folder: &str) -> Message {
    Message::Done {
        ok: true,
        text: "Download finished successfully.".to_owned(),
        output_folder: Some(output_folder.to_owned()),
    }
}

fn error_message(text: String) -> Message {
    Message::Done {
        ok: false,
        text,
        output_folder: None,
    }
}

/// Downloads a direct media file with the built-in HTTP engine.
pub fn run_direct(
    request: &Request,
    opts: &NetOptions,
    probe: &Probe,
    kind: MediaKind,
    stem: &str,
    report: &dyn Fn(Message),
) -> Message {
    let workspace = resume_workspace(&request.output_folder, &request.url);
    let _lock = match WorkspaceLock::acquire(&workspace) {
        Ok(lock) => lock,
        Err(text) => return error_message(text),
    };
    let audio_only = request.format == DownloadFormat::Audio;
    let folder = Path::new(&request.output_folder);
    let extension = kind.extension();
    let dest = if audio_only {
        workspace.join(format!("source.{extension}"))
    } else {
        folder.join(format!("{stem}.{extension}"))
    };
    let _ = std::fs::create_dir_all(folder);
    report(Message::Progress {
        text: format!(
            "{} detected{} — using the built-in downloader…",
            kind.label(),
            probe
                .total
                .map_or(String::new(), |total| format!(" ({})", format_bytes(total)))
        ),
        fraction: Some(0.0),
    });
    let agent = http::agent();
    let connections = opts.connections;
    let progress = |p: FileProgress| {
        let text = match p.total {
            Some(total) => format!(
                "{} of {} · {}/s · up to {connections} connections",
                format_bytes(p.done),
                format_bytes(total),
                format_bytes(p.bytes_per_second as u64)
            ),
            None => format!(
                "{} · {}/s",
                format_bytes(p.done),
                format_bytes(p.bytes_per_second as u64)
            ),
        };
        report(Message::Progress {
            text,
            fraction: p
                .total
                .map(|total| (p.done as f32 / total.max(1) as f32).min(1.0)),
        });
    };
    match http::download_file(
        &agent,
        &request.url,
        opts,
        &workspace,
        &dest,
        probe,
        &progress,
    ) {
        Ok(_) => {}
        Err(error) => {
            return error_message(format!(
                "{error} | Partial data was kept in {} so the download can resume.",
                workspace.display()
            ))
        }
    }
    if audio_only {
        report(Message::Progress {
            text: "Converting to MP3…".to_owned(),
            fraction: None,
        });
        if let Err(error) = convert_to_mp3(&dest, folder, stem) {
            return error_message(format!(
                "{error} | The downloaded file was kept in {}.",
                workspace.display()
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&workspace);
    ok_message(&request.output_folder)
}

fn convert_to_mp3(source: &Path, folder: &Path, stem: &str) -> Result<(), StreamError> {
    let bin_dir = bundled_bin_dir().ok_or_else(|| {
        StreamError::MissingTool(
            "Could not find the bin folder that contains ffmpeg.exe.".to_owned(),
        )
    })?;
    let ffmpeg = bundled_tool(&bin_dir, "ffmpeg").ok_or_else(|| {
        StreamError::MissingTool(format!("ffmpeg.exe was not found in {}", bin_dir.display()))
    })?;
    let temp = source.with_file_name("audio-output.mp3");
    let output = new_command(ffmpeg)
        .args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
        .arg(source)
        .args(["-vn", "-c:a", "libmp3lame", "-q:a", "2"])
        .arg(&temp)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| StreamError::MissingTool(format!("Could not start FFmpeg: {error}")))?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        return Err(StreamError::Ffmpeg(
            tail[tail.len().saturating_sub(2)..].join(" | "),
        ));
    }
    let final_path = folder.join(format!("{stem}.mp3"));
    if std::fs::rename(&temp, &final_path).is_err() {
        std::fs::copy(&temp, &final_path)?;
        let _ = std::fs::remove_file(&temp);
    }
    Ok(())
}

/// Built-in HLS/DASH engine. Returns a finished `Message`.
pub fn run_manifest(
    request: &Request,
    opts: &NetOptions,
    kind: MediaKind,
    stem: &str,
    report: &dyn Fn(Message),
) -> Result<Message, StreamError> {
    let workspace = resume_workspace(&request.output_folder, &request.url);
    let _lock = WorkspaceLock::acquire(&workspace).map_err(StreamError::Io)?;
    let folder = PathBuf::from(&request.output_folder);
    let job = StreamJob {
        url: &request.url,
        kind,
        format: request.format,
        quality: request.quality,
        opts,
        workspace: &workspace,
        output_folder: &folder,
        stem,
    };
    stream_engine::run(&job, report)?;
    let _ = std::fs::remove_dir_all(&workspace);
    Ok(ok_message(&request.output_folder))
}

/// Short reason from a failed yt-dlp run, used when the built-in engine also fails.
pub fn short_reason(text: &str) -> String {
    let line = text
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    let line: String = line.chars().take(160).collect();
    line
}

/// yt-dlp reporting DRM: never try another engine.
pub fn mentions_drm(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("drm")
}
