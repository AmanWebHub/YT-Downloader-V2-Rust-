//! Integration tests for the built-in engines, run against a controlled local HTTP server.
//! Tests that need FFmpeg/ffprobe print `SKIPPED` and pass trivially when they are unavailable;
//! the test report in the changelog states which ones really ran.

use super::http::{self, download_file, probe, FileProgress, HttpError, NetOptions};
use super::manifest::StreamError;
use super::route::{self, Inspection};
use super::sniff::MediaKind;
use super::stream_engine::{self, StreamJob};
use super::tools::{bundled_bin_dir, bundled_tool};
use super::{CookieBrowser, DownloadFormat, Message, Quality, Request};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

// ---------------------------------------------------------------- test server

#[derive(Clone, Debug)]
struct Hit {
    path: String,
    range: Option<String>,
    referer: Option<String>,
}

struct Resp {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
    headers: Vec<(String, String)>,
    /// Send only this many body bytes, then break the connection.
    drop_after: Option<usize>,
}

impl Resp {
    fn ok(content_type: &'static str, body: Vec<u8>) -> Self {
        Self {
            status: 200,
            content_type,
            body,
            headers: Vec::new(),
            drop_after: None,
        }
    }
    fn status(status: u16) -> Self {
        Self {
            status,
            content_type: "text/plain",
            body: b"nope".to_vec(),
            headers: Vec::new(),
            drop_after: None,
        }
    }
}

struct BrokenReader {
    data: Cursor<Vec<u8>>,
    left: usize,
}

impl Read for BrokenReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.left == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionReset,
                "test: connection dropped",
            ));
        }
        let want = buf.len().min(self.left);
        let read = self.data.read(&mut buf[..want])?;
        self.left -= read;
        Ok(read)
    }
}

struct TestServer {
    port: u16,
    hits: Arc<Mutex<Vec<Hit>>>,
    server: Arc<tiny_http::Server>,
}

impl TestServer {
    fn start(handler: impl Fn(&Hit) -> Resp + Send + Sync + 'static) -> Self {
        let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").expect("bind"));
        let port = server.server_addr().to_ip().expect("ip").port();
        let hits = Arc::new(Mutex::new(Vec::new()));
        let handler = Arc::new(handler);
        let (worker_server, worker_hits) = (server.clone(), hits.clone());
        thread::spawn(move || {
            for request in worker_server.incoming_requests() {
                let (handler, hits) = (handler.clone(), worker_hits.clone());
                thread::spawn(move || {
                    let header = |name: &str| {
                        request
                            .headers()
                            .iter()
                            .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
                            .map(|h| h.value.as_str().to_owned())
                    };
                    let hit = Hit {
                        path: request.url().to_owned(),
                        range: header("Range"),
                        referer: header("Referer"),
                    };
                    hits.lock().unwrap().push(hit.clone());
                    let resp = handler(&hit);
                    let mut headers = vec![tiny_http::Header::from_bytes(
                        &b"Content-Type"[..],
                        resp.content_type.as_bytes(),
                    )
                    .unwrap()];
                    for (name, value) in &resp.headers {
                        headers.push(
                            tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes())
                                .unwrap(),
                        );
                    }
                    let length = resp.body.len();
                    let reader: Box<dyn Read + Send> = match resp.drop_after {
                        Some(left) => Box::new(BrokenReader {
                            data: Cursor::new(resp.body),
                            left,
                        }),
                        None => Box::new(Cursor::new(resp.body)),
                    };
                    // A real Content-Length (as real servers send) instead of tiny_http's default
                    // switch to chunked encoding for bodies over 32 KiB.
                    let response = tiny_http::Response::new(
                        tiny_http::StatusCode(resp.status),
                        headers,
                        reader,
                        Some(length),
                        None,
                    )
                    .with_chunked_threshold(usize::MAX);
                    let _ = request.respond(response);
                });
            }
        });
        Self { port, hits, server }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{}", self.port, path)
    }

    fn hits(&self) -> Vec<Hit> {
        self.hits.lock().unwrap().clone()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.server.unblock();
    }
}

/// Serves `data` honouring (or ignoring) a `Range` header.
fn range_resp(data: &[u8], range: Option<&str>, support: bool, content_type: &'static str) -> Resp {
    let total = data.len() as u64;
    if support {
        if let Some(spec) = range.and_then(|value| value.strip_prefix("bytes=")) {
            let (start, end) = spec.split_once('-').unwrap();
            let start: u64 = start.parse().unwrap();
            let end: u64 = if end.is_empty() {
                total - 1
            } else {
                end.parse::<u64>().unwrap().min(total - 1)
            };
            let mut resp = Resp::ok(content_type, data[start as usize..=end as usize].to_vec());
            resp.status = 206;
            resp.headers.push((
                "Content-Range".to_owned(),
                format!("bytes {start}-{end}/{total}"),
            ));
            resp.headers
                .push(("Accept-Ranges".to_owned(), "bytes".to_owned()));
            return resp;
        }
    }
    Resp::ok(content_type, data.to_vec())
}

// -------------------------------------------------------------------- helpers

fn mp4_bytes(len: usize) -> Vec<u8> {
    let mut data = vec![0, 0, 0, 0x20];
    data.extend_from_slice(b"ftypisom");
    let mut state = 0x1234_5678u32;
    while data.len() < len {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        data.push((state >> 24) as u8);
    }
    data
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ytdl-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn opts(connections: usize) -> NetOptions {
    NetOptions::new(None, None, None, connections)
}

fn request(url: &str, folder: &Path, format: DownloadFormat) -> Request {
    Request {
        url: url.to_owned(),
        playlist: false,
        format,
        quality: Quality::Best,
        cookies: CookieBrowser::Off,
        cookies_file: String::new(),
        output_folder: folder.to_string_lossy().into_owned(),
        referer: None,
        origin: None,
        user_agent: None,
        media_url: true,
        media_kind: None,
        title: None,
        connections: 4,
    }
}

fn no_progress(_: FileProgress) {}

fn ffmpeg_available() -> bool {
    bundled_bin_dir()
        .and_then(|dir| bundled_tool(&dir, "ffmpeg"))
        .is_some()
        && Command::new("ffprobe").arg("-version").output().is_ok()
}

macro_rules! need_ffmpeg {
    () => {
        if !ffmpeg_available() {
            eprintln!("SKIPPED: needs ffmpeg in ./bin and ffprobe on PATH");
            return;
        }
    };
}

fn ffmpeg(args: &[&str]) {
    let output = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// `(codec_type, height)` per stream and the duration of a media file.
fn probe_streams(path: &Path) -> (Vec<(String, u32)>, f64) {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,height:format=duration",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let streams = value["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["codec_type"].as_str().unwrap().to_owned(),
                s["height"].as_u64().unwrap_or(0) as u32,
            )
        })
        .collect();
    let duration = value["format"]["duration"]
        .as_str()
        .and_then(|d| d.parse().ok())
        .unwrap_or(0.0);
    (streams, duration)
}

fn read_all(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

// --------------------------------------------------------- direct HTTP engine

#[test]
fn direct_mp4_downloads_in_parallel_ranges_and_matches_exactly() {
    let data = Arc::new(mp4_bytes(6 * 1024 * 1024 + 123));
    let served = data.clone();
    let server =
        TestServer::start(move |hit| range_resp(&served, hit.range.as_deref(), true, "video/mp4"));
    let dir = temp_dir("parallel");
    let url = server.url("/movie.mp4");
    let agent = http::agent();
    let options = opts(4);
    let info = probe(&agent, &url, &options, 64 * 1024).unwrap();
    assert!(info.accepts_ranges);
    assert_eq!(info.total, Some(data.len() as u64));
    let dest = dir.join("out.mp4");
    download_file(
        &agent,
        &url,
        &options,
        &dir.join("ws"),
        &dest,
        &info,
        &no_progress,
    )
    .unwrap();
    assert_eq!(read_all(&dest), *data);
    let range_hits = server
        .hits()
        .iter()
        .filter(|hit| hit.range.is_some())
        .count();
    assert!(
        range_hits >= 6,
        "expected several ranged requests, saw {range_hits}"
    );
    assert!(!dir.join("ws").join("download.part").exists());
}

#[test]
fn webm_and_extensionless_direct_urls_are_identified_by_content() {
    let mut webm = vec![
        0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x86, 0x81, 0x01, 0x42, 0x82, 0x84,
    ];
    webm.extend_from_slice(b"webm");
    webm.resize(3 * 1024 * 1024, 7);
    let mp4 = Arc::new(mp4_bytes(3 * 1024 * 1024));
    let (webm_data, mp4_data) = (Arc::new(webm), mp4.clone());
    let (w, m) = (webm_data.clone(), mp4_data.clone());
    let server = TestServer::start(move |hit| {
        if hit.path.starts_with("/clip") {
            range_resp(&w, hit.range.as_deref(), true, "video/webm")
        } else {
            // Opaque endpoint: no extension, generic content type.
            range_resp(&m, hit.range.as_deref(), true, "application/octet-stream")
        }
    });
    let dir = temp_dir("sniff");
    let options = opts(4);

    let req = request(&server.url("/clip.webm"), &dir, DownloadFormat::Video);
    let Inspection::Direct { kind, .. } = route::inspect(&req, &options) else {
        panic!("expected a direct file")
    };
    assert_eq!(kind, MediaKind::WebM);

    let req = request(
        &server.url("/getvid?evid=aGVsbG8tdG9rZW4"),
        &dir,
        DownloadFormat::Video,
    );
    let Inspection::Direct { probe, kind } = route::inspect(&req, &options) else {
        panic!("expected a direct file")
    };
    assert_eq!(kind, MediaKind::Mp4);
    let messages = Mutex::new(Vec::new());
    let done = route::run_direct(&req, &options, &probe, kind, "My Video", &|m| {
        messages.lock().unwrap().push(m)
    });
    let Message::Done { ok, .. } = done else {
        panic!("done expected")
    };
    assert!(ok);
    assert_eq!(read_all(&dir.join("My Video.mp4")), *mp4_data);
    assert!(!dir.join(".temp").join("x").exists());
    // The resume workspace is removed after success.
    let leftovers: Vec<_> = std::fs::read_dir(dir.join(".temp"))
        .map(|d| d.flatten().collect())
        .unwrap_or_default();
    assert!(leftovers.is_empty(), "workspace should be cleaned up");
}

#[test]
fn extensionless_hls_and_web_pages_are_told_apart() {
    let playlist =
        b"#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nseg.ts\n#EXT-X-ENDLIST\n".to_vec();
    let server = TestServer::start(move |hit| {
        if hit.path.starts_with("/proxy") {
            Resp::ok("text/html; charset=utf-8", playlist.clone()) // wrong content type on purpose
        } else {
            Resp::ok(
                "text/html",
                b"<!DOCTYPE html><html><body>Please log in</body></html>".to_vec(),
            )
        }
    });
    let dir = temp_dir("kinds");
    let options = opts(2);
    let req = request(
        &server.url("/proxy?data=eyJ1IjoiMSJ9"),
        &dir,
        DownloadFormat::Video,
    );
    assert!(matches!(
        route::inspect(&req, &options),
        Inspection::Manifest {
            kind: MediaKind::Hls
        }
    ));
    let req = request(
        &server.url("/getvid?evid=expired"),
        &dir,
        DownloadFormat::Video,
    );
    assert!(matches!(
        route::inspect(&req, &options),
        Inspection::Defer { note: Some(_) }
    ));
}

#[test]
fn interrupted_download_resumes_without_refetching_finished_chunks() {
    let data = Arc::new(mp4_bytes(8 * 1024 * 1024));
    let served = data.clone();
    let healthy = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = healthy.clone();
    let server = TestServer::start(move |hit| {
        let mut resp = range_resp(&served, hit.range.as_deref(), true, "video/mp4");
        // Until "healthy", every chunk starting at 4 MiB or later dies half-way.
        let start: u64 = hit
            .range
            .as_deref()
            .and_then(|r| r.strip_prefix("bytes=")?.split('-').next()?.parse().ok())
            .unwrap_or(0);
        if !flag.load(Ordering::SeqCst) && start >= 4 * 1024 * 1024 && hit.range.is_some() {
            resp.drop_after = Some(1000);
        }
        resp
    });
    let dir = temp_dir("resume");
    let workspace = dir.join("ws");
    let dest = dir.join("out.mp4");
    let url = server.url("/big.mp4");
    let agent = http::agent();
    let options = opts(4);
    let info = probe(&agent, &url, &options, 64 * 1024).unwrap();

    let failure = download_file(
        &agent,
        &url,
        &options,
        &workspace,
        &dest,
        &info,
        &no_progress,
    )
    .unwrap_err();
    assert!(failure.is_transient(), "unexpected error: {failure}");
    assert!(!dest.exists(), "no final file may exist after a failure");
    assert!(
        workspace.join("download.part").is_file() && workspace.join("download.state").is_file()
    );
    let finished = std::fs::read_to_string(workspace.join("download.state"))
        .unwrap()
        .lines()
        .filter(|l| l.starts_with('c'))
        .count();
    assert!(
        finished >= 1,
        "some chunks should have completed before the failure"
    );

    healthy.store(true, Ordering::SeqCst);
    let before = server.hits().len();
    download_file(
        &agent,
        &url,
        &options,
        &workspace,
        &dest,
        &info,
        &no_progress,
    )
    .unwrap();
    assert_eq!(read_all(&dest), *data);
    let resumed_requests = server.hits().len() - before;
    let chunk_total = 8 * 1024 * 1024 / (1024 * 1024); // 1 MiB chunks for this size and connection count
    assert_eq!(
        resumed_requests,
        chunk_total - finished,
        "only unfinished chunks may be requested again"
    );
}

#[test]
fn server_without_range_support_uses_a_sequential_download() {
    let data = Arc::new(mp4_bytes(4 * 1024 * 1024 + 17));
    let served = data.clone();
    let server =
        TestServer::start(move |hit| range_resp(&served, hit.range.as_deref(), false, "video/mp4"));
    let dir = temp_dir("norange");
    let url = server.url("/plain.mp4");
    let agent = http::agent();
    let options = opts(8);
    let info = probe(&agent, &url, &options, 64 * 1024).unwrap();
    assert!(!info.accepts_ranges);
    let dest = dir.join("out.mp4");
    download_file(
        &agent,
        &url,
        &options,
        &dir.join("ws"),
        &dest,
        &info,
        &no_progress,
    )
    .unwrap();
    assert_eq!(read_all(&dest), *data);
    // After the probe, exactly one plain GET: no parallel chunk requests were attempted.
    let hits = server.hits();
    assert_eq!(hits.iter().filter(|h| h.range.is_none()).count(), 1);
}

#[test]
fn server_that_lies_about_ranges_falls_back_cleanly() {
    let data = Arc::new(mp4_bytes(5 * 1024 * 1024));
    let served = data.clone();
    let count = Arc::new(AtomicUsize::new(0));
    let counter = count.clone();
    let server = TestServer::start(move |hit| {
        // The probe's range request is honoured; later ranged requests get the whole file with 200.
        let first = counter.fetch_add(1, Ordering::SeqCst) == 0;
        range_resp(&served, hit.range.as_deref(), first, "video/mp4")
    });
    let dir = temp_dir("liar");
    let url = server.url("/liar.mp4");
    let agent = http::agent();
    let options = opts(4);
    let info = probe(&agent, &url, &options, 64 * 1024).unwrap();
    assert!(info.accepts_ranges);
    let dest = dir.join("out.mp4");
    download_file(
        &agent,
        &url,
        &options,
        &dir.join("ws"),
        &dest,
        &info,
        &no_progress,
    )
    .unwrap();
    assert_eq!(read_all(&dest), *data);
}

#[test]
fn flaky_chunk_is_retried() {
    let data = Arc::new(mp4_bytes(5 * 1024 * 1024));
    let served = data.clone();
    let failures = Arc::new(AtomicUsize::new(0));
    let counter = failures.clone();
    let server = TestServer::start(move |hit| {
        let second_chunk = hit.range.as_deref() == Some("bytes=1048576-2097151");
        if second_chunk && counter.fetch_add(1, Ordering::SeqCst) < 2 {
            return Resp::status(503);
        }
        range_resp(&served, hit.range.as_deref(), true, "video/mp4")
    });
    let dir = temp_dir("flaky");
    let url = server.url("/flaky.mp4");
    let agent = http::agent();
    let options = opts(4);
    let info = probe(&agent, &url, &options, 64 * 1024).unwrap();
    let dest = dir.join("out.mp4");
    download_file(
        &agent,
        &url,
        &options,
        &dir.join("ws"),
        &dest,
        &info,
        &no_progress,
    )
    .unwrap();
    assert_eq!(read_all(&dest), *data);
    assert!(
        failures.load(Ordering::SeqCst) >= 3,
        "the failing chunk should have been requested again"
    );
}

#[test]
fn missing_referer_is_reported_clearly_and_forwarding_it_works() {
    let data = Arc::new(mp4_bytes(300 * 1024));
    let served = data.clone();
    let server = TestServer::start(move |hit| {
        if hit.referer.as_deref() != Some("https://player.example/watch/1") {
            return Resp::status(403);
        }
        range_resp(&served, hit.range.as_deref(), true, "video/mp4")
    });
    let dir = temp_dir("referer");
    let url = server.url("/guarded.mp4");
    let agent = http::agent();

    let error = probe(&agent, &url, &opts(2), 1024).unwrap_err();
    assert!(matches!(error, HttpError::Status { code: 403, .. }));
    assert!(error.to_string().contains("Referer"), "message: {error}");

    let with_referer = NetOptions::new(Some("https://player.example/watch/1".to_owned()), None, None, 2);
    let info = probe(&agent, &url, &with_referer, 1024).unwrap();
    let dest = dir.join("out.mp4");
    download_file(
        &agent,
        &url,
        &with_referer,
        &dir.join("ws"),
        &dest,
        &info,
        &no_progress,
    )
    .unwrap();
    assert_eq!(read_all(&dest), *data);
}

#[test]
fn expired_links_and_secrets_in_messages() {
    let server = TestServer::start(|_| Resp::status(410));
    let url = server.url("/video.mp4?token=SECRET-TOKEN-123&sig=abcdef");
    let error = probe(&http::agent(), &url, &opts(2), 1024).unwrap_err();
    let text = error.to_string();
    assert!(text.contains("expired"), "message: {text}");
    assert!(
        !text.contains("SECRET-TOKEN-123") && !text.contains("sig="),
        "query strings must never appear: {text}"
    );
}

#[test]
fn truncated_final_file_is_never_published() {
    // A server that promises more than it delivers and does not support ranges.
    let data = mp4_bytes(2 * 1024 * 1024);
    let server = TestServer::start(move |_| {
        let mut resp = Resp::ok("video/mp4", data.clone());
        resp.drop_after = Some(1_000_000);
        resp
    });
    let dir = temp_dir("truncated");
    let url = server.url("/cut.mp4");
    let agent = http::agent();
    let options = opts(2);
    let info = probe(&agent, &url, &options, 64 * 1024).unwrap();
    let dest = dir.join("out.mp4");
    let error = download_file(
        &agent,
        &url,
        &options,
        &dir.join("ws"),
        &dest,
        &info,
        &no_progress,
    )
    .unwrap_err();
    assert!(error.is_transient(), "{error}");
    assert!(!dest.exists());
}

// ------------------------------------------------------- HLS / DASH (FFmpeg)

fn make_hls(
    dir: &Path,
    name: &str,
    size: &str,
    with_audio: bool,
    with_video: bool,
    key_info: Option<&Path>,
) {
    let mut args: Vec<String> = Vec::new();
    let mut add = |items: &[&str]| args.extend(items.iter().map(|s| s.to_string()));
    if with_video {
        add(&[
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc=size={size}:rate=25:duration=6"),
        ]);
    }
    if with_audio {
        add(&["-f", "lavfi", "-i", "sine=frequency=440:duration=6"]);
    }
    if with_video {
        add(&["-c:v", "libx264", "-g", "50", "-pix_fmt", "yuv420p"]);
    }
    if with_audio {
        add(&["-c:a", "aac"]);
    }
    add(&[
        "-f",
        "hls",
        "-hls_time",
        "2",
        "-hls_playlist_type",
        "vod",
        "-hls_segment_filename",
    ]);
    args.push(
        dir.join(format!("{name}-%03d.ts"))
            .to_string_lossy()
            .into_owned(),
    );
    if let Some(key_info) = key_info {
        args.push("-hls_key_info_file".to_owned());
        args.push(key_info.to_string_lossy().into_owned());
    }
    args.push(
        dir.join(format!("{name}.m3u8"))
            .to_string_lossy()
            .into_owned(),
    );
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    ffmpeg(&refs);
}

fn file_server(
    dir: PathBuf,
    overrides: impl Fn(&Hit) -> Option<Resp> + Send + Sync + 'static,
) -> TestServer {
    let cache: Mutex<HashMap<String, Arc<Vec<u8>>>> = Mutex::new(HashMap::new());
    TestServer::start(move |hit| {
        if let Some(resp) = overrides(hit) {
            return resp;
        }
        let name = hit
            .path
            .trim_start_matches('/')
            .split('?')
            .next()
            .unwrap()
            .to_owned();
        let data = {
            let mut cache = cache.lock().unwrap();
            match cache.get(&name) {
                Some(data) => data.clone(),
                None => match std::fs::read(dir.join(&name)) {
                    Ok(bytes) => {
                        let bytes = Arc::new(bytes);
                        cache.insert(name.clone(), bytes.clone());
                        bytes
                    }
                    Err(_) => return Resp::status(404),
                },
            }
        };
        let content_type = if name.ends_with(".m3u8") {
            "application/vnd.apple.mpegurl"
        } else {
            "application/octet-stream"
        };
        range_resp(&data, hit.range.as_deref(), true, content_type)
    })
}

fn run_stream(
    url: &str,
    kind: MediaKind,
    format: DownloadFormat,
    quality: Quality,
    dir: &Path,
    stem: &str,
) -> Result<PathBuf, StreamError> {
    let workspace = dir.join(".temp").join("ws");
    let options = opts(4);
    let out_dir = dir.to_path_buf();
    let job = StreamJob {
        url,
        kind,
        format,
        quality,
        opts: &options,
        workspace: &workspace,
        output_folder: &out_dir,
        stem,
    };
    stream_engine::run(&job, &|_m| {})
}

#[test]
fn hls_master_selects_resolution_and_merges_separate_audio() {
    need_ffmpeg!();
    let media = temp_dir("hls-media");
    make_hls(&media, "v90", "160x90", false, true, None);
    make_hls(&media, "v180", "320x180", false, true, None);
    make_hls(&media, "aud", "0x0", true, false, None);
    let master = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"English\",LANGUAGE=\"en\",DEFAULT=YES,URI=\"aud.m3u8\"\n\
#EXT-X-STREAM-INF:BANDWIDTH=300000,RESOLUTION=160x90,CODECS=\"avc1.42c00d,mp4a.40.2\",AUDIO=\"a\"\nv90.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=320x180,CODECS=\"avc1.42c00d,mp4a.40.2\",AUDIO=\"a\"\nv180.m3u8\n";
    std::fs::write(media.join("master.m3u8"), master).unwrap();
    let server = file_server(media.clone(), |hit| {
        // The master is served from an extensionless proxy-style URL.
        None.or_else(|| {
            hit.path.starts_with("/proxy").then(|| {
                Resp::ok(
                    "text/plain",
                    std::fs::read(
                        std::env::temp_dir()
                            .join(format!("ytdl-test-{}-hls-media", std::process::id()))
                            .join("master.m3u8"),
                    )
                    .unwrap(),
                )
            })
        })
    });
    let out = temp_dir("hls-out");
    let result = run_stream(
        &server.url("/proxy?data=abc123"),
        MediaKind::Hls,
        DownloadFormat::Video,
        Quality::Best,
        &out,
        "Best",
    );
    let path = result.unwrap();
    let (streams, duration) = probe_streams(&path);
    assert!(
        streams.contains(&("video".to_owned(), 180)),
        "streams: {streams:?}"
    );
    assert!(
        streams.iter().any(|(kind, _)| kind == "audio"),
        "separate audio must be merged: {streams:?}"
    );
    assert!((5.0..7.5).contains(&duration), "duration {duration}");
    assert_eq!(path.extension().unwrap(), "mp4");

    // A lower cap must pick the smaller rendition.
    let out = temp_dir("hls-out-small");
    let path = run_stream(
        &server.url("/master.m3u8"),
        MediaKind::Hls,
        DownloadFormat::Video,
        Quality::Up720,
        &out,
        "Capped",
    )
    .unwrap();
    assert!(probe_streams(&path).0.contains(&("video".to_owned(), 180)));
    // Audio-only request produces an MP3.
    let out = temp_dir("hls-out-audio");
    let path = run_stream(
        &server.url("/master.m3u8"),
        MediaKind::Hls,
        DownloadFormat::Audio,
        Quality::Best,
        &out,
        "Song",
    )
    .unwrap();
    assert_eq!(path.extension().unwrap(), "mp3");
    assert!(probe_streams(&path)
        .0
        .iter()
        .all(|(kind, _)| kind == "audio"));
}

#[test]
fn hls_media_playlist_aes128_decrypts_and_failed_segment_is_retried() {
    need_ffmpeg!();
    let media = temp_dir("hls-aes");
    let key: Vec<u8> = (0u8..16).collect();
    std::fs::write(media.join("key.bin"), &key).unwrap();
    std::fs::write(
        media.join("keyinfo.txt"),
        format!("key.bin\n{}\n", media.join("key.bin").display()),
    )
    .unwrap();
    make_hls(
        &media,
        "enc",
        "160x90",
        true,
        true,
        Some(&media.join("keyinfo.txt")),
    );
    let failures = Arc::new(AtomicUsize::new(0));
    let counter = failures.clone();
    let server = file_server(media.clone(), move |hit| {
        // The second segment fails twice before it works.
        if hit.path.starts_with("/enc-001.ts") && counter.fetch_add(1, Ordering::SeqCst) < 2 {
            return Some(Resp::status(500));
        }
        None
    });
    let out = temp_dir("hls-aes-out");
    let path = run_stream(
        &server.url("/enc.m3u8"),
        MediaKind::Hls,
        DownloadFormat::Video,
        Quality::Best,
        &out,
        "Encrypted",
    )
    .unwrap();
    let (streams, duration) = probe_streams(&path);
    assert!(
        streams.iter().any(|(k, _)| k == "video") && streams.iter().any(|(k, _)| k == "audio"),
        "{streams:?}"
    );
    assert!((5.0..7.5).contains(&duration), "{duration}");
    assert!(
        failures.load(Ordering::SeqCst) >= 3,
        "failed segment must have been requested again"
    );
}

#[test]
fn hls_segment_that_returns_a_web_page_is_reported_as_expired() {
    need_ffmpeg!();
    let media = temp_dir("hls-html");
    make_hls(&media, "v", "160x90", true, true, None);
    let server = file_server(media.clone(), |hit| {
        hit.path
            .starts_with("/v-001.ts")
            .then(|| Resp::ok("text/html", b"<html>Access denied</html>".to_vec()))
    });
    let out = temp_dir("hls-html-out");
    let error = run_stream(
        &server.url("/v.m3u8"),
        MediaKind::Hls,
        DownloadFormat::Video,
        Quality::Best,
        &out,
        "X",
    )
    .unwrap_err();
    assert!(error.to_string().contains("expired"), "message: {error}");
}

#[test]
fn drm_protected_hls_and_dash_are_refused_with_a_clear_message() {
    let hls = "#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://k\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n#EXTINF:4,\na.ts\n#EXT-X-ENDLIST\n";
    let mpd = r#"<MPD type="static" mediaPresentationDuration="PT4S"><Period><AdaptationSet contentType="video" mimeType="video/mp4">
<ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/>
<Representation id="1" bandwidth="1" width="10" height="10"><BaseURL>a.mp4</BaseURL></Representation></AdaptationSet></Period></MPD>"#;
    let server = TestServer::start(move |hit| {
        if hit.path.starts_with("/a.m3u8") {
            Resp::ok("text/plain", hls.as_bytes().to_vec())
        } else {
            Resp::ok("text/plain", mpd.as_bytes().to_vec())
        }
    });
    let out = temp_dir("drm");
    for (path, kind) in [("/a.m3u8", MediaKind::Hls), ("/a.mpd", MediaKind::Dash)] {
        let error = run_stream(
            &server.url(path),
            kind,
            DownloadFormat::Video,
            Quality::Best,
            &out,
            "Drm",
        )
        .unwrap_err();
        assert!(matches!(error, StreamError::Drm(_)), "{error}");
        assert!(error.to_string().contains("does not bypass DRM"));
    }
    // Nothing was downloaded: the only requests were for the manifests themselves.
    assert!(server
        .hits()
        .iter()
        .all(|hit| hit.path.ends_with(".m3u8") || hit.path.ends_with(".mpd")));
}

#[test]
fn dash_with_separate_audio_and_video_is_merged() {
    need_ffmpeg!();
    let media = temp_dir("dash");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=320x180:rate=25:duration=6",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=330:duration=6",
        "-map",
        "0:v",
        "-map",
        "1:a",
        "-c:v",
        "libx264",
        "-g",
        "50",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-f",
        "dash",
        "-seg_duration",
        "2",
        "-use_template",
        "1",
        "-use_timeline",
        "1",
        "-adaptation_sets",
        "id=0,streams=v id=1,streams=a",
        media.join("manifest.mpd").to_str().unwrap(),
    ]);
    let server = file_server(media.clone(), |_| None);
    let out = temp_dir("dash-out");
    let path = run_stream(
        &server.url("/manifest.mpd"),
        MediaKind::Dash,
        DownloadFormat::Video,
        Quality::Best,
        &out,
        "Dash",
    )
    .unwrap();
    let (streams, duration) = probe_streams(&path);
    assert!(streams.contains(&("video".to_owned(), 180)), "{streams:?}");
    assert!(
        streams.iter().any(|(kind, _)| kind == "audio"),
        "{streams:?}"
    );
    assert!((5.0..7.5).contains(&duration), "{duration}");
}

#[test]
fn built_in_engine_uses_the_requested_container_rules() {
    assert_eq!(
        stream_engine::choose_container("avc1.640028,mp4a.40.2"),
        "mp4"
    );
    assert_eq!(stream_engine::choose_container("vp09.00.40.08,opus"), "mkv");
    assert_eq!(stream_engine::choose_container(""), "mp4");
}

#[test]
fn direct_audio_request_is_converted_to_mp3() {
    need_ffmpeg!();
    let media = temp_dir("direct-audio");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=500:duration=3",
        "-c:a",
        "libmp3lame",
        media.join("tone.mp3").to_str().unwrap(),
    ]);
    let bytes = Arc::new(read_all(&media.join("tone.mp3")));
    let served = bytes.clone();
    let server = TestServer::start(move |hit| {
        range_resp(
            &served,
            hit.range.as_deref(),
            true,
            "application/octet-stream",
        )
    });
    let out = temp_dir("direct-audio-out");
    let req = request(&server.url("/audio?id=7"), &out, DownloadFormat::Audio);
    let options = opts(4);
    let Inspection::Direct { probe, kind } = route::inspect(&req, &options) else {
        panic!("direct expected")
    };
    assert_eq!(kind, MediaKind::Mp3);
    let Message::Done { ok, text, .. } =
        route::run_direct(&req, &options, &probe, kind, "Tone", &|_| {})
    else {
        panic!()
    };
    assert!(ok, "{text}");
    let (streams, _) = probe_streams(&out.join("Tone.mp3"));
    assert_eq!(streams.len(), 1);
}
