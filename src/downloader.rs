//! Everything that talks to yt-dlp: building arguments, finding the tools in `bin`,
//! running the process on a background thread and reporting progress back to the UI.

use crate::filename;
use eframe::egui;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DownloadFormat {
    Video,
    Audio,
}

impl DownloadFormat {
    /// The name used by the browser extension.
    pub fn key(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "video" => Some(Self::Video),
            "audio" => Some(Self::Audio),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Audio => "Audio · MP3",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Best,
    Up1080,
    Up720,
}

impl Quality {
    pub const ALL: [Quality; 3] = [Quality::Best, Quality::Up1080, Quality::Up720];

    /// The name used by the browser extension.
    pub fn key(self) -> &'static str {
        match self {
            Self::Best => "best",
            Self::Up1080 => "1080",
            Self::Up720 => "720",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "best" => Some(Self::Best),
            "1080" => Some(Self::Up1080),
            "720" => Some(Self::Up720),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Best => "Best available",
            Self::Up1080 => "Up to 1080p",
            Self::Up720 => "Up to 720p",
        }
    }

    fn selector(self) -> &'static str {
        match self {
            Self::Best => "bv*[ext=mp4]+ba[ext=m4a]/b[ext=mp4][acodec!=none]",
            Self::Up1080 => {
                "bv*[ext=mp4][height<=1080]+ba[ext=m4a]/b[ext=mp4][height<=1080][acodec!=none]"
            }
            Self::Up720 => {
                "bv*[ext=mp4][height<=720]+ba[ext=m4a]/b[ext=mp4][height<=720][acodec!=none]"
            }
        }
    }

    /// External media URLs can expose MPEG-TS/HLS formats rather than MP4/M4A.
    /// Keep the user's resolution ceiling while allowing yt-dlp to choose the
    /// actual container and codecs advertised by the manifest.
    fn external_media_selector(self) -> &'static str {
        match self {
            Self::Best => "bv*+ba/b",
            Self::Up1080 => "bv*[height<=1080]+ba/b[height<=1080]",
            Self::Up720 => "bv*[height<=720]+ba/b[height<=720]",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CookieBrowser {
    Off,
    Firefox,
    Chrome,
    Edge,
    Brave,
    File,
}

impl CookieBrowser {
    pub const ALL: [CookieBrowser; 6] = [
        CookieBrowser::Off,
        CookieBrowser::Firefox,
        CookieBrowser::Chrome,
        CookieBrowser::Edge,
        CookieBrowser::Brave,
        CookieBrowser::File,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "None",
            Self::Firefox => "Firefox",
            Self::Chrome => "Chrome",
            Self::Edge => "Edge",
            Self::Brave => "Brave",
            Self::File => "Cookies file",
        }
    }

    /// The name yt-dlp expects after `--cookies-from-browser`.
    fn arg(self) -> Option<&'static str> {
        match self {
            Self::Off | Self::File => None,
            Self::Firefox => Some("firefox"),
            Self::Chrome => Some("chrome"),
            Self::Edge => Some("edge"),
            Self::Brave => Some("brave"),
        }
    }
}

pub struct Request {
    pub url: String,
    pub playlist: bool,
    pub format: DownloadFormat,
    pub quality: Quality,
    pub cookies: CookieBrowser,
    pub cookies_file: String,
    pub output_folder: String,
    pub referer: Option<String>,
    pub origin: Option<String>,
    /// True when the browser extension supplied a direct media/manifest URL.
    /// Such URLs may provide MPEG-TS or another non-MP4 format.
    pub media_url: bool,
    /// Page/video title supplied by the extension (og:title, page title or player title).
    /// Only used to name downloads of external media URLs, never YouTube downloads.
    pub title: Option<String>,
}

pub enum Message {
    Progress { text: String, fraction: Option<f32> },
    Done {
        ok: bool,
        text: String,
        output_folder: Option<String>,
    },
}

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
fn should_retry_hls_with_ffmpeg(message: &Message) -> bool {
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
fn should_retry_hls_natively(message: &Message) -> bool {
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
fn native_hls_args(args: &[String]) -> Vec<String> {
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

/// Arguments with yt-dlp's default `%(title)s` naming (used by tests and by every download that
/// does not get a custom output name).
#[cfg(test)]
fn build_args(request: &Request, temp_dir: &Path) -> Vec<String> {
    build_args_named(request, temp_dir, None)
}

/// `output_name` is a ready-to-use file name stem (already sanitized and made unique). When it is
/// `None`, yt-dlp names the file from the video title as before.
fn build_args_named(request: &Request, temp_dir: &Path, output_name: Option<&str>) -> Vec<String> {
    let mut args = vec![request.url.clone()];
    // Be explicit: yt-dlp otherwise infers playlist behavior from the URL. This keeps
    // single-video downloads stable and makes the user's playlist choice deterministic.
    args.push(if request.playlist {
        "--yes-playlist".to_owned()
    } else {
        "--no-playlist".to_owned()
    });
    match request.format {
        DownloadFormat::Video => {
            let selector = if request.media_url {
                request.quality.external_media_selector()
            } else {
                request.quality.selector()
            };
            args.extend(["-f".to_owned(), selector.to_owned()]);
            if request.media_url {
                // yt-dlp's native HLS downloader cannot handle some live/rolling manifests.
                // The HLS-specific FFmpeg downloader is selected below only when the URL is
                // actually an HLS manifest; ordinary direct MP4/MKV links stay on normal flow.
                // Four concurrent fragments improve throughput for native HLS/DASH downloads.
                args.extend(["--concurrent-fragments".to_owned(), "4".to_owned()]);
            } else {
                args.extend(["--merge-output-format".to_owned(), "mp4".to_owned()]);
            }
        }
        DownloadFormat::Audio => {
            args.extend(
                ["-x", "--audio-format", "mp3", "--no-keep-video"].map(String::from),
            );
        }
    }
    // Apply the exact yt-dlp workaround recommended for live/rolling HLS manifests. It must
    // also cover MP3 extraction: audio downloads use the same HLS source before FFmpeg converts it.
    if request.media_url && is_hls_manifest_url(&request.url) {
        args.extend(["--downloader".to_owned(), "ffmpeg".to_owned()]);
        args.push("--hls-use-mpegts".to_owned());
    }
    if let Some(referer) = request.referer.as_deref().filter(|value| !value.is_empty()) {
        args.extend(["--referer".to_owned(), referer.to_owned()]);
    }
    if let Some(origin) = request.origin.as_deref().filter(|value| !value.is_empty()) {
        args.extend(["--add-headers".to_owned(), format!("Origin: {origin}")]);
    }
    if request.cookies == CookieBrowser::File {
        let path = request.cookies_file.trim().trim_matches('"');
        if !path.is_empty() {
            args.extend(["--cookies".to_owned(), path.to_owned()]);
        }
    } else if let Some(browser) = request.cookies.arg() {
        args.extend(["--cookies-from-browser".to_owned(), browser.to_owned()]);
    }
    let output_root = request
        .output_folder
        .trim_end_matches(['\\', '/']);
    // Keep the output template relative. yt-dlp ignores --paths when -o is an
    // absolute path, so home: and temp: must be configured explicitly below.
    let output_template = if request.playlist {
        "%(playlist_title)s/%(playlist_index)03d - %(title)s.%(ext)s".to_owned()
    } else if let Some(name) = output_name {
        // `%` starts an output-template field in yt-dlp, so a literal one must be doubled.
        format!("{}.%(ext)s", name.replace('%', "%%"))
    } else {
        "%(title)s.%(ext)s".to_owned()
    };
    args.extend(["-o".to_owned(), output_template]);
    // Titles often contain characters Windows does not allow in file names (: / \ | ? * < > ").
    // Left alone, yt-dlp swaps them for odd full-width look-alikes (`：`, `？`, `＜`, `⧸`). Replace
    // them with plain readable text first, so "Fate/Zero: Ep 1?" becomes "Fate-Zero - Ep 1".
    args.extend(clean_title_args(request.playlist));
    // Final files go to the selected folder; all intermediate files go to this
    // download's isolated .temp child directory. yt-dlp moves completed files home.
    args.extend(["--paths".to_owned(), format!("home:{output_root}")]);
    args.extend(["--paths".to_owned(), format!("temp:{}", temp_dir.display())]);
    // Safety net for anything the replacements above did not cover (reserved names, etc.).
    args.push("--windows-filenames".to_owned());
    args
}

/// `--replace-in-metadata` rules applied (in order) to the title and playlist title before they are
/// used in a file or folder name. Commas, apostrophes, parentheses, `&` and non-Latin letters are
/// valid on Windows and are left untouched.
fn clean_title_args(playlist: bool) -> Vec<String> {
    // yt-dlp takes a comma-separated list of field names. Single downloads have no playlist title.
    let fields = if playlist { "title,playlist_title" } else { "title" };
    const RULES: [(&str, &str); 9] = [
        (r"\s*:\s*", " - "),     // "Re:Zero: Ep 1"  -> "Re - Zero - Ep 1"
        (r"[\\/|]", "-"),        // slash, backslash, pipe
        ("\"", "'"),             // double quote -> single quote
        (r"[<>?*]", ""),          // dropped
        (r"[\x00-\x1f]", " "),   // control characters
        (r"\s{2,}", " "),        // tidy repeated spaces
        (r"^[\s.]+", ""),        // no leading dots/spaces
        (r"[\s.]+$", ""),        // Windows drops trailing dots/spaces
        (r"\s+-$", ""),          // a title that ended with ":" would end with " -"
    ];
    let mut args = Vec::with_capacity(RULES.len() * 4);
    for (pattern, replacement) in RULES {
        args.extend([
            "--replace-in-metadata".to_owned(),
            fields.to_owned(),
            pattern.to_owned(),
            replacement.to_owned(),
        ]);
    }
    args
}

/// Recognizes ordinary `.m3u8` URLs and proxy routes such as `/proxy/m3u8?token=…`.
/// Query strings are ignored so a token or filename cannot accidentally trigger HLS mode.
fn is_hls_manifest_url(url: &str) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    path.ends_with(".m3u8") || path.split('/').any(|segment| segment == "m3u8")
}

fn looks_like_youtube(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("youtube.com/") || lower.contains("youtu.be/")
}

/// True for a YouTube link that points at exactly one video and carries no playlist id
/// (`watch?v=ID`, `youtu.be/ID`, `/shorts/ID`, `/live/ID`, `/embed/ID`). Such a link can never be
/// a playlist download, whatever the "download playlists" setting says. A link that also has a
/// `list=` parameter is not single: the person chose between video and playlist elsewhere.
pub fn is_single_youtube_video_url(url: &str) -> bool {
    if !looks_like_youtube(url) {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    let has_video_path = ["youtu.be/", "/shorts/", "/live/", "/embed/", "/v/"]
        .iter()
        .any(|marker| lower.contains(marker));
    let query = url.split_once('?').map_or("", |(_, query)| query.split('#').next().unwrap_or(query));
    let (mut has_list, mut has_video) = (false, has_video_path);
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key.to_ascii_lowercase().as_str() {
            "list" if !value.is_empty() => has_list = true,
            "v" if !value.is_empty() => has_video = true,
            _ => {}
        }
    }
    has_video && !has_list
}

/// Asks yt-dlp for the video's title without downloading anything, using the same Referer, Origin
/// and cookie settings as the real download. Returns None when it cannot find a title in time.
/// (The result may still be a generic name such as "master"; the caller decides what to use.)
fn probe_title(request: &Request) -> Option<String> {
    let output = run_probe(request, &["--no-playlist", "--print", "%(title)s"])?;
    output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

/// Tells whether a non-YouTube link really is a playlist, so that a single video is never put in
/// a playlist folder. yt-dlp is asked for the playlist title (or id) of the first entry only:
/// - `Some(true)`  : the link is a playlist (a title or id was printed)
/// - `Some(false)` : the link is a single video (nothing printed)
/// - `None`        : yt-dlp could not tell (error or timeout); the caller keeps the user's setting
fn probe_is_playlist(request: &Request) -> Option<bool> {
    let output = run_probe(
        request,
        &[
            "--yes-playlist",
            "--flat-playlist",
            "--playlist-items",
            "1",
            "--print",
            "%(playlist_title,playlist_id|)s",
        ],
    )?;
    Some(
        output
            .lines()
            .map(str::trim)
            .any(|line| !line.is_empty() && !line.eq_ignore_ascii_case("NA")),
    )
}

/// Runs a short, download-free yt-dlp query with the request's Referer/Origin/cookie settings and
/// returns its stdout. None when yt-dlp is missing, fails or exceeds `TITLE_PROBE_TIMEOUT`.
fn run_probe(request: &Request, extra_args: &[&str]) -> Option<String> {
    let bin_dir = bundled_bin_dir()?;
    let yt_dlp = bundled_tool(&bin_dir, "yt-dlp")?;
    let mut command = new_command(yt_dlp);
    add_bin_to_path(&mut command, &bin_dir);
    command
        .arg(&request.url)
        .args(["--skip-download", "--no-warnings", "--no-progress", "--encoding", "utf-8"])
        .args(extra_args);
    if let Some(referer) = request.referer.as_deref().filter(|value| !value.is_empty()) {
        command.args(["--referer", referer]);
    }
    if let Some(origin) = request.origin.as_deref().filter(|value| !value.is_empty()) {
        command.args(["--add-headers", &format!("Origin: {origin}")]);
    }
    if request.cookies == CookieBrowser::File {
        let path = request.cookies_file.trim().trim_matches('"');
        if !path.is_empty() {
            command.args(["--cookies", path]);
        }
    } else if let Some(browser) = request.cookies.arg() {
        command.args(["--cookies-from-browser", browser]);
    }
    command
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });

    // A slow or blocked probe must never hold up the real download for long.
    let deadline = Instant::now() + TITLE_PROBE_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                break;
            }
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    reader.join().ok()
}

const TITLE_PROBE_TIMEOUT: Duration = Duration::from_secs(30);

static TEMP_RUN_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Creates a private per-download workspace under `<output>/.temp/`.
/// A unique child folder prevents concurrent downloads from sharing partial files.
fn create_download_temp_dir(output_folder: &str) -> std::io::Result<PathBuf> {
    let root = PathBuf::from(output_folder).join(".temp");
    std::fs::create_dir_all(&root)?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let counter = TEMP_RUN_COUNTER.fetch_add(1, Ordering::Relaxed);
    let run_dir = root.join(format!("{}-{timestamp:x}-{counter:x}", std::process::id()));
    std::fs::create_dir(&run_dir)?;
    Ok(run_dir)
}

/// Remove this run's directory only when it is empty, then remove an empty `.temp` parent.
fn cleanup_if_empty(run_dir: &Path) -> bool {
    let is_empty = std::fs::read_dir(run_dir)
        .map(|mut entries| entries.next().is_none())
        .unwrap_or(false);
    if !is_empty || std::fs::remove_dir(run_dir).is_err() {
        return false;
    }
    remove_empty_temp_parent(run_dir);
    true
}

/// Remove the shared `.temp` parent only when no other download is using it.
fn remove_empty_temp_parent(run_dir: &Path) {
    if let Some(parent) = run_dir.parent() {
        let is_empty = std::fs::read_dir(parent)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        if is_empty {
            let _ = std::fs::remove_dir(parent);
        }
    }
}

fn fail(text: impl Into<String>) -> Message {
    Message::Done {
        ok: false,
        text: text.into(),
        output_folder: None,
    }
}

fn run(args: &[String], report: &dyn Fn(Message)) -> Message {
    let Some(bin_dir) = bundled_bin_dir() else {
        return fail("Could not find the bin folder. Put a 'bin' folder next to YTDownloader.exe (or in the project folder when using cargo run) with yt-dlp.exe, ffmpeg.exe and deno.exe in it.");
    };
    let Some(yt_dlp) = bundled_tool(&bin_dir, "yt-dlp") else {
        return fail(format!("yt-dlp.exe was not found in {}", bin_dir.display()));
    };
    if bundled_tool(&bin_dir, "ffmpeg").is_none() {
        return fail(format!("ffmpeg.exe was not found in {}", bin_dir.display()));
    }
    let deno = bundled_tool(&bin_dir, "deno");
    let is_youtube = args
        .first()
        .is_some_and(|url| url.contains("youtube.com") || url.contains("youtu.be"));
    if is_youtube && deno.is_none() {
        return fail(format!("deno.exe was not found in {}", bin_dir.display()));
    }

    let mut command = new_command(yt_dlp);
    add_bin_to_path(&mut command, &bin_dir);
    command
        .args(args)
        .arg("--newline")
        .arg("--ffmpeg-location")
        .arg(&bin_dir);
    if let Some(deno) = deno {
        command
            .arg("--js-runtimes")
            .arg(format!("deno:{}", deno.display()));
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    report(Message::Progress {
        text: "Starting yt-dlp…".to_owned(),
        fraction: None,
    });
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return fail(format!("Could not start yt-dlp: {error}")),
    };

    // Read stderr on its own thread so the pipe never fills up and blocks yt-dlp.
    let stderr_handle = child.stderr.take().map(|mut stderr| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stderr.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        })
    });

    const SHOWN_PREFIXES: [&str; 5] = [
        "[download]",
        "[Merger]",
        "[ExtractAudio]",
        "[youtube]",
        "[info]",
    ];
    let mut last_output = String::new();
    let mut playlist_item: Option<(usize, usize)> = None;
    if let Some(stdout) = child.stdout.take() {
        for raw in BufReader::new(stdout).split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&raw)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if line.is_empty() {
                continue;
            }
            if let Some((current, total)) = parse_playlist_item(&line) {
                playlist_item = Some((current, total));
                let fraction = Some((current.saturating_sub(1) as f32 / total as f32).clamp(0.0, 1.0));
                report(Message::Progress {
                    text: format!("Playlist item {current} of {total}"),
                    fraction,
                });
            }
            let item_fraction = parse_fraction(&line);
            let fraction = match (item_fraction, playlist_item) {
                (Some(current_fraction), Some((current, total))) => Some(
                    (((current.saturating_sub(1) as f32) + current_fraction) / total as f32)
                        .clamp(0.0, 1.0),
                ),
                (fraction, _) => fraction,
            };
            let relevant = fraction.is_some()
                || SHOWN_PREFIXES.iter().any(|prefix| line.starts_with(prefix));
            if relevant {
                let text: String = line
                    .strip_prefix("[download] ")
                    .unwrap_or(&line)
                    .chars()
                    .take(120)
                    .collect();
                report(Message::Progress { text, fraction });
            }
            last_output = line;
        }
    }

    let status = match child.wait() {
        Ok(status) => status,
        Err(error) => return fail(format!("yt-dlp stopped unexpectedly: {error}")),
    };
    let stderr_text = stderr_handle
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();

    if status.success() {
        Message::Done {
            ok: true,
            text: if args.iter().any(|arg| arg == "--yes-playlist") {
                "Playlist downloaded successfully.".to_owned()
            } else {
                "Download finished successfully.".to_owned()
            },
            output_folder: None,
        }
    } else {
        let detail = if stderr_text.trim().is_empty() {
            last_output
        } else {
            stderr_text
        };
        let uses_cookies = args
            .iter()
            .any(|arg| arg == "--cookies-from-browser" || arg == "--cookies");
        if detail.contains("not a bot") && !uses_cookies {
            return fail("YouTube wants proof you're not a bot. Under Cookies, pick a browser (Firefox works best) or a Cookies file, then try again.");
        }
        let mut message =
            format_process_error(&format!("yt-dlp stopped with {status}"), &detail);
        if uses_cookies && detail.to_lowercase().contains("cookie") {
            message.push_str(" | Close that browser completely and retry, or use Firefox.");
        }
        fail(message)
    }
}

/// Reads yt-dlp's "Downloading item X of Y" playlist progress marker.
fn parse_playlist_item(line: &str) -> Option<(usize, usize)> {
    let marker = "Downloading item ";
    let rest = line.split_once(marker)?.1;
    let (current, total) = rest.split_once(" of ")?;
    let current = current.trim().parse::<usize>().ok()?;
    let total = total
        .split_whitespace()
        .next()?
        .trim_matches(|ch: char| !ch.is_ascii_digit())
        .parse::<usize>()
        .ok()?;
    (current > 0 && total > 0 && current <= total).then_some((current, total))
}

/// Reads "[download]  42.0% of ..." and returns 0.42.
fn parse_fraction(line: &str) -> Option<f32> {
    let rest = line.strip_prefix("[download]")?.trim_start();
    let end = rest.find('%')?;
    let percent: f32 = rest[..end].trim().parse().ok()?;
    Some((percent / 100.0).clamp(0.0, 1.0))
}

fn format_process_error(prefix: &str, text: &str) -> String {
    let detail = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .rev()
        .take(3)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" | ");
    if detail.is_empty() {
        format!("{prefix}. Check the link, format, or required tools and try again.")
    } else {
        let detail = detail.chars().take(360).collect::<String>();
        format!("{prefix}: {detail}")
    }
}

/// `bin` next to the exe first, then `bin` in the working directory (handy for `cargo run`).
fn bundled_bin_dir() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let beside_exe = exe_dir.join("bin");
    if beside_exe.is_dir() {
        return Some(beside_exe);
    }
    let beside_working_dir = std::env::current_dir().ok()?.join("bin");
    beside_working_dir.is_dir().then_some(beside_working_dir)
}

fn bundled_tool(bin_dir: &Path, name: &str) -> Option<PathBuf> {
    let exe = bin_dir.join(format!("{name}.exe"));
    if exe.is_file() {
        return Some(exe);
    }
    let no_ext = bin_dir.join(name);
    no_ext.is_file().then_some(no_ext)
}

fn add_bin_to_path(command: &mut Command, bin_dir: &Path) {
    let old_path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![bin_dir.to_path_buf()];
    paths.extend(std::env::split_paths(&old_path));
    if let Ok(path) = std::env::join_paths(paths) {
        command.env("PATH", path);
    }
}

/// Like `Command::new`, but never flashes a console window on Windows.
fn new_command<S: AsRef<std::ffi::OsStr>>(program: S) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(playlist: bool, format: DownloadFormat) -> Request {
        Request {
            url: "https://www.youtube.com/watch?v=video123".to_owned(),
            playlist,
            format,
            quality: Quality::Best,
            cookies: CookieBrowser::Off,
            cookies_file: String::new(),
            output_folder: r"C:\Downloads\Video".to_owned(),
            referer: Some("https://anisrc.com/anilist/21/1180/sub?autoplay=1".to_owned()),
            origin: Some("https://anisrc.com".to_owned()),
            media_url: false,
            title: None,
        }
    }

    #[test]
    fn single_video_keeps_no_playlist_and_original_output_layout() {
        let args = build_args(
            &request(false, DownloadFormat::Video),
            Path::new(r"C:\Downloads\Video\.temp\test"),
        );
        assert!(args.iter().any(|arg| arg == "--no-playlist"));
        assert!(!args.iter().any(|arg| arg == "--yes-playlist"));
        assert!(args.iter().any(|arg| arg == "%(title)s.%(ext)s"));
        assert!(args.windows(2).any(|pair| {
            pair[0] == "--paths" && pair[1] == r"home:C:\Downloads\Video"
        }));
        assert!(args.windows(2).any(|pair| {
            pair[0] == "--paths" && pair[1] == r"temp:C:\Downloads\Video\.temp\test"
        }));
    }

    #[test]
    fn playlist_uses_explicit_mode_and_playlist_subfolder() {
        let args = build_args(
            &request(true, DownloadFormat::Video),
            Path::new(r"C:\Downloads\Video\.temp\test"),
        );
        assert!(args.iter().any(|arg| arg == "--yes-playlist"));
        assert!(!args.iter().any(|arg| arg == "--no-playlist"));
        assert!(args.iter().any(|arg| {
            arg == "%(playlist_title)s/%(playlist_index)03d - %(title)s.%(ext)s"
        }));
        assert!(args.iter().any(|arg| arg == "--windows-filenames"));
        assert!(args.windows(2).any(|pair| {
            pair[0] == "--paths" && pair[1] == r"home:C:\Downloads\Video"
        }));
        assert!(args.windows(2).any(|pair| {
            pair[0] == "--paths" && pair[1] == r"temp:C:\Downloads\Video\.temp\test"
        }));
    }

    #[test]
    fn retries_only_the_known_native_live_hls_failure_with_ffmpeg() {
        let hls_failure = Message::Done {
            ok: false,
            text: "yt-dlp stopped with exit code: 1: WARNING: Live HLS streams are not supported by the native downloader | ERROR: Did not get any data blocks".to_owned(),
            output_folder: None,
        };
        assert!(should_retry_hls_with_ffmpeg(&hls_failure));

        let unrelated_failure = Message::Done {
            ok: false,
            text: "ERROR: Unsupported URL".to_owned(),
            output_folder: None,
        };
        assert!(!should_retry_hls_with_ffmpeg(&unrelated_failure));

        let success = Message::Done {
            ok: true,
            text: "Download finished successfully.".to_owned(),
            output_folder: None,
        };
        assert!(!should_retry_hls_with_ffmpeg(&success));
    }

    #[test]
    fn ffmpeg_input_rejection_is_retried_with_the_native_downloader() {
        let failure = Message::Done {
            ok: false,
            text: "Error opening input files: Invalid data found when processing input | ERROR: ffmpeg exited with code 3199971767".to_owned(),
            output_folder: None,
        };
        assert!(should_retry_hls_natively(&failure));

        let args = ["url", "--downloader", "ffmpeg", "--hls-use-mpegts"].map(String::from);
        assert_eq!(
            native_hls_args(&args),
            ["url", "--hls-use-mpegts", "--downloader", "native"].map(String::from)
        );
    }

    #[test]
    fn external_media_uses_available_formats_and_preserves_hls_transport_stream() {
        let mut request = request(false, DownloadFormat::Video);
        request.url = "https://cdn.example.org/proxy/m3u8?d=redacted".to_owned();
        request.media_url = true;
        let args = build_args(
            &request,
            Path::new(r"C:\Downloads\Video\.temp\test"),
        );
        assert!(args
            .windows(2)
            .any(|pair| pair[0] == "-f" && pair[1] == "bv*+ba/b"));
        assert!(args.iter().any(|arg| arg == "--hls-use-mpegts"));
        assert!(args.windows(2).any(|pair| pair[0] == "--downloader" && pair[1] == "ffmpeg"));
        assert!(args.windows(2).any(|pair| {
            pair[0] == "--concurrent-fragments" && pair[1] == "4"
        }));
        assert!(!args.iter().any(|arg| arg == "--merge-output-format"));
        assert!(args.iter().any(|arg| arg == "%(title)s.%(ext)s"));
    }

    #[test]
    fn hls_manifest_detection_handles_extensionless_proxy_routes_and_ignores_query_text() {
        assert!(is_hls_manifest_url("https://cdn.example.org/hls/master.m3u8?token=abc"));
        assert!(is_hls_manifest_url("https://cdn.example.org/proxy/m3u8?d=opaque"));
        assert!(!is_hls_manifest_url("https://cdn.example.org/movie.mp4?next=master.m3u8"));
        assert!(!is_hls_manifest_url("https://cdn.example.org/movie.mp4"));
    }

    #[test]
    fn external_hls_audio_uses_ffmpeg_downloader_before_mp3_extraction() {
        let mut request = request(false, DownloadFormat::Audio);
        request.url = "https://cdn.example.org/proxy/m3u8?d=redacted".to_owned();
        request.media_url = true;
        let args = build_args(
            &request,
            Path::new(r"C:\Downloads\Music\.temp\test"),
        );
        assert!(args.iter().any(|arg| arg == "-x"));
        assert!(args.windows(2).any(|pair| pair[0] == "--downloader" && pair[1] == "ffmpeg"));
        assert!(args.iter().any(|arg| arg == "--hls-use-mpegts"));
    }

    #[test]
    fn direct_external_mp4_does_not_enable_hls_specific_downloader() {
        let mut request = request(false, DownloadFormat::Video);
        request.url = "https://cdn.example.org/movie.mp4?token=abc".to_owned();
        request.media_url = true;
        let args = build_args(
            &request,
            Path::new(r"C:\Downloads\Video\.temp\test"),
        );
        assert!(!args.iter().any(|arg| arg == "--downloader"));
        assert!(!args.iter().any(|arg| arg == "--hls-use-mpegts"));
    }

    #[test]
    fn external_media_never_keeps_playlist_mode() {
        let mut request = request(true, DownloadFormat::Video);
        request.media_url = true;
        request.url = "https://cdn.example.org/hls/master.m3u8".to_owned();
        // The worker normalizes this before argument construction; this test protects the
        // distinction at the argument-builder level once normalized.
        request.playlist = false;
        let args = build_args(&request, Path::new(r"C:\Downloads\Video\.temp\test"));
        assert!(args.iter().any(|arg| arg == "--no-playlist"));
        assert!(!args.iter().any(|arg| arg == "--yes-playlist"));
    }

    #[test]
    fn normal_video_keeps_existing_mp4_format_selection() {
        let args = build_args(
            &request(false, DownloadFormat::Video),
            Path::new(r"C:\Downloads\Video\.temp\test"),
        );
        assert!(args
            .windows(2)
            .any(|pair| pair[0] == "-f" && pair[1].contains("[ext=mp4]")));
        assert!(args
            .windows(2)
            .any(|pair| pair[0] == "--merge-output-format" && pair[1] == "mp4"));
        assert!(!args.iter().any(|arg| arg == "--hls-use-mpegts"));
        assert!(!args.iter().any(|arg| arg == "--concurrent-fragments"));
    }

    #[test]
    fn external_media_resolution_limits_are_preserved_without_container_filtering() {
        let mut request = request(false, DownloadFormat::Video);
        request.media_url = true;
        request.quality = Quality::Up720;
        let args = build_args(
            &request,
            Path::new(r"C:\Downloads\Video\.temp\test"),
        );
        assert!(args.windows(2).any(|pair| {
            pair[0] == "-f" && pair[1] == "bv*[height<=720]+ba/b[height<=720]"
        }));
    }

    #[test]
    fn audio_playlist_keeps_mp3_conversion_options() {
        let args = build_args(
            &request(true, DownloadFormat::Audio),
            Path::new(r"C:\Downloads\Video\.temp\test"),
        );
        for expected in ["-x", "--audio-format", "mp3", "--no-keep-video", "--yes-playlist"] {
            assert!(args.iter().any(|arg| arg == expected));
        }
    }

    #[test]
    fn forwards_referer_and_origin_headers_when_supplied() {
        let args = build_args(
            &request(false, DownloadFormat::Video),
            Path::new(r"C:\Downloads\Video\.temp\test"),
        );
        assert!(args.windows(2).any(|pair| {
            pair[0] == "--referer" && pair[1].starts_with("https://anisrc.com/")
        }));
        assert!(args.windows(2).any(|pair| {
            pair[0] == "--add-headers" && pair[1] == "Origin: https://anisrc.com"
        }));
    }

    #[test]
    fn temporary_workspace_is_created_under_dot_temp_with_unique_run_folder() {
        let base = std::env::temp_dir().join(format!("ytdl-temp-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let first = create_download_temp_dir(base.to_str().unwrap()).unwrap();
        let second = create_download_temp_dir(base.to_str().unwrap()).unwrap();
        assert_eq!(
            first.parent().unwrap().to_path_buf(),
            base.join(".temp")
        );
        assert_ne!(first, second);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn external_media_uses_chosen_file_name_and_escapes_percent() {
        let mut request = request(false, DownloadFormat::Video);
        request.url = "https://cdn.example.org/hls/master.m3u8".to_owned();
        request.media_url = true;
        let args = build_args_named(
            &request,
            Path::new(r"C:\Downloads\Video\.temp\test"),
            Some("100% Real Title (2)"),
        );
        assert!(args
            .windows(2)
            .any(|pair| pair[0] == "-o" && pair[1] == "100%% Real Title (2).%(ext)s"));
        // Everything else about external downloads is unchanged.
        assert!(args.iter().any(|arg| arg == "--hls-use-mpegts"));
        assert!(args.windows(2).any(|pair| pair[0] == "--downloader" && pair[1] == "ffmpeg"));
        assert!(args.windows(2).any(|pair| pair[0] == "--concurrent-fragments" && pair[1] == "4"));
        assert!(args.windows(2).any(|pair| pair[0] == "--paths" && pair[1] == r"home:C:\Downloads\Video"));
    }

    #[test]
    fn youtube_and_playlist_naming_ignores_any_output_name() {
        let youtube = build_args_named(
            &request(false, DownloadFormat::Video),
            Path::new(r"C:\Downloads\Video\.temp\test"),
            None,
        );
        assert!(youtube.windows(2).any(|pair| pair[0] == "-o" && pair[1] == "%(title)s.%(ext)s"));
        let playlist = build_args_named(
            &request(true, DownloadFormat::Video),
            Path::new(r"C:\Downloads\Video\.temp\test"),
            Some("ignored"),
        );
        assert!(playlist.iter().any(|arg| arg.starts_with("%(playlist_title)s/")));
        assert!(!playlist.iter().any(|arg| arg.contains("ignored")));
    }

    #[test]
    fn single_youtube_links_are_never_playlists() {
        for url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=30s",
            "https://youtu.be/dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ?t=5",
            "https://www.youtube.com/shorts/abc123",
            "https://www.youtube.com/live/abc123",
            "https://www.youtube.com/embed/abc123",
            "https://music.youtube.com/watch?v=abc123",
        ] {
            assert!(is_single_youtube_video_url(url), "{url}");
        }
    }

    #[test]
    fn playlists_and_other_links_are_not_treated_as_single_youtube_videos() {
        for url in [
            "https://www.youtube.com/playlist?list=PL123",
            "https://www.youtube.com/watch?v=abc123&list=PL123",
            "https://youtu.be/abc123?list=PL123",
            "https://www.youtube.com/@somechannel/videos",
            "https://www.youtube.com/watch?list=PL123",
            "https://vimeo.com/123",
            "https://cdn.example.org/master.m3u8",
        ] {
            assert!(!is_single_youtube_video_url(url), "{url}");
        }
    }

    #[test]
    fn playlist_template_is_only_used_for_playlist_requests_in_both_formats() {
        for format in [DownloadFormat::Video, DownloadFormat::Audio] {
            let single = build_args(&request(false, format), Path::new(r"C:\Downloads\.temp\t"));
            assert!(single.iter().any(|arg| arg == "--no-playlist"));
            assert!(single.windows(2).any(|pair| pair[0] == "-o" && pair[1] == "%(title)s.%(ext)s"));
            assert!(!single.iter().any(|arg| arg.contains("%(playlist_title)s")));
            assert!(single.iter().any(|arg| arg == "--windows-filenames"));
            assert!(single.iter().any(|arg| arg == "--replace-in-metadata"));
            let all = build_args(&request(true, format), Path::new(r"C:\Downloads\.temp\t"));
            assert!(all.iter().any(|arg| arg == "--yes-playlist"));
            assert!(all.iter().any(|arg| arg == "%(playlist_title)s/%(playlist_index)03d - %(title)s.%(ext)s"));
            assert!(all.iter().any(|arg| arg == "--windows-filenames"));
        }
    }

    #[test]
    fn title_cleaning_rules_are_sent_for_every_download_type() {
        for (playlist, format) in [
            (false, DownloadFormat::Video),
            (false, DownloadFormat::Audio),
            (true, DownloadFormat::Video),
            (true, DownloadFormat::Audio),
        ] {
            let args = build_args(&request(playlist, format), Path::new(r"C:\Downloads\.temp\t"));
            let rules = args.iter().filter(|arg| *arg == "--replace-in-metadata").count();
            assert_eq!(rules, 9, "playlist={playlist}");
            // Every rule targets the title and the playlist title, and runs before -o is used.
            let fields = if playlist { "title,playlist_title" } else { "title" };
            assert_eq!(args.iter().filter(|arg| *arg == fields).count(), 9);
            let first_rule = args.iter().position(|arg| arg == "--replace-in-metadata").unwrap();
            assert!(first_rule > 0);
        }
    }

    #[test]
    fn parses_playlist_item_progress() {
        assert_eq!(
            parse_playlist_item("[download] Downloading item 2 of 12"),
            Some((2, 12))
        );
        assert_eq!(
            parse_playlist_item("[download] Downloading item 0 of 12"),
            None
        );
    }
}
