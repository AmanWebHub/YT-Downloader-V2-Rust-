use std::io::Read;
use std::process::Stdio;
use std::thread;
use std::time::Duration;
use std::time::Instant;
use super::options::CookieBrowser;
use super::tools::bundled_bin_dir;
use super::tools::bundled_tool;
use super::tools::add_bin_to_path;
use super::tools::new_command;
use super::Request;

/// Asks yt-dlp for the video's title without downloading anything, using the same Referer, Origin
/// and cookie settings as the real download. Returns None when it cannot find a title in time.
/// (The result may still be a generic name such as "master"; the caller decides what to use.)
pub(super) fn probe_title(request: &Request) -> Option<String> {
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
pub(super) fn probe_is_playlist(request: &Request) -> Option<bool> {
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
pub(super) fn run_probe(request: &Request, extra_args: &[&str]) -> Option<String> {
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
    if let Some(user_agent) = request.user_agent.as_deref().filter(|value| !value.is_empty()) {
        command.args(["--user-agent", user_agent]);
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

pub(super) const TITLE_PROBE_TIMEOUT: Duration = Duration::from_secs(30);
