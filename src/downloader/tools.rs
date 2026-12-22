use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

/// `bin` next to the exe first, then `bin` in the working directory (handy for `cargo run`).
pub(super) fn bundled_bin_dir() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let beside_exe = exe_dir.join("bin");
    if beside_exe.is_dir() {
        return Some(beside_exe);
    }
    let beside_working_dir = std::env::current_dir().ok()?.join("bin");
    beside_working_dir.is_dir().then_some(beside_working_dir)
}

pub(super) fn bundled_tool(bin_dir: &Path, name: &str) -> Option<PathBuf> {
    let exe = bin_dir.join(format!("{name}.exe"));
    if exe.is_file() {
        return Some(exe);
    }
    let no_ext = bin_dir.join(name);
    no_ext.is_file().then_some(no_ext)
}

pub(super) fn add_bin_to_path(command: &mut Command, bin_dir: &Path) {
    let old_path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![bin_dir.to_path_buf()];
    paths.extend(std::env::split_paths(&old_path));
    if let Ok(path) = std::env::join_paths(paths) {
        command.env("PATH", path);
    }
}

/// Like `Command::new`, but never flashes a console window on Windows.
pub(super) fn new_command<S: AsRef<std::ffi::OsStr>>(program: S) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}
