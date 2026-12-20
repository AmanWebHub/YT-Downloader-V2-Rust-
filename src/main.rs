// A GUI app: never open a console window (also in debug builds started by double-click).
#![windows_subsystem = "windows"]

mod app;
mod downloader;
mod filename;
mod icon;
mod local_server;
mod screenshot;
mod theme;
mod tray;
mod ui;

use app::DownloadApp;
use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    // `--screenshot <path>` renders one frame to a PNG and exits (used for UI checks).
    let screenshot_path = std::env::args_os()
        .skip(1)
        .collect::<Vec<_>>()
        .windows(2)
        .find_map(|args| (args[0] == "--screenshot").then(|| PathBuf::from(&args[1])));

    // Already running (for example hidden in the tray)? Bring that window forward and exit.
    if screenshot_path.is_none() && local_server::focus_running_instance() {
        return Ok(());
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([760.0, 790.0])
        .with_min_inner_size([580.0, 620.0])
        .with_title("YTDownloader")
        .with_icon(egui::IconData {
            rgba: icon::rgba(64),
            width: 64,
            height: 64,
        });

    if screenshot_path.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "YTDownloader",
        options,
        Box::new(move |creation_context| {
            theme::apply(&creation_context.egui_ctx);
            Ok(Box::new(DownloadApp::new(creation_context, screenshot_path)))
        }),
    )
}
