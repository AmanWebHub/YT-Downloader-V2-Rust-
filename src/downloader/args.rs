use std::path::Path;
use super::options::DownloadFormat;
use super::options::CookieBrowser;
use super::urls::is_hls_manifest_url;
use super::Request;

/// Arguments with yt-dlp's default `%(title)s` naming (used by tests and by every download that
/// does not get a custom output name).
#[cfg(test)]
pub(super) fn build_args(request: &Request, temp_dir: &Path) -> Vec<String> {
    build_args_named(request, temp_dir, None)
}

/// `output_name` is a ready-to-use file name stem (already sanitized and made unique). When it is
/// `None`, yt-dlp names the file from the video title as before.
pub(super) fn build_args_named(request: &Request, temp_dir: &Path, output_name: Option<&str>) -> Vec<String> {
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
    if request.media_url
        && (request.media_kind.as_deref() == Some("hls") || is_hls_manifest_url(&request.url))
    {
        args.extend(["--downloader".to_owned(), "ffmpeg".to_owned()]);
        args.push("--hls-use-mpegts".to_owned());
    }
    if let Some(referer) = request.referer.as_deref().filter(|value| !value.is_empty()) {
        args.extend(["--referer".to_owned(), referer.to_owned()]);
    }
    if let Some(origin) = request.origin.as_deref().filter(|value| !value.is_empty()) {
        args.extend(["--add-headers".to_owned(), format!("Origin: {origin}")]);
    }
    if let Some(user_agent) = request.user_agent.as_deref().filter(|value| !value.is_empty()) {
        args.extend(["--user-agent".to_owned(), user_agent.to_owned()]);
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
pub(super) fn clean_title_args(playlist: bool) -> Vec<String> {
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
