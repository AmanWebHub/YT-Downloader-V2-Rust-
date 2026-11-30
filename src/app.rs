//! Application state and the eframe update loop. Drawing lives in `ui/`, yt-dlp work in `downloader`.

use crate::downloader::{self, CookieBrowser, DownloadFormat, Message, Quality, Request};
use crate::local_server::{self, Incoming, Settings, SharedSettings};
use crate::screenshot::ScreenshotMode;
use crate::tray::{self, Tray};
use crate::ui;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Success,
    Error,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RecordState {
    Running,
    Done,
    Failed,
}

pub struct DownloadRecord {
    pub title: String,
    pub detail: String,
    pub state: RecordState,
}

pub struct DownloadApp {
    pub url: String,
    pub output_folder: String,
    /// False while `output_folder` is the default for the chosen format (Downloads\Video or
    /// Downloads\Music); it then follows the format automatically.
    pub folder_is_custom: bool,
    pub browsing: bool,
    pub format: DownloadFormat,
    pub quality: Quality,
    pub cookies: CookieBrowser,
    pub cookies_file: String,
    pub playlist: bool,
    pub auto_start_from_browser: bool,
    pub keep_in_tray: bool,
    pub extension_listening: bool,
    pub downloading: bool,
    pub status: String,
    pub tone: Tone,
    pub progress: Option<f32>,
    pub records: Vec<DownloadRecord>,
    sender: Sender<Message>,
    receiver: Receiver<Message>,
    incoming: Receiver<Incoming>,
    shared_settings: SharedSettings,
    downloads_dir: PathBuf,
    folder_format: DownloadFormat,
    browse_sender: Sender<Option<PathBuf>>,
    browse_receiver: Receiver<Option<PathBuf>>,
    screenshot: Option<ScreenshotMode>,
    tray: Option<Tray>,
    rehide_after_download: bool,
}

impl DownloadApp {
    pub fn new(cc: &eframe::CreationContext<'_>, screenshot_path: Option<PathBuf>) -> Self {
        let (sender, receiver) = mpsc::channel();
        let (link_sender, incoming) = mpsc::channel();
        let downloads = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
            .join("Downloads");
        let (browse_sender, browse_receiver) = mpsc::channel();
        let default_video_folder = default_folder(&downloads, DownloadFormat::Video);
        let default_audio_folder = default_folder(&downloads, DownloadFormat::Audio);
        let output_folder = default_video_folder.clone();
        let shared_settings: SharedSettings = Arc::new(Mutex::new(Settings {
            format: DownloadFormat::Video,
            quality: Quality::Best,
            folder: output_folder.clone(),
            folder_is_custom: false,
            default_video_folder,
            default_audio_folder,
        }));
        // No tray and no extension port in screenshot mode.
        let tray = if screenshot_path.is_none() { tray::create(cc) } else { None };
        let tray_state = tray.as_ref().map(|tray| tray.state.clone());
        let focus_state = tray_state.clone();
        let focus_ctx = cc.egui_ctx.clone();
        let extension_listening = screenshot_path.is_none()
            && local_server::start(
                link_sender,
                cc.egui_ctx.clone(),
                shared_settings.clone(),
                move || {
                    if let Some(state) = &tray_state {
                        state.wake_if_hidden();
                    }
                },
                move || match &focus_state {
                    Some(state) => state.open(&focus_ctx),
                    None => {
                        focus_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        focus_ctx.request_repaint();
                    }
                },
            )
            .is_ok();

        Self {
            url: String::new(),
            output_folder,
            folder_is_custom: false,
            browsing: false,
            format: DownloadFormat::Video,
            quality: Quality::Best,
            cookies: CookieBrowser::Off,
            cookies_file: String::new(),
            playlist: false,
            auto_start_from_browser: true,
            keep_in_tray: true,
            extension_listening,
            downloading: false,
            status: "Paste a video link to get started.".to_owned(),
            tone: Tone::Info,
            progress: None,
            records: Vec::new(),
            sender,
            receiver,
            incoming,
            shared_settings,
            downloads_dir: downloads,
            folder_format: DownloadFormat::Video,
            browse_sender,
            browse_receiver,
            screenshot: screenshot_path.map(ScreenshotMode::new),
            tray,
            rehide_after_download: false,
        }
    }

    /// Lets the extension popup show what is currently selected.
    fn sync_settings(&self) {
        let current = Settings {
            format: self.format,
            quality: self.quality,
            folder: self.output_folder.clone(),
            folder_is_custom: self.folder_is_custom,
            default_video_folder: self.default_folder(DownloadFormat::Video),
            default_audio_folder: self.default_folder(DownloadFormat::Audio),
        };
        if let Ok(mut shared) = self.shared_settings.lock() {
            if *shared != current {
                *shared = current;
            }
        }
    }

    pub fn default_folder(&self, format: DownloadFormat) -> String {
        default_folder(&self.downloads_dir, format)
    }

    pub fn use_default_folder(&mut self) {
        self.output_folder = self.default_folder(self.format);
        self.folder_is_custom = false;
    }

    /// Opens the system folder picker on its own thread (the window stays responsive).
    pub fn browse_for_folder(&mut self, ctx: &egui::Context) {
        if self.browsing {
            return;
        }
        self.browsing = true;
        let mut start = PathBuf::from(&self.output_folder);
        while !start.is_dir() {
            if !start.pop() {
                break;
            }
        }
        let sender = self.browse_sender.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new().set_title("Choose the download folder");
            if start.is_dir() {
                dialog = dialog.set_directory(start);
            }
            let _ = sender.send(dialog.pick_folder());
            ctx.request_repaint();
        });
    }

    pub fn tray_available(&self) -> bool {
        self.tray.is_some()
    }

    /// Really exit (the close button may only hide the window to the tray).
    pub fn quit(&mut self, ctx: &egui::Context) {
        if let Some(tray) = &self.tray {
            tray.state.begin_quit();
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn hide_to_tray(&mut self) {
        if let Some(tray) = &self.tray {
            tray.state.hide();
        }
        self.rehide_after_download = false;
    }

    fn set_status(&mut self, tone: Tone, text: impl Into<String>) {
        self.tone = tone;
        self.status = text.into();
    }

    pub fn start_download(&mut self, ctx: &egui::Context) {
        let url = self.url.trim().to_owned();
        if url.is_empty() {
            self.set_status(Tone::Error, "Enter a video link first.");
            return;
        }
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            self.set_status(Tone::Error, "That link should start with http:// or https://.");
            return;
        }
        if self.cookies == CookieBrowser::File {
            let path = self.cookies_file.trim().trim_matches('"');
            if !Path::new(path).is_file() {
                self.set_status(
                    Tone::Error,
                    "Cookies file not found. Paste the full path to your cookies.txt.",
                );
                return;
            }
        }
        if self.downloading {
            return;
        }

        let request = Request {
            url: url.clone(),
            playlist: self.playlist,
            format: self.format,
            quality: self.quality,
            cookies: self.cookies,
            cookies_file: self.cookies_file.clone(),
            output_folder: self.output_folder.clone(),
        };

        self.downloading = true;
        self.progress = None;
        self.set_status(Tone::Info, "Starting download…");
        self.records.insert(
            0,
            DownloadRecord {
                title: url,
                detail: "Starting…".to_owned(),
                state: RecordState::Running,
            },
        );
        downloader::spawn(request, self.sender.clone(), ctx.clone());
    }

    fn poll_messages(&mut self, ctx: &egui::Context) {
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::Progress { text, fraction } => {
                    if fraction.is_some() {
                        self.progress = fraction;
                    }
                    if let Some(record) = self.records.first_mut() {
                        record.detail = text.clone();
                    }
                    self.set_status(Tone::Info, text);
                }
                Message::Done { ok, text } => {
                    self.downloading = false;
                    self.progress = None;
                    if let Some(record) = self.records.first_mut() {
                        record.detail = text.clone();
                        record.state = if ok { RecordState::Done } else { RecordState::Failed };
                    }
                    self.set_status(if ok { Tone::Success } else { Tone::Error }, text);
                    if self.rehide_after_download {
                        self.hide_to_tray();
                    }
                }
            }
        }

        while let Ok(picked) = self.browse_receiver.try_recv() {
            self.browsing = false;
            if let Some(path) = picked {
                self.output_folder = path.to_string_lossy().into_owned();
                self.folder_is_custom = true;
            }
        }

        // Links sent by the browser extension.
        while let Ok(incoming) = self.incoming.try_recv() {
            self.url = incoming.url;
            // Format and quality chosen in the extension popup stay as the app's current choices.
            if let Some(format) = incoming.format {
                self.format = format;
            }
            if let Some(quality) = incoming.quality {
                self.quality = quality;
            }
            // A folder chosen in the extension is for that one download. Remember what the app had,
            // so the app goes back to it (or to the default) as soon as the download has started.
            let previous_folder = (self.output_folder.clone(), self.folder_is_custom);
            let folder_chosen = incoming.folder.is_some();
            if let Some(folder) = incoming.folder {
                let is_default = same_path(&folder, &self.default_folder(DownloadFormat::Video))
                    || same_path(&folder, &self.default_folder(DownloadFormat::Audio));
                self.output_folder = folder;
                self.folder_is_custom = !is_default;
                self.folder_format = self.format;
            }
            if self.auto_start_from_browser && !self.downloading {
                self.start_download(ctx);
                if folder_chosen && self.downloading {
                    let (folder, was_custom) = previous_folder;
                    self.folder_is_custom = was_custom;
                    self.output_folder = if was_custom {
                        folder
                    } else {
                        self.default_folder(self.format)
                    };
                }
            } else if self.downloading {
                self.set_status(
                    Tone::Info,
                    "Link received from the browser. Press Download when the current one finishes.",
                );
            } else {
                self.set_status(Tone::Info, "Link received from the browser. Press Download to start.");
            }
        }
    }
}

impl eframe::App for DownloadApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let tray_state = self.tray.as_ref().map(|tray| tray.state.clone());
        if let Some(state) = &tray_state {
            // The window came back (minimised) because a browser link arrived: hide it
            // again once that download is finished, unless the user opens it meanwhile.
            if state.take_woke() {
                self.rehide_after_download = true;
            }
            if ctx.input(|input| input.viewport().focused == Some(true)) {
                self.rehide_after_download = false;
            }
            if state.is_quitting() {
                // Keep asking until the window has really closed.
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                ctx.request_repaint();
            } else if self.keep_in_tray
                && ctx.input(|input| input.viewport().close_requested())
            {
                // The close button hides the window to the tray; Quit exits for real.
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.hide_to_tray();
            }
        }

        self.poll_messages(ctx);

        if self.downloading {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        if let Some(screenshot) = self.screenshot.as_mut() {
            screenshot.tick(ctx);
        }

        // Switching MP4 <-> MP3 switches the default folder too (unless a custom one is set).
        if self.format != self.folder_format {
            self.folder_format = self.format;
            if !self.folder_is_custom {
                self.output_folder = self.default_folder(self.format);
            }
        }
        self.sync_settings();
        ui::draw(self, ctx);
    }
}

/// Downloads\Video for video, Downloads\Music for audio.
fn default_folder(downloads: &Path, format: DownloadFormat) -> String {
    let name = match format {
        DownloadFormat::Video => "Video",
        DownloadFormat::Audio => "Music",
    };
    downloads.join(name).to_string_lossy().into_owned()
}

/// Compares two folder paths ignoring case, slash direction and a trailing slash.
fn same_path(a: &str, b: &str) -> bool {
    fn normal(path: &str) -> String {
        path.replace('/', "\\").trim_end_matches('\\').to_lowercase()
    }
    normal(a) == normal(b)
}
