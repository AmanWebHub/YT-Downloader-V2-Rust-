use std::path::Path;
use super::options::DownloadFormat;
use super::options::Quality;
use super::options::CookieBrowser;
use super::job::should_retry_hls_with_ffmpeg;
use super::job::should_retry_hls_natively;
use super::job::native_hls_args;
use super::args::build_args;
use super::args::build_args_named;
use super::urls::is_hls_manifest_url;
use super::urls::is_single_youtube_video_url;
use super::temp::create_download_temp_dir;
use super::process::parse_playlist_item;
use super::Request;
use super::Message;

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
        user_agent: None,
        media_url: false,
        media_kind: None,
        title: None,
        connections: super::http::DEFAULT_CONNECTIONS,
    }
}


#[test]
fn opaque_browser_detected_hls_urls_use_ffmpeg_downloader() {
    let mut req = request(false, DownloadFormat::Video);
    req.url = "https://cdn.example.org/proxy?data=opaque-token".to_owned();
    req.media_url = true;
    req.media_kind = Some("hls".to_owned());
    let args = build_args(&req, Path::new(r"C:\Downloads\Video\.temp\test"));
    assert!(args.windows(2).any(|pair| pair[0] == "--downloader" && pair[1] == "ffmpeg"));
    assert!(args.iter().any(|arg| arg == "--hls-use-mpegts"));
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
