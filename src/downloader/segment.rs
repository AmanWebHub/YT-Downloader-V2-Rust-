//! Downloads the segments of one HLS/DASH track into a single file inside the workspace.
//!
//! Segments are fetched in parallel, retried individually, and each is stored under its own
//! file name so an interrupted run can resume. AES-128 segments are decrypted only with a key the
//! server provides through ordinary authorised access.

use super::http::{fetch_bytes, redact_url, HttpError, NetOptions};
use super::manifest::{KeyInfo, SegmentPlan, SegmentRef, StreamError};
use super::sniff::{classify, MediaKind};
use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;

const MAX_SEGMENT_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ATTEMPTS: u32 = 5;

pub struct SegmentProgress {
    pub done: usize,
    pub total: usize,
}

/// Downloads every segment of `plan` and concatenates them (init segment first) into `out`.
/// Returns the size of `out`.
pub fn download_track(
    agent: &ureq::Agent,
    opts: &NetOptions,
    plan: &SegmentPlan,
    workspace: &Path,
    out: &Path,
    progress: &dyn Fn(SegmentProgress),
) -> Result<u64, StreamError> {
    let segment_dir = workspace.join("segments");
    std::fs::create_dir_all(&segment_dir)?;
    let total = plan.segments.len();
    let keys: Mutex<HashMap<String, [u8; 16]>> = Mutex::new(HashMap::new());

    // The init segment is small; fetch it first and keep it in the workspace.
    let init_path = segment_dir.join("init.bin");
    if let Some(init) = &plan.init {
        if !init_path.is_file() {
            let data = fetch_segment(agent, opts, init, &keys, true)?;
            write_atomic(&init_path, &data)?;
        }
    }

    let next = AtomicUsize::new(0);
    let done_count = AtomicUsize::new(0);
    let abort = AtomicBool::new(false);
    let first_error: Mutex<Option<StreamError>> = Mutex::new(None);
    let finished = AtomicUsize::new(0);
    let workers = opts.connections.clamp(1, 16).min(total.max(1));

    // Segments already complete from an earlier run are not fetched again.
    let is_done = |index: usize| segment_dir.join(format!("seg-{index:06}.bin")).is_file();
    for index in 0..total {
        if is_done(index) {
            done_count.fetch_add(1, Ordering::Relaxed);
        }
    }

    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    if abort.load(Ordering::Relaxed) || opts.is_cancelled() {
                        break;
                    }
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= total {
                        break;
                    }
                    let path = segment_dir.join(format!("seg-{index:06}.bin"));
                    if path.is_file() {
                        continue;
                    }
                    let result = fetch_segment(agent, opts, &plan.segments[index], &keys, false)
                        .and_then(|data| write_atomic(&path, &data).map_err(StreamError::from));
                    match result {
                        Ok(()) => {
                            done_count.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(error) => {
                            if let Ok(mut slot) = first_error.lock() {
                                slot.get_or_insert(error);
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
            progress(SegmentProgress {
                done: done_count.load(Ordering::Relaxed),
                total,
            });
        }
    });

    if let Some(error) = first_error.into_inner().ok().flatten() {
        return Err(error);
    }
    if opts.is_cancelled() {
        return Err(StreamError::Cancelled);
    }
    progress(SegmentProgress { done: total, total });

    // Concatenate to a temporary file, then rename: `out` is never a half-written file.
    let building = out.with_extension("building");
    let mut file = std::fs::File::create(&building)?;
    let mut written = 0u64;
    let mut copy = |path: &Path| -> Result<(), StreamError> {
        let data = std::fs::read(path)?;
        file.write_all(&data)?;
        written += data.len() as u64;
        Ok(())
    };
    if plan.init.is_some() {
        copy(&init_path)?;
    }
    for index in 0..total {
        copy(&segment_dir.join(format!("seg-{index:06}.bin")))?;
    }
    file.flush()?;
    let _ = file.sync_all();
    drop(file);
    std::fs::rename(&building, out)?;
    // Keep the segment directory until the caller confirms FFmpeg muxing succeeded.
    // This preserves useful evidence and allows a failed mux to be diagnosed/retried.
    Ok(written)
}

fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let part = path.with_extension("part");
    std::fs::write(&part, data)?;
    std::fs::rename(&part, path)
}

fn fetch_segment(
    agent: &ureq::Agent,
    opts: &NetOptions,
    segment: &SegmentRef,
    keys: &Mutex<HashMap<String, [u8; 16]>>,
    is_init: bool,
) -> Result<Vec<u8>, StreamError> {
    let mut attempt = 0;
    loop {
        match fetch_once(agent, opts, segment, keys, is_init) {
            Ok(data) => return Ok(data),
            Err(StreamError::Network(HttpError::Cancelled)) | Err(StreamError::Cancelled) => {
                return Err(StreamError::Cancelled)
            }
            Err(StreamError::Network(error))
                if error.is_transient() && attempt + 1 < MAX_ATTEMPTS =>
            {
                attempt += 1;
                let wait =
                    Duration::from_millis(if cfg!(test) { 10 } else { 400 } * 2u64.pow(attempt));
                let end = std::time::Instant::now() + wait;
                while std::time::Instant::now() < end && !opts.is_cancelled() {
                    thread::sleep(Duration::from_millis(50));
                }
            }
            Err(error) => return Err(error),
        }
    }
}

fn fetch_once(
    agent: &ureq::Agent,
    opts: &NetOptions,
    segment: &SegmentRef,
    keys: &Mutex<HashMap<String, [u8; 16]>>,
    is_init: bool,
) -> Result<Vec<u8>, StreamError> {
    let mut data = fetch_bytes(agent, &segment.url, opts, segment.range, MAX_SEGMENT_BYTES)?;
    if data.is_empty() {
        return Err(StreamError::Invalid(format!(
            "a segment from {} was empty",
            redact_url(&segment.url)
        )));
    }
    // An expired link or a block page often arrives as HTML with a 200 status.
    let head = &data[..data.len().min(64)];
    let first = head.iter().find(|byte| !byte.is_ascii_whitespace()).copied();
    let response_kind = classify(&data, None);
    if first == Some(b'<') || matches!(response_kind, MediaKind::Html | MediaKind::Json) {
        return Err(StreamError::Network(HttpError::Invalid(format!(
            "A segment from {} returned a web/error payload instead of media ({}). The stream link may have expired or the server may require additional session context.",
            redact_url(&segment.url), response_kind.label()
        ))));
    }
    if let (Some(info), false) = (&segment.key, is_init) {
        let key = load_key(agent, opts, info, keys)?;
        let iv = info.iv.unwrap_or_else(|| {
            let mut iv = [0u8; 16];
            iv[8..].copy_from_slice(&segment.sequence.to_be_bytes());
            iv
        });
        let decrypted = Aes128CbcDec::new(&key.into(), &iv.into())
            .decrypt_padded_mut::<Pkcs7>(&mut data)
            .map_err(|_| {
                StreamError::Invalid(
                    "A segment could not be decrypted (wrong key or corrupt data).".to_owned(),
                )
            })?
            .len();
        data.truncate(decrypted);
    }
    Ok(data)
}

fn load_key(
    agent: &ureq::Agent,
    opts: &NetOptions,
    info: &Arc<KeyInfo>,
    keys: &Mutex<HashMap<String, [u8; 16]>>,
) -> Result<[u8; 16], StreamError> {
    if let Some(key) = keys.lock().ok().and_then(|map| map.get(&info.uri).copied()) {
        return Ok(key);
    }
    let bytes = fetch_bytes(agent, &info.uri, opts, None, 4096)?;
    let key: [u8; 16] = bytes.as_slice().try_into().map_err(|_| {
        StreamError::Invalid(format!(
            "The key server ({}) did not return a 16-byte AES key. It may require a login, or the key link has expired.",
            redact_url(&info.uri)
        ))
    })?;
    if let Ok(mut map) = keys.lock() {
        map.insert(info.uri.clone(), key);
    }
    Ok(key)
}
