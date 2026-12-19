//! Everything that talks to yt-dlp: building arguments, finding the tools in `bin`,
//! running the process on a background thread and reporting progress back to the UI.

use eframe::egui;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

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
        let args = build_args(&request, &temp_dir);
        let report = |message: Message| {
            let _ = sender.send(message);
            ctx.request_repaint(); // wake the UI so it picks the message up
        };
        let outcome = run(&args, &report);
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

fn build_args(request: &Request, temp_dir: &Path) -> Vec<String> {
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
                // Do not force MP4 for HLS sources. Some sites (including AniSrc)
                // expose MPEG-TS; yt-dlp/FFmpeg should preserve the source container.
                // --hls-use-mpegts also keeps HLS output in a transport-stream container.
                args.push("--hls-use-mpegts".to_owned());
                // yt-dlp defaults to one HLS/DASH fragment at a time. Four concurrent
                // fragment requests improve throughput without being overly aggressive
                // toward smaller CDN servers. This is limited to extension-supplied
                // external media URLs; normal YouTube selection/behavior is unchanged.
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
    } else {
        "%(title)s.%(ext)s".to_owned()
    };
    args.extend(["-o".to_owned(), output_template]);
    // Final files go to the selected folder; all intermediate files go to this
    // download's isolated .temp child directory. yt-dlp moves completed files home.
    args.extend(["--paths".to_owned(), format!("home:{output_root}")]);
    args.extend(["--paths".to_owned(), format!("temp:{}", temp_dir.display())]);
    if request.playlist {
        // Keep filenames safe on Windows and consistently identify playlist items.
        args.push("--windows-filenames".to_owned());
    }
    args
}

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
        assert!(args.windows(2).any(|pair| {
            pair[0] == "--concurrent-fragments" && pair[1] == "4"
        }));
        assert!(!args.iter().any(|arg| arg == "--merge-output-format"));
        assert!(args.iter().any(|arg| arg == "%(title)s.%(ext)s"));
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
