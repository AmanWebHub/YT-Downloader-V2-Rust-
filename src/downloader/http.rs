//! Native HTTP download engine (V2.3.0).
//!
//! - Content-aware `probe` using a bounded `Range: bytes=0-N` request (never downloads a whole file
//!   just to identify it).
//! - Parallel chunked downloads when the server really supports `Range` (verified from the
//!   `206` + `Content-Range` replies, never assumed), with a plain sequential fallback.
//! - Resume from a small state file kept in the per-download workspace.
//! - Retries with back-off; 429/503 replies reduce the number of active connections.
//! - The final file is only produced (by rename) once its size has been validated.
//!
//! Written independently from the HTTP/1.1 range semantics (RFC 9110); it does not use any
//! Ghost Downloader code.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";
pub const DEFAULT_CONNECTIONS: usize = 8;
pub const MAX_CONNECTIONS: usize = 16;
const MIN_CHUNK: u64 = 1024 * 1024;
const MAX_CHUNK: u64 = 16 * 1024 * 1024;
const MAX_ATTEMPTS: u32 = 5;

/// Everything that is forwarded to servers. Cookies are deliberately not part of this.
#[derive(Clone)]
pub struct NetOptions {
    pub referer: Option<String>,
    pub origin: Option<String>,
    pub user_agent: String,
    pub connections: usize,
    pub cancel: Arc<AtomicBool>,
}

impl NetOptions {
    pub fn new(referer: Option<String>, origin: Option<String>, user_agent: Option<String>, connections: usize) -> Self {
        let user_agent = user_agent
            .filter(|value| !value.trim().is_empty() && value.len() <= 512 && !value.chars().any(char::is_control))
            .unwrap_or_else(|| DEFAULT_USER_AGENT.to_owned());
        Self {
            referer,
            origin,
            user_agent,
            connections: connections.clamp(1, MAX_CONNECTIONS),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    /// The server answered with an HTTP error status.
    Status {
        code: u16,
        url: String,
    },
    /// DNS, TLS, connection, timeout or read failure.
    Transport(String),
    Io(String),
    Cancelled,
    /// The server ignored or mishandled a Range request.
    RangeUnsupported,
    Incomplete {
        expected: u64,
        got: u64,
    },
    Invalid(String),
}

impl HttpError {
    /// Worth retrying? Permanent rejections are not.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Status { code, .. } => matches!(code, 408 | 425 | 429 | 500 | 502 | 503 | 504),
            Self::Transport(_) | Self::Io(_) | Self::Incomplete { .. } => true,
            _ => false,
        }
    }

    /// 429/503: the server is asking us to slow down.
    fn is_throttle(&self) -> bool {
        matches!(
            self,
            Self::Status {
                code: 429 | 503,
                ..
            }
        )
    }
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Status { code, url } => {
                let host = redact_url(url);
                match code {
                    401 | 403 => write!(
                        f,
                        "The server rejected the request (HTTP {code}) for {host}. The link may have expired, or the site may require the page's Referer or a signed-in session."
                    ),
                    404 | 410 => write!(
                        f,
                        "The media link is no longer available (HTTP {code}) for {host}. It has probably expired — reload the video page and try again."
                    ),
                    416 => write!(f, "The server rejected the byte range (HTTP 416) for {host}."),
                    429 => write!(f, "The server is rate-limiting requests (HTTP 429) for {host}."),
                    _ => write!(f, "The server returned HTTP {code} for {host}."),
                }
            }
            Self::Transport(text) => write!(f, "Network error: {text}"),
            Self::Io(text) => write!(f, "File error: {text}"),
            Self::Cancelled => write!(f, "The download was cancelled."),
            Self::RangeUnsupported => write!(f, "The server does not support byte ranges for this file."),
            Self::Incomplete { expected, got } => write!(
                f,
                "The download ended early ({got} of {expected} bytes). The connection was interrupted."
            ),
            Self::Invalid(text) => write!(f, "{text}"),
        }
    }
}

impl From<std::io::Error> for HttpError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// `host/path` without the query string or fragment, so signed tokens never reach a message.
pub fn redact_url(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(parsed) => {
            let host = parsed.host_str().unwrap_or("?");
            let path = parsed.path();
            let shown: String = if path.chars().count() > 40 {
                format!("{}…", path.chars().take(40).collect::<String>())
            } else {
                path.to_owned()
            };
            if parsed.query().is_some() {
                format!("{host}{shown}?…")
            } else {
                format!("{host}{shown}")
            }
        }
        Err(_) => "the server".to_owned(),
    }
}

pub fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(if cfg!(test) { 3 } else { 30 }))
        .timeout_write(Duration::from_secs(30))
        .redirects(10)
        .build()
}

fn build_request(agent: &ureq::Agent, url: &str, opts: &NetOptions) -> ureq::Request {
    let mut request = agent
        .get(url)
        .set("User-Agent", &opts.user_agent)
        .set("Accept", "*/*")
        .set("Accept-Language", "en-US,en;q=0.9");
    if let Some(referer) = opts.referer.as_deref().filter(|value| !value.is_empty()) {
        request = request.set("Referer", referer);
    }
    if let Some(origin) = opts.origin.as_deref().filter(|value| !value.is_empty()) {
        request = request.set("Origin", origin);
    }
    request
}

fn send(request: ureq::Request, url: &str) -> Result<ureq::Response, HttpError> {
    match request.call() {
        Ok(response) => Ok(response),
        Err(ureq::Error::Status(code, _)) => Err(HttpError::Status {
            code,
            url: url.to_owned(),
        }),
        Err(ureq::Error::Transport(error)) => Err(HttpError::Transport(describe_transport(&error))),
    }
}

fn describe_transport(error: &ureq::Transport) -> String {
    // The Display text of ureq errors can include the URL; strip any query string from it.
    let text = error.to_string();
    match text.split_once('?') {
        Some((before, _)) => format!("{before}?… ({:?})", error.kind()),
        None => text,
    }
}

/// What a bounded probe learned about a URL.
#[allow(dead_code)] // `status` and `content_disposition_name` are used by diagnostics and the Phase 2 picker
#[derive(Debug, Clone)]
pub struct Probe {
    pub status: u16,
    pub content_type: Option<String>,
    /// Total size of the whole resource when known.
    pub total: Option<u64>,
    /// True only when the server answered the range request with a valid `206`.
    pub accepts_ranges: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub content_disposition_name: Option<String>,
    /// The first bytes of the body (at most the requested sniff length).
    pub first_bytes: Vec<u8>,
}

/// One bounded request: `Range: bytes=0-(sniff_len-1)`. At most `sniff_len` bytes are read even if
/// the server ignores the range and starts sending the whole file.
pub fn probe(
    agent: &ureq::Agent,
    url: &str,
    opts: &NetOptions,
    sniff_len: usize,
) -> Result<Probe, HttpError> {
    let request = build_request(agent, url, opts)
        .set("Range", &format!("bytes=0-{}", sniff_len.saturating_sub(1)));
    let response = send(request, url)?;
    let status = response.status();
    let header = |name: &str| response.header(name).map(str::to_owned);
    let content_type = header("Content-Type").map(|value| {
        value
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
    });
    let mut total = None;
    let mut accepts_ranges = false;
    if status == 206 {
        if let Some((_, _, size)) = header("Content-Range")
            .as_deref()
            .and_then(parse_content_range)
        {
            accepts_ranges = true;
            total = size;
        }
    } else {
        total = header("Content-Length").and_then(|value| value.trim().parse().ok());
    }
    let probe_meta = (
        header("ETag"),
        header("Last-Modified"),
        header("Content-Disposition")
            .as_deref()
            .and_then(disposition_file_name),
    );
    let mut first_bytes = Vec::with_capacity(sniff_len);
    let _ = response
        .into_reader()
        .take(sniff_len as u64)
        .read_to_end(&mut first_bytes);
    Ok(Probe {
        status,
        content_type,
        total,
        accepts_ranges,
        etag: probe_meta.0,
        last_modified: probe_meta.1,
        content_disposition_name: probe_meta.2,
        first_bytes,
    })
}

/// `bytes 0-99/1234`, `bytes 0-99/*` → (start, end, total)
pub fn parse_content_range(value: &str) -> Option<(u64, u64, Option<u64>)> {
    let rest = value.trim().strip_prefix("bytes")?.trim();
    let (range, total) = rest.split_once('/')?;
    let (start, end) = range.trim().split_once('-')?;
    let total = total.trim();
    Some((
        start.trim().parse().ok()?,
        end.trim().parse().ok()?,
        if total == "*" {
            None
        } else {
            total.parse().ok()
        },
    ))
}

fn disposition_file_name(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    if let Some(index) = lower.find("filename*=") {
        let rest = &value[index + "filename*=".len()..];
        let rest = rest.split(';').next()?.trim();
        let encoded = rest.rsplit("''").next()?;
        let decoded = percent_decode(encoded);
        if !decoded.is_empty() {
            return Some(decoded);
        }
    }
    let index = lower.find("filename=")?;
    let rest = value[index + "filename=".len()..].split(';').next()?.trim();
    let name = rest.trim_matches('"').trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 3 <= bytes.len() {
            let value = std::str::from_utf8(&bytes[index + 1..index + 3])
                .ok()
                .and_then(|hex| u8::from_str_radix(hex, 16).ok());
            if let Some(value) = value {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Download a small text resource (manifests). Refuses anything larger than `max_bytes`.
pub fn fetch_text(
    agent: &ureq::Agent,
    url: &str,
    opts: &NetOptions,
    max_bytes: u64,
) -> Result<String, HttpError> {
    let bytes = fetch_bytes(agent, url, opts, None, max_bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Download a bounded resource (manifest, key, one media segment), optionally a byte range of it.
pub fn fetch_bytes(
    agent: &ureq::Agent,
    url: &str,
    opts: &NetOptions,
    range: Option<(u64, u64)>,
    max_bytes: u64,
) -> Result<Vec<u8>, HttpError> {
    let mut request = build_request(agent, url, opts);
    if let Some((start, length)) = range {
        request = request.set(
            "Range",
            &format!("bytes={}-{}", start, start + length.saturating_sub(1)),
        );
    }
    let response = send(request, url)?;
    if let Some((start, length)) = range {
        // A server that ignores the range sends the whole resource; refuse instead of mis-slicing.
        let ok = response.status() == 206
            && response
                .header("Content-Range")
                .and_then(parse_content_range)
                .is_some_and(|(from, _, _)| from == start);
        if !ok {
            let _ = length;
            return Err(HttpError::RangeUnsupported);
        }
    }
    let mut body = Vec::new();
    response
        .into_reader()
        .take(max_bytes + 1)
        .read_to_end(&mut body)
        .map_err(|error| HttpError::Transport(error.to_string()))?;
    if body.len() as u64 > max_bytes {
        return Err(HttpError::Invalid(format!(
            "The response from {} is larger than expected ({max_bytes} bytes limit).",
            redact_url(url)
        )));
    }
    Ok(body)
}

#[derive(Debug, Clone, Copy)]
pub struct FileProgress {
    pub done: u64,
    pub total: Option<u64>,
    pub bytes_per_second: f64,
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(unix)]
fn write_at(file: &File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, buf, offset)
}

#[cfg(windows)]
fn write_at(file: &File, mut buf: &[u8], mut offset: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        let written = std::os::windows::fs::FileExt::seek_write(file, buf, offset)?;
        if written == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "could not write the file",
            ));
        }
        buf = &buf[written..];
        offset += written as u64;
    }
    Ok(())
}

fn sleep_checked(opts: &NetOptions, duration: Duration) {
    let end = Instant::now() + duration;
    while Instant::now() < end && !opts.is_cancelled() {
        thread::sleep(Duration::from_millis(50));
    }
}

/// Shorter in unit tests so retry paths run quickly.
const BACKOFF_BASE_MS: u64 = if cfg!(test) { 10 } else { 400 };

fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(BACKOFF_BASE_MS * 2u64.pow(attempt.min(5)))
}

/// Resume identity: if any of this changes, the partial file belongs to a different resource.
fn identity(total: Option<u64>, probe: &Probe) -> String {
    format!(
        "v1|{}|{}|{}",
        total.map_or_else(|| "?".to_owned(), |value| value.to_string()),
        probe.etag.as_deref().unwrap_or("-"),
        probe.last_modified.as_deref().unwrap_or("-")
    )
}

struct StateFile {
    identity: String,
    chunk_size: u64,
    done: Vec<usize>,
}

fn read_state(path: &Path) -> Option<StateFile> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    let identity = lines.next()?.to_owned();
    let chunk_size = lines.next()?.parse().ok()?;
    let done = lines
        .filter_map(|line| line.strip_prefix('c')?.parse().ok())
        .collect();
    Some(StateFile {
        identity,
        chunk_size,
        done,
    })
}

fn write_state_header(path: &Path, identity: &str, chunk_size: u64) -> std::io::Result<File> {
    let mut file = File::create(path)?;
    writeln!(file, "{identity}")?;
    writeln!(file, "{chunk_size}")?;
    file.flush()?;
    Ok(file)
}

/// Downloads `url` to `dest`. Intermediate data lives in `workspace`; `dest` only appears (by
/// rename) after the size has been validated. Keeps the partial data when it fails so the next
/// attempt can resume.
pub fn download_file(
    agent: &ureq::Agent,
    url: &str,
    opts: &NetOptions,
    workspace: &Path,
    dest: &Path,
    known: &Probe,
    progress: &dyn Fn(FileProgress),
) -> Result<u64, HttpError> {
    std::fs::create_dir_all(workspace)?;
    let part_path = workspace.join("download.part");
    let state_path = workspace.join("download.state");
    let total = known.total;
    let ranges_ok = known.accepts_ranges && total.is_some_and(|value| value > 0);

    let result = match total {
        Some(total) if ranges_ok && opts.connections > 1 && total >= MIN_CHUNK * 2 => {
            match download_parallel(
                agent,
                url,
                opts,
                &part_path,
                &state_path,
                known,
                total,
                progress,
            ) {
                Err(HttpError::RangeUnsupported) => {
                    // The server turned out not to honour ranges: start over sequentially.
                    let _ = std::fs::remove_file(&part_path);
                    let _ = std::fs::remove_file(&state_path);
                    let mut fallback = known.clone();
                    fallback.accepts_ranges = false;
                    download_sequential(
                        agent,
                        url,
                        opts,
                        &part_path,
                        &state_path,
                        &fallback,
                        progress,
                    )
                }
                other => other,
            }
        }
        _ => download_sequential(agent, url, opts, &part_path, &state_path, known, progress),
    };
    let written = result?;

    // Validate the final size, then publish atomically.
    let on_disk = std::fs::metadata(&part_path)?.len();
    if let Some(expected) = total {
        if on_disk != expected {
            return Err(HttpError::Incomplete {
                expected,
                got: on_disk,
            });
        }
    }
    if on_disk == 0 {
        return Err(HttpError::Invalid(
            "The server sent an empty file.".to_owned(),
        ));
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::rename(&part_path, dest).is_err() {
        std::fs::copy(&part_path, dest)?;
        std::fs::remove_file(&part_path)?;
    }
    let _ = std::fs::remove_file(&state_path);
    Ok(written.max(on_disk))
}

struct Meter {
    started: Instant,
    start_done: u64,
}

impl Meter {
    fn speed(&self, done: u64) -> f64 {
        let seconds = self.started.elapsed().as_secs_f64().max(0.001);
        done.saturating_sub(self.start_done) as f64 / seconds
    }
}

#[allow(clippy::too_many_arguments)]
fn download_parallel(
    agent: &ureq::Agent,
    url: &str,
    opts: &NetOptions,
    part_path: &Path,
    state_path: &Path,
    known: &Probe,
    total: u64,
    progress: &dyn Fn(FileProgress),
) -> Result<u64, HttpError> {
    let connections = opts.connections.clamp(2, MAX_CONNECTIONS);
    let chunk_size = (total / (connections as u64 * 4)).clamp(MIN_CHUNK, MAX_CHUNK);
    let chunk_count = total.div_ceil(chunk_size) as usize;
    let identity = identity(Some(total), known);

    // Resume only when the saved state describes this exact resource and chunk layout.
    let mut done = vec![false; chunk_count];
    let resumable = read_state(state_path)
        .filter(|state| state.identity == identity && state.chunk_size == chunk_size)
        .filter(|_| part_path.is_file());
    let state_file = match resumable {
        Some(state) => {
            for index in state.done {
                if index < chunk_count {
                    done[index] = true;
                }
            }
            OpenOptions::new().append(true).open(state_path)?
        }
        None => {
            let _ = std::fs::remove_file(part_path);
            write_state_header(state_path, &identity, chunk_size)?
        }
    };
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(part_path)?;
    file.set_len(total)?;

    let chunk_len = |index: usize| -> u64 {
        let start = index as u64 * chunk_size;
        (total - start).min(chunk_size)
    };
    let pending: Vec<usize> = (0..chunk_count).filter(|&index| !done[index]).collect();
    let already: u64 = (0..chunk_count)
        .filter(|&index| done[index])
        .map(chunk_len)
        .sum();

    let downloaded = AtomicU64::new(already);
    let next = AtomicUsize::new(0);
    let active_limit = AtomicUsize::new(connections);
    let finished = AtomicUsize::new(0);
    let abort = AtomicBool::new(false);
    let first_error: Mutex<Option<HttpError>> = Mutex::new(None);
    let state_file = Mutex::new(state_file);
    let meter = Meter {
        started: Instant::now(),
        start_done: already,
    };
    let workers = connections.min(pending.len().max(1));

    thread::scope(|scope| {
        for worker in 0..workers {
            let (
                pending,
                downloaded,
                next,
                active_limit,
                finished,
                abort,
                first_error,
                state_file,
                file,
            ) = (
                &pending,
                &downloaded,
                &next,
                &active_limit,
                &finished,
                &abort,
                &first_error,
                &state_file,
                &file,
            );
            scope.spawn(move || {
                loop {
                    if abort.load(Ordering::Relaxed) || opts.is_cancelled() {
                        break;
                    }
                    // Politeness: when the server asks us to slow down, surplus workers retire.
                    if worker >= active_limit.load(Ordering::Relaxed) {
                        break;
                    }
                    let slot = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&index) = pending.get(slot) else {
                        break;
                    };
                    let start = index as u64 * chunk_size;
                    let length = chunk_len(index);
                    match fetch_chunk(
                        agent,
                        url,
                        opts,
                        file,
                        start,
                        length,
                        downloaded,
                        active_limit,
                        abort,
                    ) {
                        Ok(()) => {
                            if let Ok(mut state) = state_file.lock() {
                                let _ = writeln!(state, "c{index}");
                                let _ = state.flush();
                            }
                        }
                        Err(error) => {
                            if let Ok(mut slot) = first_error.lock() {
                                if slot.is_none() || matches!(error, HttpError::RangeUnsupported) {
                                    *slot = Some(error);
                                }
                            }
                            abort.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                }
                finished.fetch_add(1, Ordering::Relaxed);
            });
        }
        while finished.load(Ordering::Relaxed) < workers {
            thread::sleep(Duration::from_millis(200));
            let current = downloaded.load(Ordering::Relaxed);
            progress(FileProgress {
                done: current,
                total: Some(total),
                bytes_per_second: meter.speed(current),
            });
        }
    });

    if let Some(error) = first_error.into_inner().ok().flatten() {
        return Err(error);
    }
    if opts.is_cancelled() {
        return Err(HttpError::Cancelled);
    }
    let _ = file.sync_all();
    let finished_bytes = downloaded.load(Ordering::Relaxed);
    progress(FileProgress {
        done: finished_bytes,
        total: Some(total),
        bytes_per_second: meter.speed(finished_bytes),
    });
    Ok(finished_bytes)
}

#[allow(clippy::too_many_arguments)]
fn fetch_chunk(
    agent: &ureq::Agent,
    url: &str,
    opts: &NetOptions,
    file: &File,
    start: u64,
    length: u64,
    downloaded: &AtomicU64,
    active_limit: &AtomicUsize,
    abort: &AtomicBool,
) -> Result<(), HttpError> {
    let end = start + length - 1;
    let mut attempt = 0;
    loop {
        let mut added = 0u64;
        let outcome = (|| -> Result<(), HttpError> {
            let request =
                build_request(agent, url, opts).set("Range", &format!("bytes={start}-{end}"));
            let response = send(request, url)?;
            let valid = response.status() == 206
                && response
                    .header("Content-Range")
                    .and_then(parse_content_range)
                    .is_some_and(|(from, to, _)| from == start && to == end);
            if !valid {
                return Err(if response.status() == 200 || response.status() == 206 {
                    HttpError::RangeUnsupported
                } else {
                    HttpError::Status {
                        code: response.status(),
                        url: url.to_owned(),
                    }
                });
            }
            let mut reader = response.into_reader();
            let mut buffer = vec![0u8; 64 * 1024];
            let mut offset = start;
            while offset <= end {
                if opts.is_cancelled() || abort.load(Ordering::Relaxed) {
                    return Err(HttpError::Cancelled);
                }
                let want = ((end - offset + 1) as usize).min(buffer.len());
                let read = reader
                    .read(&mut buffer[..want])
                    .map_err(|error| HttpError::Transport(error.to_string()))?;
                if read == 0 {
                    return Err(HttpError::Incomplete {
                        expected: length,
                        got: offset - start,
                    });
                }
                write_at(file, &buffer[..read], offset)?;
                offset += read as u64;
                added += read as u64;
                downloaded.fetch_add(read as u64, Ordering::Relaxed);
            }
            Ok(())
        })();
        match outcome {
            Ok(()) => return Ok(()),
            Err(HttpError::Cancelled) => return Err(HttpError::Cancelled),
            Err(error) => {
                downloaded.fetch_sub(added, Ordering::Relaxed);
                attempt += 1;
                if !error.is_transient() || attempt >= MAX_ATTEMPTS {
                    return Err(error);
                }
                if error.is_throttle() {
                    // Never overwhelm a server that is pushing back.
                    let current = active_limit.load(Ordering::Relaxed);
                    if current > 1 {
                        active_limit.store(current - 1, Ordering::Relaxed);
                    }
                }
                sleep_checked(opts, backoff(attempt));
            }
        }
    }
}

fn download_sequential(
    agent: &ureq::Agent,
    url: &str,
    opts: &NetOptions,
    part_path: &Path,
    state_path: &Path,
    known: &Probe,
    progress: &dyn Fn(FileProgress),
) -> Result<u64, HttpError> {
    let ranges_ok = known.accepts_ranges && known.total.is_some();
    let identity = identity(known.total, known);

    // Resume from the partial file only when the server supports ranges and it is the same resource.
    let mut offset = 0u64;
    if ranges_ok {
        let same = read_state(state_path)
            .is_some_and(|state| state.identity == identity && state.chunk_size == 0);
        if same {
            offset = std::fs::metadata(part_path)
                .map(|meta| meta.len())
                .unwrap_or(0);
            if known.total.is_some_and(|total| offset > total) {
                offset = 0;
            }
        }
    }
    if offset == 0 {
        let _ = std::fs::remove_file(part_path);
    }
    if ranges_ok {
        write_state_header(state_path, &identity, 0)?;
    }
    let meter_start = offset;
    let started = Instant::now();
    let mut attempt = 0;
    loop {
        match sequential_pass(
            agent,
            url,
            opts,
            part_path,
            known,
            &mut offset,
            ranges_ok,
            progress,
            started,
            meter_start,
        ) {
            Ok(()) => return Ok(offset),
            Err(HttpError::Cancelled) => return Err(HttpError::Cancelled),
            Err(error) => {
                attempt += 1;
                if !error.is_transient() || attempt >= MAX_ATTEMPTS {
                    return Err(error);
                }
                if !ranges_ok {
                    // Nothing to resume from: begin again.
                    offset = 0;
                    let _ = std::fs::remove_file(part_path);
                }
                sleep_checked(opts, backoff(attempt));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sequential_pass(
    agent: &ureq::Agent,
    url: &str,
    opts: &NetOptions,
    part_path: &Path,
    known: &Probe,
    offset: &mut u64,
    ranges_ok: bool,
    progress: &dyn Fn(FileProgress),
    started: Instant,
    meter_start: u64,
) -> Result<(), HttpError> {
    let mut request = build_request(agent, url, opts);
    if *offset > 0 {
        request = request.set("Range", &format!("bytes={}-", *offset));
    }
    let response = send(request, url)?;
    let status = response.status();
    if *offset > 0 {
        let valid = status == 206
            && response
                .header("Content-Range")
                .and_then(parse_content_range)
                .is_some_and(|(from, _, _)| from == *offset);
        if !valid {
            // Cannot continue where we stopped: restart from the beginning.
            *offset = 0;
            let _ = std::fs::remove_file(part_path);
            return Err(HttpError::Transport(
                "the server did not continue the partial download".to_owned(),
            ));
        }
    }
    let expected_total = known.total.or_else(|| {
        response
            .header("Content-Length")
            .and_then(|value| value.trim().parse::<u64>().ok())
            .map(|length| length + *offset)
    });
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(part_path)?;
    let mut reader = response.into_reader();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut last_report = Instant::now();
    loop {
        if opts.is_cancelled() {
            return Err(HttpError::Cancelled);
        }
        let read = reader
            .read(&mut buffer)
            .map_err(|error| HttpError::Transport(error.to_string()))?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])?;
        *offset += read as u64;
        if last_report.elapsed() >= Duration::from_millis(250) {
            last_report = Instant::now();
            let seconds = started.elapsed().as_secs_f64().max(0.001);
            progress(FileProgress {
                done: *offset,
                total: expected_total,
                bytes_per_second: offset.saturating_sub(meter_start) as f64 / seconds,
            });
        }
    }
    file.flush()?;
    let _ = file.sync_all();
    if let Some(expected) = expected_total {
        if *offset != expected {
            return Err(HttpError::Incomplete {
                expected,
                got: *offset,
            });
        }
    }
    let seconds = started.elapsed().as_secs_f64().max(0.001);
    progress(FileProgress {
        done: *offset,
        total: expected_total,
        bytes_per_second: offset.saturating_sub(meter_start) as f64 / seconds,
    });
    let _ = ranges_ok;
    Ok(())
}
