

/// Recognizes ordinary `.m3u8` URLs and proxy routes such as `/proxy/m3u8?token=…`.
/// Query strings are ignored so a token or filename cannot accidentally trigger HLS mode.
pub(super) fn is_hls_manifest_url(url: &str) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    path.ends_with(".m3u8") || path.split('/').any(|segment| segment == "m3u8")
}

pub(super) fn looks_like_youtube(url: &str) -> bool {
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
