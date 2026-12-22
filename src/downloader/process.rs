use std::io::BufRead;
use std::io::BufReader;
use std::io::Read;
use std::process::Stdio;
use std::thread;
use super::tools::bundled_bin_dir;
use super::tools::bundled_tool;
use super::tools::add_bin_to_path;
use super::tools::new_command;
use super::Message;

pub(super) fn run(args: &[String], report: &dyn Fn(Message)) -> Message {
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
pub(super) fn parse_playlist_item(line: &str) -> Option<(usize, usize)> {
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
pub(super) fn parse_fraction(line: &str) -> Option<f32> {
    let rest = line.strip_prefix("[download]")?.trim_start();
    let end = rest.find('%')?;
    let percent: f32 = rest[..end].trim().parse().ok()?;
    Some((percent / 100.0).clamp(0.0, 1.0))
}

pub(super) fn format_process_error(prefix: &str, text: &str) -> String {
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

pub(super) fn fail(text: impl Into<String>) -> Message {
    Message::Done {
        ok: false,
        text: text.into(),
        output_folder: None,
    }
}
