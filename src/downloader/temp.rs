use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

pub(super) static TEMP_RUN_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Creates a private per-download workspace under `<output>/.temp/`.
/// A unique child folder prevents concurrent downloads from sharing partial files.
pub(super) fn create_download_temp_dir(output_folder: &str) -> std::io::Result<PathBuf> {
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
pub(super) fn cleanup_if_empty(run_dir: &Path) -> bool {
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
pub(super) fn remove_empty_temp_parent(run_dir: &Path) {
    if let Some(parent) = run_dir.parent() {
        let is_empty = std::fs::read_dir(parent)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        if is_empty {
            let _ = std::fs::remove_dir(parent);
        }
    }
}
