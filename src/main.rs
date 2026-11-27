#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

#[derive(Clone)]
struct DownloadRecord {
    title: String,
    detail: String,
}

struct DownloadApp {
    url: String,
    output_folder: String,
    format: DownloadFormat,
    quality: String,
    playlist: bool,
    downloading: bool,
    status: String,
    records: Vec<DownloadRecord>,
    completion_tx: Sender<String>,
    completion_rx: Receiver<String>,
    screenshot_path: Option<PathBuf>,
    frame_count: u32,
    screenshot_requested: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DownloadFormat {
    Video,
    Audio,
}

impl DownloadApp {
    fn new(screenshot_path: Option<PathBuf>) -> Self {
        let (completion_tx, completion_rx) = mpsc::channel();
        let downloads = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
            .join("Downloads");

        Self {
            url: String::new(),
            output_folder: downloads.to_string_lossy().into_owned(),
            format: DownloadFormat::Video,
            quality: "Best available".to_owned(),
            playlist: false,
            downloading: false,
            status: "Paste a video link to get started.".to_owned(),
            records: Vec::new(),
            completion_tx,
            completion_rx,
            screenshot_path,
            frame_count: 0,
            screenshot_requested: false,
        }
    }

    fn start_download(&mut self) {
        let url = self.url.trim().to_owned();
        if url.is_empty() {
            self.status = "Enter a video link first.".to_owned();
            return;
        }
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            self.status = "That link should start with http:// or https://.".to_owned();
            return;
        }
        if self.downloading {
            return;
        }

        let mut args = vec![url.clone()];
        if !self.playlist {
            args.push("--no-playlist".to_owned());
        }
        match self.format {
            DownloadFormat::Video => {
                let format = match self.quality.as_str() {
                    "1080p max" => {
                        "bv*[ext=mp4][height<=1080]+ba[ext=m4a]/b[ext=mp4][height<=1080][acodec!=none]"
                    }
                    "720p max" => {
                        "bv*[ext=mp4][height<=720]+ba[ext=m4a]/b[ext=mp4][height<=720][acodec!=none]"
                    }
                    _ => "bv*[ext=mp4]+ba[ext=m4a]/b[ext=mp4][acodec!=none]",
                };
                args.extend(["-f".to_owned(), format.to_owned()]);
                args.extend(["--merge-output-format".to_owned(), "mp4".to_owned()]);
            }
            DownloadFormat::Audio => {
                args.extend([
                    "-x".to_owned(),
                    "--audio-format".to_owned(),
                    "mp3".to_owned(),
                    "--no-keep-video".to_owned(),
                ]);
            }
        }
        args.extend([
            "-o".to_owned(),
            format!(
                "{}/%(title)s.%(ext)s",
                self.output_folder.trim_end_matches(['\\', '/'])
            ),
        ]);

        let sender = self.completion_tx.clone();
        self.downloading = true;
        self.status = "Preparing downloader… (first use may install yt-dlp)".to_owned();
        self.records.insert(
            0,
            DownloadRecord {
                title: url.clone(),
                detail: "Preparing download".to_owned(),
            },
        );
        thread::spawn(move || {
            let result = run_downloader(&args);
            let _ = sender.send(result);
        });
    }

    fn draw_header(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("◉")
                    .size(23.0)
                    .color(egui::Color32::from_rgb(255, 91, 87)),
            );
            ui.label(
                egui::RichText::new("YTDownloader")
                    .size(19.0)
                    .strong()
                    .color(egui::Color32::WHITE),
            );
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new("VIDEO DOWNLOADER")
                    .size(10.0)
                    .color(egui::Color32::from_rgb(136, 146, 164)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new("READY")
                        .size(10.0)
                        .strong()
                        .color(egui::Color32::from_rgb(112, 220, 174)),
                );
                ui.label(egui::RichText::new("●").color(egui::Color32::from_rgb(112, 220, 174)));
            });
        });
    }

    fn draw_content(&mut self, ui: &mut egui::Ui) {
        ui.add_space(25.0);
        ui.label(
            egui::RichText::new("Save something to watch later")
                .size(26.0)
                .strong()
                .color(egui::Color32::from_rgb(245, 247, 252)),
        );
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new("Paste a video link, choose a format, and save it to your device.")
                .size(13.0)
                .color(egui::Color32::from_rgb(154, 164, 182)),
        );
        ui.add_space(22.0);

        card(ui, |ui| {
            section_title(ui, "VIDEO LINK", "Add a link to begin");
            ui.add_space(11.0);
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 112.0).max(120.0);
                ui.add_sized(
                    [width, 44.0],
                    egui::TextEdit::singleline(&mut self.url)
                        .hint_text("https://www.youtube.com/watch?v=...")
                        .desired_width(width),
                );
                ui.add_space(8.0);
                let button = egui::Button::new(egui::RichText::new("Paste").strong())
                    .fill(egui::Color32::from_rgb(46, 56, 73));
                if ui.add_sized([88.0, 44.0], button).clicked() {
                    if let Ok(mut clipboard) = arboard::Clipboard::new() {
                        if let Ok(text) = clipboard.get_text() {
                            self.url = text;
                        }
                    }
                }
            });
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(
                    "Supports individual videos and, when enabled below, playlists.",
                )
                .size(11.0)
                .color(egui::Color32::from_rgb(128, 140, 160)),
            );
        });

        ui.add_space(14.0);
        card(ui, |ui| {
            section_title(ui, "DOWNLOAD OPTIONS", "Choose how to save it");
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("FORMAT")
                        .size(10.0)
                        .strong()
                        .color(egui::Color32::from_rgb(144, 156, 176)),
                );
                ui.add_space(10.0);
                egui::ComboBox::from_id_salt("download-format")
                    .selected_text(match self.format {
                        DownloadFormat::Video => "Video · MP4",
                        DownloadFormat::Audio => "Audio · MP3",
                    })
                    .width(155.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.format, DownloadFormat::Video, "Video · MP4");
                        ui.selectable_value(&mut self.format, DownloadFormat::Audio, "Audio · MP3");
                    });
                if self.format == DownloadFormat::Video {
                    ui.add_space(18.0);
                    ui.label(
                        egui::RichText::new("QUALITY")
                            .size(10.0)
                            .strong()
                            .color(egui::Color32::from_rgb(144, 156, 176)),
                    );
                    ui.add_space(10.0);
                    egui::ComboBox::from_id_salt("download-quality")
                        .selected_text(&self.quality)
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.quality,
                                "Best available".to_owned(),
                                "Best available",
                            );
                            ui.selectable_value(
                                &mut self.quality,
                                "1080p max".to_owned(),
                                "Up to 1080p",
                            );
                            ui.selectable_value(
                                &mut self.quality,
                                "720p max".to_owned(),
                                "Up to 720p",
                            );
                        });
                }
            });
            ui.add_space(10.0);
            ui.checkbox(
                &mut self.playlist,
                "Download the full playlist when the link contains one",
            );
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("SAVE TO")
                    .size(10.0)
                    .strong()
                    .color(egui::Color32::from_rgb(144, 156, 176)),
            );
            ui.add_space(7.0);
            ui.add_sized(
                [ui.available_width(), 35.0],
                egui::TextEdit::singleline(&mut self.output_folder),
            );
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let download = egui::Button::new(
                    egui::RichText::new(if self.downloading {
                        "Downloading…"
                    } else {
                        "↓   Download"
                    })
                    .size(14.0)
                    .strong(),
                )
                .fill(egui::Color32::from_rgb(235, 69, 82));
                if ui.add_enabled(!self.downloading, download).clicked() {
                    self.start_download();
                }
                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new(&self.status)
                        .size(11.0)
                        .color(egui::Color32::from_rgb(158, 170, 190)),
                );
            });
        });

        ui.add_space(17.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("DOWNLOADS")
                    .size(11.0)
                    .strong()
                    .color(egui::Color32::from_rgb(185, 194, 209)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!("{} items", self.records.len()))
                        .size(10.0)
                        .color(egui::Color32::from_rgb(124, 137, 158)),
                );
            });
        });
        ui.add_space(8.0);
        card(ui, |ui| {
            if self.records.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("↓")
                            .size(20.0)
                            .color(egui::Color32::from_rgb(115, 129, 152)),
                    );
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("Your downloads will appear here")
                                .size(12.0)
                                .strong()
                                .color(egui::Color32::from_rgb(202, 210, 223)),
                        );
                        ui.label(
                            egui::RichText::new("Nothing downloaded yet")
                                .size(10.0)
                                .color(egui::Color32::from_rgb(125, 139, 160)),
                        );
                    });
                });
            } else {
                for record in self.records.iter().take(4) {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("●").color(egui::Color32::from_rgb(112, 220, 174)),
                        );
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new(&record.title)
                                    .size(11.0)
                                    .color(egui::Color32::from_rgb(217, 224, 235)),
                            );
                            ui.label(
                                egui::RichText::new(&record.detail)
                                    .size(10.0)
                                    .color(egui::Color32::from_rgb(128, 141, 160)),
                            );
                        });
                    });
                }
            }
        });
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Downloads are handled locally by yt-dlp.")
                    .size(10.0)
                    .color(egui::Color32::from_rgb(113, 127, 149)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new("YTDOWNLOADER")
                        .size(9.0)
                        .strong()
                        .color(egui::Color32::from_rgb(113, 127, 149)),
                );
            });
        });
    }

    fn finish_screenshot(&mut self, ctx: &egui::Context) {
        if let Some(path) = self.screenshot_path.as_ref() {
            if let Some(parent) = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
            {
                if let Err(error) = std::fs::create_dir_all(parent) {
                    eprintln!("Could not create screenshot folder: {error}");
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
            }
            let image = ctx.input(|input| {
                input.raw.events.iter().find_map(|event| match event {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(image) = image {
                let size = image.size;
                let pixels: Vec<u8> = image
                    .pixels
                    .iter()
                    .flat_map(|pixel| pixel.to_array())
                    .collect();
                let saved = image::RgbaImage::from_raw(size[0] as u32, size[1] as u32, pixels)
                    .ok_or_else(|| "Screenshot pixel data had an unexpected size".to_owned())
                    .and_then(|buffer| buffer.save(path).map_err(|error| error.to_string()));
                if let Err(error) = saved {
                    eprintln!("Could not save screenshot: {error}");
                } else {
                    println!("Saved screenshot to {}", path.display());
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

impl eframe::App for DownloadApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(message) = self.completion_rx.try_recv() {
            self.downloading = false;
            self.status = message.clone();
            if let Some(record) = self.records.first_mut() {
                record.detail = message;
            }
        }

        if self.screenshot_path.is_some() {
            self.frame_count += 1;
            if self.frame_count >= 120 && !self.screenshot_requested {
                self.screenshot_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            ctx.request_repaint_after(Duration::from_millis(16));
            self.finish_screenshot(ctx);
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(15, 19, 27))
                    .inner_margin(egui::Margin::same(26)),
            )
            .show(ctx, |ui| {
                self.draw_header(ui);
                ui.add_space(15.0);
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| self.draw_content(ui));
            });
    }
}

fn bundled_bin_dir() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let beside_exe = exe_dir.join("bin");
    if beside_exe.is_dir() {
        return Some(beside_exe);
    }
    let beside_working_dir = std::env::current_dir().ok()?.join("bin");
    beside_working_dir.is_dir().then_some(beside_working_dir)
}

fn bundled_tool(bin_dir: &Path, name: &str) -> Option<PathBuf> {
    let exe = bin_dir.join(format!("{name}.exe"));
    if exe.is_file() { return Some(exe); }
    let no_ext = bin_dir.join(name);
    no_ext.is_file().then_some(no_ext)
}

fn add_bundled_environment(command: &mut Command, bin_dir: Option<&Path>) {
    if let Some(bin_dir) = bin_dir {
        let old_path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![bin_dir.to_path_buf()];
        paths.extend(std::env::split_paths(&old_path));
        if let Ok(path) = std::env::join_paths(paths) {
            command.env("PATH", path);
        }
    }
}

fn deno_available(bin_dir: Option<&Path>) -> bool {
    if let Some(dir) = bin_dir {
        if bundled_tool(dir, "deno").is_some() { return true; }
    }
    let mut command = Command::new("deno");
    add_bundled_environment(&mut command, bin_dir);
    command.arg("--version").output().is_ok_and(|output| output.status.success())
}

fn configure_ytdlp_command(command: &mut Command, args: &[String], bin_dir: Option<&Path>) {
    add_bundled_environment(command, bin_dir);
    command.args(args);
    if let Some(bin_dir) = bin_dir {
        if bundled_tool(bin_dir, "ffmpeg").is_some() {
            command.arg("--ffmpeg-location").arg(bin_dir);
        }
        if let Some(deno) = bundled_tool(bin_dir, "deno") {
            command.arg("--js-runtimes").arg(format!("deno:{}", deno.display()));
        } else {
            // This activates Deno when it is installed elsewhere on PATH.
            command.arg("--js-runtimes").arg("deno");
        }
    } else {
        command.arg("--js-runtimes").arg("deno");
    }
}

fn run_downloader(args: &[String]) -> String {
    let is_audio = args.iter().any(|arg| arg == "-x");
    let has_video_format = args.iter().any(|arg| arg == "-f");
    let bin_dir = bundled_bin_dir();
    let is_youtube = args.first().is_some_and(|url| url.contains("youtube.com") || url.contains("youtu.be"));
    if is_youtube && !deno_available(bin_dir.as_deref()) {
        return "YouTube now requires a JavaScript runtime for extraction. Add deno.exe to the app's bin folder (next to YTDownloader.exe), or install Deno and add it to PATH, then restart YTDownloader.".to_owned();
    }
    let ffmpeg_bundled = bin_dir.as_deref().and_then(|dir| bundled_tool(dir, "ffmpeg")).is_some();
    let ffmpeg_on_path = Command::new("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success());
    let ffmpeg_available = ffmpeg_bundled || ffmpeg_on_path;

    if is_audio && !ffmpeg_available {
        return "MP3 conversion requires FFmpeg. Put ffmpeg.exe in the app's bin folder (next to YTDownloader.exe), or install FFmpeg and add it to PATH.".to_owned();
    }

    let use_muxed_fallback = has_video_format && !ffmpeg_available;
    let mut effective_args = args.to_vec();
    if use_muxed_fallback {
        if let Some(format_index) = effective_args.iter().position(|arg| arg == "-f") {
            let quality = effective_args.get(format_index + 1).cloned().unwrap_or_default();
            let height_limit = if quality.contains("height<=1080") { "[height<=1080]" }
                else if quality.contains("height<=720") { "[height<=720]" } else { "" };
            effective_args[format_index + 1] = format!("best[ext=mp4][vcodec!=none][acodec!=none]{height_limit}");
        }
        if let Some(merge_index) = effective_args.iter().position(|arg| arg == "--merge-output-format") {
            if merge_index + 1 < effective_args.len() { effective_args.drain(merge_index..=merge_index + 1); }
        }
    }

    if let Some(bin_dir) = bin_dir.as_deref() {
        if let Some(yt_dlp) = bundled_tool(bin_dir, "yt-dlp") {
            let mut command = Command::new(yt_dlp);
            configure_ytdlp_command(&mut command, &effective_args, Some(bin_dir));
            return match command.output() {
                Ok(output) => download_result_with_fallback(output, "bundled yt-dlp", use_muxed_fallback),
                Err(error) => format!("Could not start bundled yt-dlp: {error}"),
            };
        }
    }

    let mut command = Command::new("yt-dlp");
    configure_ytdlp_command(&mut command, &effective_args, bin_dir.as_deref());
    match command.output() {
        Ok(output) => return download_result_with_fallback(output, "yt-dlp", use_muxed_fallback),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return format!("Could not start yt-dlp: {error}"),
    }

    let mut python_without_module = Vec::new();
    for interpreter in ["py", "python", "python3"] {
        let mut check = Command::new(interpreter);
        add_bundled_environment(&mut check, bin_dir.as_deref());
        match check.args(["-c", "import yt_dlp"]).output() {
            Ok(output) if output.status.success() => {
                return run_python_downloader(interpreter, &effective_args, use_muxed_fallback, bin_dir.as_deref());
            }
            Ok(_) => python_without_module.push(interpreter),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return format!("Could not check Python downloader support: {error}"),
        }
    }

    let Some(interpreter) = python_without_module.first() else {
        return "YTDownloader could not find yt-dlp or Python. Place yt-dlp.exe in the app's bin folder, or install Python 3.".to_owned();
    };
    let mut installation = Command::new(interpreter);
    add_bundled_environment(&mut installation, bin_dir.as_deref());
    match installation.args(["-m", "pip", "install", "--user", "--upgrade", "yt-dlp"]).output() {
        Ok(output) if output.status.success() => run_python_downloader(interpreter, &effective_args, use_muxed_fallback, bin_dir.as_deref()),
        Ok(output) => format_process_error("Could not install yt-dlp automatically", &output),
        Err(error) => format!("Could not start Python's package installer: {error}"),
    }
}

fn run_python_downloader(interpreter: &str, args: &[String], use_muxed_fallback: bool, bin_dir: Option<&Path>) -> String {
    let mut command = Command::new(interpreter);
    add_bundled_environment(&mut command, bin_dir);
    command.args(["-m", "yt_dlp"]).args(args);
    if let Some(dir) = bin_dir {
        if bundled_tool(dir, "ffmpeg").is_some() { command.arg("--ffmpeg-location").arg(dir); }
        if let Some(deno) = bundled_tool(dir, "deno") {
            command.arg("--js-runtimes").arg(format!("deno:{}", deno.display()));
        } else { command.arg("--js-runtimes").arg("deno"); }
    } else { command.arg("--js-runtimes").arg("deno"); }
    match command.output() {
        Ok(output) => download_result_with_fallback(output, "yt-dlp", use_muxed_fallback),
        Err(error) => format!("Could not run yt-dlp with Python: {error}"),
    }
}

fn download_result_with_fallback(
    output: std::process::Output,
    program: &str,
    use_muxed_fallback: bool,
) -> String {
    if output.status.success() {
        if use_muxed_fallback {
            "Download finished as one MP4 containing audio and video. Install FFmpeg for higher-quality downloads.".to_owned()
        } else {
            "Download finished successfully.".to_owned()
        }
    } else {
        format_process_error(
            &format!("{program} stopped with {}", output.status),
            &output,
        )
    }
}

fn format_process_error(prefix: &str, output: &std::process::Output) -> String {
    let detail = if output.stderr.is_empty() {
        String::from_utf8_lossy(&output.stdout)
    } else {
        String::from_utf8_lossy(&output.stderr)
    };
    let detail = detail
        .lines()
        .filter(|line| !line.trim().is_empty())
        .rev()
        .take(3)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" | ");
    if detail.is_empty() {
        format!("{prefix}. Check the link, format, or required tools and try again.")
    } else {
        let detail = detail.chars().take(360).collect::<String>();
        format!("{prefix}: {detail}")
    }
}

fn section_title(ui: &mut egui::Ui, label: &str, description: &str) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(label)
                .size(10.0)
                .strong()
                .color(egui::Color32::from_rgb(238, 83, 94)),
        );
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(description)
                .size(10.0)
                .color(egui::Color32::from_rgb(129, 143, 164)),
        );
    });
}

fn card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(25, 31, 43))
        .stroke(egui::Stroke::new(
            1.0_f32,
            egui::Color32::from_rgb(39, 47, 62),
        ))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(17))
        .show(ui, add_contents);
}

fn main() -> eframe::Result<()> {
    let screenshot_path = std::env::args_os()
        .skip(1)
        .collect::<Vec<_>>()
        .windows(2)
        .find_map(|args| (args[0] == "--screenshot").then(|| PathBuf::from(&args[1])));
    let screenshot_mode = screenshot_path.is_some();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([760.0, 790.0])
        .with_min_inner_size([580.0, 620.0])
        .with_title("YTDownloader");

    if screenshot_mode {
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
            let mut style = (*creation_context.egui_ctx.style()).clone();
            style.visuals = egui::Visuals::dark();
            style.visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(35, 43, 58);
            style.visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(47, 57, 75);
            style.visuals.widgets.active.bg_fill = egui::Color32::from_rgb(52, 65, 85);
            style.visuals.selection.bg_fill = egui::Color32::from_rgb(235, 69, 82);
            creation_context.egui_ctx.set_style(style);
            Ok(Box::new(DownloadApp::new(screenshot_path)))
        }),
    )
}
