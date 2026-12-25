use std::path::Path;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;
use eframe::egui;
use crate::filename;
use super::args::build_args_named;
use super::urls::looks_like_youtube;
use super::probe::probe_title;
use super::probe::probe_is_playlist;
use super::temp::create_download_temp_dir;
use super::temp::cleanup_if_empty;
use super::temp::remove_empty_temp_parent;
use super::process::run;
use super::process::fail;
use super::route::{self, Inspection};
use super::Request;
use super::Message;
use super::sniff::MediaKind;
use super::http::NetOptions;

/// Starts the download on a background thread. Results arrive through `sender`.
pub fn spawn(request: Request, sender: Sender<Message>, ctx: egui::Context) {
    thread::spawn(move || {
        let mut request = request;
        let output_folder = request.output_folder.clone();
        let temp_dir = match create_download_temp_dir(&output_folder) {
            Ok(path) => path,
            Err(error) => {
                let message = fail(format!(
                    "Could not create the temporary download folder: {error}"
                ));
                let _ = sender.send(message);
                ctx.request_repaint();
                return;
            }
        };
        let report = |message: Message| {
            let _ = sender.send(message);
            ctx.request_repaint(); // wake the UI so it picks the message up
        };
        // A discovered media URL is one stream, not a yt-dlp playlist page. Never probe an HLS
        // manifest for playlist metadata or let the user's playlist preference create an `NA`
        // folder / suppress the custom page-title filename.
        if request.media_url {
            request.playlist = false;
        } else if request.playlist && !looks_like_youtube(&request.url) {
            // YouTube links are decided from the URL itself in the app; for other supported page
            // URLs ask yt-dlp. If it cannot tell, keep the user's setting exactly as before.
            report(Message::Progress {
                text: "Checking whether the link is a playlist…".to_owned(),
                fraction: None,
            });
            if probe_is_playlist(&request) == Some(false) {
                request.playlist = false;
            }
        }
        // External media URLs (HLS/DASH manifests and direct files on unlisted domains) usually have
        // generic names such as master.m3u8, so pick a meaningful file name for them. YouTube and the
        // other yt-dlp-supported sites, and playlists, keep yt-dlp's own `%(title)s` naming exactly
        // as before.
        // The reservation guard stays alive until this download ends, so two downloads with the
        // same title can never pick the same file name.
        let mut _name_reservation = None;
        let output_name = if (request.media_url || request.title.is_some())
            && !request.playlist
            && !crate::local_server::is_known_site_url(&request.url)
        {
            // The page's own title is the best name. Only when the browser sent nothing usable is
            // yt-dlp asked, because for a bare media URL it can only offer the URL's file name.
            let browser_title_usable = request.title.as_deref().is_some_and(filename::is_usable_title);
            let probed = if browser_title_usable {
                None
            } else {
                report(Message::Progress {
                    text: "Reading the video title…".to_owned(),
                    fraction: None,
                });
                probe_title(&request)
            };
            let unix_seconds = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let stem = filename::choose_output_stem(
                probed.as_deref(),
                request.title.as_deref(),
                &request.url,
                unix_seconds,
            );
            let (stem, reservation) =
                filename::reserve_unique_stem(Path::new(&output_folder), &stem);
            _name_reservation = Some(reservation);
            Some(stem)
        } else {
            None
        };
        // Extension media URLs are identified by their real content (one bounded range request),
        // not by their file extension. Direct media files use the built-in HTTP engine; manifests
        // stay with yt-dlp first and fall back to the built-in stream engine only if yt-dlp fails.
        let mut native_outcome: Option<Message> = None;
        let mut manifest_hint: Option<(MediaKind, NetOptions)> = None;
        if request.media_url && route::native_engines_enabled() {
            if let Some(stem) = output_name.as_deref() {
                report(Message::Progress {
                    text: "Inspecting the media link…".to_owned(),
                    fraction: None,
                });
                let opts = route::net_options(&request);
                match route::inspect(&request, &opts) {
                    Inspection::Direct { probe, kind } => {
                        native_outcome = Some(route::run_direct(&request, &opts, &probe, kind, stem, &report));
                    }
                    Inspection::Manifest { kind } => manifest_hint = Some((kind, opts)),
                    Inspection::Defer { note } => {
                        if let Some(text) = note {
                            report(Message::Progress { text, fraction: None });
                        }
                    }
                }
            }
        }
        let outcome = if let Some(done) = native_outcome {
            done
        } else {
        let args = build_args_named(&request, &temp_dir, output_name.as_deref());
        let first_outcome = run(&args, &report);
        // Some sites expose HLS through opaque URLs that do not contain `.m3u8` or `/m3u8`,
        // so URL-based detection cannot identify them in advance. If yt-dlp explicitly reports
        // that its native downloader rejected a live/rolling HLS stream, retry this external-media
        // request once with FFmpeg rather than failing immediately.
        let outcome = if request.media_url
            && should_retry_hls_with_ffmpeg(&first_outcome)
            && !args.windows(2).any(|pair| pair[0] == "--downloader" && pair[1] == "ffmpeg")
        {
            report(Message::Progress {
                text: "Retrying HLS stream with FFmpeg…".to_owned(),
                fraction: None,
            });
            let mut retry_args = args.clone();
            retry_args.extend([
                "--downloader".to_owned(),
                "ffmpeg".to_owned(),
                "--hls-use-mpegts".to_owned(),
            ]);
            run(&retry_args, &report)
        } else {
            first_outcome
        };
        // The reverse case: FFmpeg refuses some playlists, typically because the segments are
        // disguised with extensions such as .jpg or .html. yt-dlp's native downloader does not
        // check extensions, so give it one attempt.
        let outcome = if request.media_url && should_retry_hls_natively(&outcome) {
            report(Message::Progress {
                text: "FFmpeg could not read the stream. Retrying with yt-dlp's downloader…"
                    .to_owned(),
                fraction: None,
            });
            run(&native_hls_args(&args), &report)
        } else {
            outcome
        };
        // yt-dlp could not handle this manifest: try the built-in stream engine, and say so.
        // DRM-protected streams are never retried with another engine.
        match (outcome, manifest_hint) {
            (Message::Done { ok: false, text, .. }, Some((kind, opts))) if !route::mentions_drm(&text) => {
                report(Message::Progress {
                    text: "yt-dlp could not download this stream. Trying YTDownloader's built-in stream engine…"
                        .to_owned(),
                    fraction: None,
                });
                let stem = output_name.clone().unwrap_or_default();
                match route::run_manifest(&request, &opts, kind, &stem, &report) {
                    Ok(done) => done,
                    Err(error) => Message::Done {
                        ok: false,
                        text: format!("yt-dlp: {} | Built-in stream engine: {error}", route::short_reason(&text)),
                        output_folder: None,
                    },
                }
            }
            (other, _) => other,
        }
        };
        let outcome = match outcome {
            Message::Done { ok, text, .. } => {
                let temp_note = if ok {
                    // yt-dlp has finished and moved the final file(s) to the output folder.
                    // Only now is it safe to remove this run's isolated temporary workspace.
                    let _ = std::fs::remove_dir_all(&temp_dir);
                    remove_empty_temp_parent(&temp_dir);
                    None
                } else if cleanup_if_empty(&temp_dir) {
                    // Don't leave empty run folders behind after an early failure.
                    None
                } else {
                    // Preserve partial fragments after a failed download for diagnosis.
                    Some(format!("Temporary files were kept in {}", temp_dir.display()))
                };
                Message::Done {
                    ok,
                    text: temp_note.map_or(text.clone(), |note| format!("{text} | {note}")),
                    output_folder: ok.then_some(output_folder),
                }
            },
            progress => progress,
        };
        report(outcome);
    });
}

/// Whether yt-dlp failed specifically because its native HLS downloader could not handle a
/// live/rolling stream. This is intentionally narrow: unrelated failures are never retried.
pub(super) fn should_retry_hls_with_ffmpeg(message: &Message) -> bool {
    match message {
        Message::Done { ok: false, text, .. } => {
            let lower = text.to_ascii_lowercase();
            lower.contains("live hls streams are not supported by the native downloader")
                || lower.contains("did not get any data blocks")
        }
        _ => false,
    }
}

/// Whether FFmpeg, used as the downloader, rejected the input itself.
pub(super) fn should_retry_hls_natively(message: &Message) -> bool {
    match message {
        Message::Done { ok: false, text, .. } => {
            let lower = text.to_ascii_lowercase();
            lower.contains("ffmpeg exited with code")
                && lower.contains("invalid data found when processing input")
        }
        _ => false,
    }
}

/// The same arguments, but with yt-dlp's native HLS downloader instead of FFmpeg.
pub(super) fn native_hls_args(args: &[String]) -> Vec<String> {
    let mut retry = args.to_vec();
    while let Some(index) = retry
        .windows(2)
        .position(|pair| pair[0] == "--downloader" && pair[1] == "ffmpeg")
    {
        retry.drain(index..index + 2);
    }
    retry.extend(["--downloader".to_owned(), "native".to_owned()]);
    retry
}
