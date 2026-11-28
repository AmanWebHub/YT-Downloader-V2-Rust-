//! Application state and the eframe update loop. Drawing lives in `ui/`, yt-dlp work in `downloader`.

use crate::downloader::{self, CookieBrowser, DownloadFormat, Message, Quality, Request};
use crate::local_server;
use crate::screenshot::ScreenshotMode;
use crate::ui;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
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
    pub format: DownloadFormat,
    pub quality: Quality,
    pub cookies: CookieBrowser,
    pub cookies_file: String,
    pub playlist: bool,
    pub auto_start_from_browser: bool,
    pub extension_listening: bool,
    pub downloading: bool,
    pub status: String,
    pub tone: Tone,
    pub progress: Option<f32>,
    pub records: Vec<DownloadRecord>,
    sender: Sender<Message>,
    receiver: Receiver<Message>,
    incoming: Receiver<String>,
    screenshot: Option<ScreenshotMode>,
}

impl DownloadApp {
    pub fn new(ctx: &egui::Context, screenshot_path: Option<PathBuf>) -> Self {
        let (sender, receiver) = mpsc::channel();
        let (link_sender, incoming) = mpsc::channel();
        // Don't open the extension port in screenshot mode.
        let extension_listening =
            screenshot_path.is_none() && local_server::start(link_sender, ctx.clone()).is_ok();
        let downloads = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
            .join("Downloads");

        Self {
            url: String::new(),
            output_folder: downloads.to_string_lossy().into_owned(),
            format: DownloadFormat::Video,
            quality: Quality::Best,
            cookies: CookieBrowser::Off,
            cookies_file: String::new(),
            playlist: false,
            auto_start_from_browser: true,
            extension_listening,
            downloading: false,
            status: "Paste a video link to get started.".to_owned(),
            tone: Tone::Info,
            progress: None,
            records: Vec::new(),
            sender,
            receiver,
            incoming,
            screenshot: screenshot_path.map(ScreenshotMode::new),
        }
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
                }
            }
        }

        // Links sent by the browser extension.
        while let Ok(link) = self.incoming.try_recv() {
            self.url = link;
            if self.auto_start_from_browser && !self.downloading {
                self.start_download(ctx);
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
        self.poll_messages(ctx);

        if self.downloading {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        if let Some(screenshot) = self.screenshot.as_mut() {
            screenshot.tick(ctx);
        }

        ui::draw(self, ctx);
    }
}
