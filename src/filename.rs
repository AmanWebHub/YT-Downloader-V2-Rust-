//! Output-filename selection for downloads of external (non-YouTube) media URLs.
//!
//! Sites that serve video through HLS/DASH usually expose generic manifest names such as
//! `master.m3u8` or `index.m3u8`, and yt-dlp's generic extractor turns those into the title
//! "master" / "index". This module picks a better name and makes it safe for Windows.
//!
//! Priority (first usable one wins):
//! 1. the title supplied by the browser extension (og:title, page title, player title). The page
//!    knows the real video name; for a bare media URL yt-dlp only knows the URL's file name
//!    (`pieces.m3u8` -> "pieces", `m.m3u8` -> "m"), which is never better.
//! 2. the title yt-dlp extracted, unless it is just a generic manifest/ID-like name
//! 3. a descriptive file name found in the media URL itself
//! 4. a generic-but-nonempty browser title
//! 5. `video_<unix time>`
//!
//! Nothing here is used for YouTube or playlist downloads.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

/// Longest file name stem we create. Leaves room for the folder, " (99)" and the extension
/// inside Windows' 260-character path limit.
const MAX_STEM_CHARS: usize = 120;

/// Longest title accepted from the browser.
pub const MAX_TITLE_INPUT_CHARS: usize = 200;

const RESERVED_DEVICE_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Words that only describe "a stream/manifest", never the actual video.
const GENERIC_WORDS: &[&str] = &[
    "master", "index", "playlist", "manifest", "chunklist", "mediaplaylist", "media", "stream",
    "streams", "video", "videos", "vid", "main", "hls", "dash", "m3u8", "mu8", "m3u", "mpd", "ts",
    "mp4", "mkv", "webm", "file", "output", "default", "live", "source", "segment", "seg",
    "chunk", "init", "prog", "movie", "clip", "download", "proxy", "play", "player", "embed",
    "variant", "rendition", "audio", "av", "unknown", "untitled",
];

/// Makes `raw` safe to use as a Windows file name stem (no extension). May return an empty string.
pub fn sanitize_filename(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            ':' => out.push_str(" - "),
            '/' | '\\' | '|' => out.push('-'),
            '"' => out.push('\''),
            '<' | '>' | '?' | '*' => {}
            '\u{FFFD}' => {}
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut stem = trim_edges(&collapsed);
    if stem.chars().count() > MAX_STEM_CHARS {
        stem = trim_edges(&stem.chars().take(MAX_STEM_CHARS).collect::<String>());
    }
    if stem.is_empty() {
        return stem;
    }
    // Windows refuses names such as CON or NUL.prn even with an extension.
    let first_part = stem.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    if RESERVED_DEVICE_NAMES.contains(&first_part.as_str()) {
        stem.insert(0, '_');
    }
    stem
}

/// Windows silently strips trailing dots/spaces; leading dots make hidden-style names.
fn trim_edges(text: &str) -> String {
    text.trim_matches(|c: char| c == ' ' || c == '.').to_owned()
}

/// True when `title` looks like a manifest/stream/ID name rather than a real video title.
pub fn is_generic_title(title: &str) -> bool {
    let trimmed = title.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("NA") {
        return true;
    }
    let lower = trimmed.to_lowercase();
    let compact: String = lower.chars().filter(|c| !c.is_whitespace()).collect();

    // Hash / UUID style names, and names that are mostly digits.
    let hexish = compact.len() >= 16 && compact.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    if hexish {
        return true;
    }
    let alnum_count = compact.chars().filter(|c| c.is_alphanumeric()).count();
    let digit_count = compact.chars().filter(|c| c.is_ascii_digit()).count();
    if alnum_count > 0 && digit_count * 10 > alnum_count * 6 {
        return true;
    }
    if !lower.contains(char::is_whitespace)
        && lower.chars().count() >= 24
        && digit_count > 0
        && lower.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && lower.chars().any(|c| c.is_ascii_alphabetic())
        && lower.matches(['-', '_']).count() < 2
    {
        return true; // long opaque token such as a base64/ID string
    }

    // Token rule: everything left after dropping numbers, resolutions and "v1"/"a1"/"f2"
    // noise must be a generic word. "video_12345", "master_1080p", "index-f1-v1-a1" all qualify.
    let mut meaningful = 0usize;
    for token in lower.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()) {
        if is_noise_token(token) {
            continue;
        }
        if GENERIC_WORDS.contains(&token) {
            continue;
        }
        meaningful += 1;
    }
    meaningful == 0
}

fn is_noise_token(token: &str) -> bool {
    if token.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    // 1080p, 720p, 4k, 2160p, 800kbps
    let digits_len = token.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits_len > 0 {
        let suffix = &token[digits_len..];
        if matches!(suffix, "p" | "k" | "kbps" | "kb" | "mb" | "fps") {
            return true;
        }
    }
    // v1, a1, f2, s3, hd1 : one or two letters followed by digits
    let letters_len = token.chars().take_while(|c| c.is_ascii_alphabetic()).count();
    letters_len >= 1
        && letters_len <= 2
        && letters_len < token.len()
        && token[letters_len..].chars().all(|c| c.is_ascii_digit())
}

/// True when a browser-supplied title is good enough to name the file, so asking yt-dlp for a
/// title is unnecessary.
pub fn is_usable_title(title: &str) -> bool {
    let clean = sanitize_filename(title);
    !clean.is_empty() && !is_generic_title(&clean)
}

/// The last path segment of `url` without its extension, percent-decoded. None when the URL
/// has no usable segment.
pub fn url_basename_stem(url: &str) -> Option<String> {
    let without_fragment = url.split('#').next().unwrap_or("");
    let without_query = without_fragment.split('?').next().unwrap_or("");
    let rest = without_query.split_once("://").map_or(without_query, |(_, rest)| rest);
    let path = rest.split_once('/').map(|(_, path)| path)?;
    let segment = path.split('/').filter(|part| !part.is_empty()).last()?;
    let decoded = percent_decode(segment);
    let stem = match decoded.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 5 && !ext.contains(' ') => stem,
        _ => decoded.as_str(),
    };
    let stem = stem.trim();
    (!stem.is_empty()).then(|| stem.to_owned())
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(value) = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Picks the file name stem (no extension) for an external media download.
pub fn choose_output_stem(
    ytdlp_title: Option<&str>,
    browser_title: Option<&str>,
    media_url: &str,
    unix_seconds: u64,
) -> String {
    let usable = |candidate: Option<&str>| -> Option<String> {
        let clean = sanitize_filename(candidate?);
        (!clean.is_empty() && !is_generic_title(&clean)).then_some(clean)
    };
    if let Some(name) = usable(browser_title) {
        return name;
    }
    if let Some(name) = usable(ytdlp_title) {
        return name;
    }
    if let Some(name) = usable(url_basename_stem(media_url).as_deref()) {
        return name;
    }
    // A generic page title still describes the page better than a bare timestamp.
    if let Some(title) = browser_title {
        let clean = sanitize_filename(title);
        if !clean.is_empty() {
            return clean;
        }
    }
    format!("video_{unix_seconds}")
}

/// True when `folder` already holds `stem` or `stem.<anything>`. Any extension counts, on purpose:
/// with `-x --no-keep-video` yt-dlp would otherwise reuse (and then delete) an existing video that
/// has the same stem when extracting audio.
fn stem_in_use(folder: &Path, stem: &str) -> bool {
    let wanted = stem.to_lowercase();
    let wanted_dot = format!("{wanted}.");
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        name == wanted || name.starts_with(&wanted_dot)
    })
}

static RESERVED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn reservations() -> &'static Mutex<HashSet<String>> {
    RESERVED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Keeps a chosen name from being handed out twice while its download is still running.
pub struct NameReservation {
    key: String,
}

impl Drop for NameReservation {
    fn drop(&mut self) {
        if let Ok(mut set) = reservations().lock() {
            set.remove(&self.key);
        }
    }
}

/// Returns `stem`, or `stem (2)`, `stem (3)`, ... so it neither overwrites nor collides with an
/// existing file in `folder` or with another download that is currently running.
pub fn reserve_unique_stem(folder: &Path, stem: &str) -> (String, NameReservation) {
    let folder_key = folder.to_string_lossy().to_lowercase();
    let mut set = reservations().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut number = 1u32;
    loop {
        let candidate = if number == 1 {
            stem.to_owned()
        } else {
            format!("{stem} ({number})")
        };
        let key = format!("{folder_key}\u{1}{}", candidate.to_lowercase());
        if !set.contains(&key) && !stem_in_use(folder, &candidate) {
            set.insert(key.clone());
            return (candidate, NameReservation { key });
        }
        number += 1;
        if number > 9999 {
            // Practically unreachable; keep the name unique anyway.
            let candidate = format!("{stem} ({number})");
            let key = format!("{folder_key}\u{1}{}", candidate.to_lowercase());
            set.insert(key.clone());
            return (candidate, NameReservation { key });
        }
    }
}

/// Cleans a title received from the browser: no control characters, single spaces, bounded length.
pub fn clean_browser_title(raw: &str) -> String {
    let spaced: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    spaced
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_TITLE_INPUT_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ytdl-name-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sanitize_removes_windows_invalid_characters() {
        assert_eq!(sanitize_filename(r#"A<B>C:D"E/F\G|H?I*J"#), "ABC - D'E-F-G-HIJ");
        assert_eq!(sanitize_filename("Re:Zero"), "Re - Zero");
        assert_eq!(sanitize_filename("  spaced \t out \n title  "), "spaced out title");
    }

    #[test]
    fn sanitize_never_leaves_trailing_dots_or_spaces() {
        assert_eq!(sanitize_filename("Title... "), "Title");
        assert_eq!(sanitize_filename("...hidden"), "hidden");
    }

    #[test]
    fn sanitize_handles_empty_and_unusable_input() {
        assert_eq!(sanitize_filename(""), "");
        assert_eq!(sanitize_filename("   "), "");
        assert_eq!(sanitize_filename("<>?*"), "");
        assert_eq!(sanitize_filename("..."), "");
    }

    #[test]
    fn sanitize_protects_reserved_device_names() {
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("nul"), "_nul");
        assert_eq!(sanitize_filename("COM1.backup"), "_COM1.backup");
        assert_eq!(sanitize_filename("Console"), "Console");
    }

    #[test]
    fn sanitize_limits_length_and_keeps_unicode() {
        let long = "あ".repeat(500);
        let clean = sanitize_filename(&long);
        assert_eq!(clean.chars().count(), MAX_STEM_CHARS);
        assert_eq!(sanitize_filename("映画 – 第1話"), "映画 – 第1話");
    }

    #[test]
    fn generic_manifest_names_are_detected() {
        for name in [
            "master", "index", "playlist", "MU8", "m3u8", "video_12345", "master_1080p",
            "index-f1-v1-a1", "chunklist", "stream_0", "NA", "", "1700000000",
            "3f2504e0-4f89-11d3-9a0c-0305e82c3301", "manifest",
        ] {
            assert!(is_generic_title(name), "{name:?} should be generic");
        }
    }

    #[test]
    fn real_titles_are_not_generic() {
        for name in [
            "Big Buck Bunny",
            "my-vacation-2023",
            "Episode 5 - The Return",
            "Master Class: Cooking",
            "Index Funds Explained",
            "Video Game History",
            "映画 第1話",
        ] {
            assert!(!is_generic_title(name), "{name:?} should not be generic");
        }
    }

    #[test]
    fn url_basename_is_extracted_and_decoded() {
        assert_eq!(
            url_basename_stem("https://cdn.example.org/a/b/My%20Trip.mp4?token=1").as_deref(),
            Some("My Trip")
        );
        assert_eq!(url_basename_stem("https://cdn.example.org/hls/master.m3u8").as_deref(), Some("master"));
        assert_eq!(url_basename_stem("https://cdn.example.org/proxy/m3u8?d=abc").as_deref(), Some("m3u8"));
        assert_eq!(url_basename_stem("https://cdn.example.org").as_deref(), None);
        assert_eq!(url_basename_stem("https://cdn.example.org/a/%zz.mp4").as_deref(), Some("%zz"));
    }

    #[test]
    fn generic_manifest_uses_browser_title() {
        for manifest in [
            "https://cdn.example.org/hls/master.m3u8",
            "https://cdn.example.org/hls/index.m3u8",
            "https://cdn.example.org/proxy/m3u8?d=xyz",
            "https://cdn.example.org/MU8",
            "https://cdn.example.org/video_12345.ts",
        ] {
            let stem = choose_output_stem(Some("master"), Some("Spirited Away - Watch Online"), manifest, 1);
            assert_eq!(stem, "Spirited Away - Watch Online", "{manifest}");
        }
    }

    #[test]
    fn page_title_beats_names_yt_dlp_derives_from_the_media_url() {
        // yt-dlp names a bare media URL after its file name: pieces.m3u8 -> "pieces", m.m3u8 -> "m".
        let page = "BLEACH: Thousand-Year Blood War - The Calamity Episode 10";
        let expected = "BLEACH - Thousand-Year Blood War - The Calamity Episode 10";
        for (ytdlp, url) in [
            ("pieces", "https://cdn.example.org/video/pieces.m3u8"),
            ("m", "https://cdn.example.org/video/m.m3u8?token=abc"),
            ("stream7x", "https://cdn.example.org/a/stream7x.mpd"),
            ("Some Odd Word", "https://cdn.example.org/Some%20Odd%20Word.mp4"),
        ] {
            assert_eq!(choose_output_stem(Some(ytdlp), Some(page), url, 1), expected, "{url}");
        }
    }

    #[test]
    fn ytdlp_title_is_used_when_the_browser_sent_nothing_usable() {
        let stem = choose_output_stem(Some("Actual Video Title"), None, "https://cdn.example.org/master.m3u8", 1);
        assert_eq!(stem, "Actual Video Title");
        let stem = choose_output_stem(Some("Actual Video Title"), Some("Video"), "https://cdn.example.org/master.m3u8", 1);
        assert_eq!(stem, "Actual Video Title");
    }

    #[test]
    fn usable_title_check() {
        assert!(is_usable_title("BLEACH: Thousand-Year Blood War - The Calamity Episode 10"));
        assert!(!is_usable_title("Video"));
        assert!(!is_usable_title("   "));
        assert!(!is_usable_title("<>?*"));
    }

    #[test]
    fn descriptive_media_url_name_is_preserved_when_no_title_exists() {
        let stem = choose_output_stem(None, None, "https://cdn.example.org/files/Holiday-Clip-Final.mp4", 1);
        assert_eq!(stem, "Holiday-Clip-Final");
        let stem = choose_output_stem(Some("Holiday-Clip-Final"), Some(""), "https://cdn.example.org/Holiday-Clip-Final.mp4", 1);
        assert_eq!(stem, "Holiday-Clip-Final");
    }

    #[test]
    fn missing_titles_fall_back_safely() {
        let stem = choose_output_stem(None, None, "https://cdn.example.org/hls/master.m3u8", 1700000000);
        assert_eq!(stem, "video_1700000000");
        let stem = choose_output_stem(Some("NA"), Some("   "), "https://cdn.example.org/", 42);
        assert_eq!(stem, "video_42");
        let stem = choose_output_stem(Some("master"), Some("<>?*"), "https://cdn.example.org/index.m3u8", 7);
        assert_eq!(stem, "video_7");
    }

    #[test]
    fn generic_page_title_beats_a_bare_timestamp() {
        let stem = choose_output_stem(None, Some("Video"), "https://cdn.example.org/master.m3u8", 5);
        assert_eq!(stem, "Video");
    }

    #[test]
    fn manifest_names_are_never_the_final_name_when_a_title_exists() {
        for generic in ["master", "index", "playlist"] {
            let stem = choose_output_stem(Some(generic), Some("Real Title"), "https://x.example/a.m3u8", 1);
            assert_eq!(stem, "Real Title");
        }
    }

    #[test]
    fn duplicate_titles_get_numbered_names() {
        let dir = temp_folder("dupes");
        let (first, _hold_first) = reserve_unique_stem(&dir, "Same Title");
        assert_eq!(first, "Same Title");
        // A second download of the same title while the first is still running.
        let (second, _hold_second) = reserve_unique_stem(&dir, "Same Title");
        assert_eq!(second, "Same Title (2)");
        // A finished file on disk also counts, whatever its extension.
        std::fs::write(dir.join("Same Title (3).ts"), b"x").unwrap();
        let (third, _hold_third) = reserve_unique_stem(&dir, "Same Title");
        assert_eq!(third, "Same Title (4)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn existing_file_is_never_reused() {
        let dir = temp_folder("existing");
        std::fs::write(dir.join("Movie Night.mp4"), b"x").unwrap();
        std::fs::write(dir.join("MOVIE NIGHT (2).MKV"), b"x").unwrap();
        let (name, _hold) = reserve_unique_stem(&dir, "Movie Night");
        assert_eq!(name, "Movie Night (3)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn same_title_in_another_format_is_still_renamed_to_protect_existing_files() {
        let dir = temp_folder("kinds");
        std::fs::write(dir.join("Episode 10.mp4"), b"x").unwrap();
        let (audio, _hold) = reserve_unique_stem(&dir, "Episode 10");
        assert_eq!(audio, "Episode 10 (2)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reservation_is_released_after_the_download_ends() {
        let dir = temp_folder("release");
        {
            let (name, _hold) = reserve_unique_stem(&dir, "Clip");
            assert_eq!(name, "Clip");
        }
        let (again, _hold) = reserve_unique_stem(&dir, "Clip");
        assert_eq!(again, "Clip");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn browser_title_is_cleaned_and_bounded() {
        assert_eq!(clean_browser_title("  A \n\t title\u{0}  "), "A title");
        assert_eq!(clean_browser_title(&"x".repeat(1000)).chars().count(), MAX_TITLE_INPUT_CHARS);
        assert_eq!(clean_browser_title(""), "");
    }
}
