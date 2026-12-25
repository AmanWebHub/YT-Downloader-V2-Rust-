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
use std::time::{Duration, Instant};

// Give the extension a short moment to finish resolving a player source. If several
// link events arrive together, the newest one wins instead of starting the first one.
const EXTENSION_AUTO_START_DELAY: Duration = Duration::from_millis(850);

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
    /// URL awaiting the user's choice when it contains both a video and playlist ID.
    playlist_prompt: Option<String>,
    /// Folder of the most recently completed download, used by the Open Folder action.
    pub last_completed_folder: Option<String>,
    /// Restore the app's previous folder after a one-off folder selected in the extension.
    pending_extension_folder_restore: Option<(String, bool)>,
    pending_extension_referer: Option<String>,
    pending_extension_origin: Option<String>,
    pending_extension_user_agent: Option<String>,
    pending_extension_media_url: Option<String>,
    pending_extension_media_kind: Option<String>,
    pending_extension_title: Option<String>,
    pending_extension_auto_start: Option<Instant>,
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
            playlist_prompt: None,
            last_completed_folder: None,
            pending_extension_folder_restore: None,
            pending_extension_referer: None,
            pending_extension_origin: None,
            pending_extension_user_agent: None,
            pending_extension_media_url: None,
            pending_extension_media_kind: None,
            pending_extension_title: None,
            pending_extension_auto_start: None,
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
        // A manual Download click takes precedence over a waiting browser auto-start.
        self.pending_extension_auto_start = None;
        let url = self.url.trim().to_owned();
        if self.playlist && is_video_with_playlist(&url) {
            self.playlist_prompt = Some(url);
            return;
        }
        // A URL that is itself a playlist is unambiguous, so download it as a playlist
        // even if the optional video+playlist behavior is disabled.
        let playlist = self.playlist || is_pure_playlist_url(&url);
        self.start_download_mode(ctx, playlist);
    }

    /// Called by the playlist-choice dialog. The selected mode is attached to this one request;
    /// the user's checkbox preference is not changed.
    pub fn choose_playlist_mode(&mut self, ctx: &egui::Context, download_playlist: bool) {
        let Some(url) = self.playlist_prompt.take() else {
            return;
        };
        self.url = url;
        self.start_download_mode(ctx, download_playlist);
        self.restore_extension_folder_if_started();
    }

    pub fn cancel_playlist_prompt(&mut self) {
        self.playlist_prompt = None;
        if let Some((folder, was_custom)) = self.pending_extension_folder_restore.take() {
            self.folder_is_custom = was_custom;
            self.output_folder = if was_custom {
                folder
            } else {
                self.default_folder(self.format)
            };
        }
    }

    pub fn playlist_prompt_url(&self) -> Option<&str> {
        self.playlist_prompt.as_deref()
    }

    fn start_download_mode(&mut self, ctx: &egui::Context, playlist: bool) {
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
        // A plain single-video YouTube link is never a playlist, even with "download playlists"
        // on; otherwise yt-dlp would put it in a playlist folder named `NA`.
        let playlist = playlist && !crate::downloader::is_single_youtube_video_url(&url);

        let is_extension_media_url = self
            .pending_extension_media_url
            .take()
            .is_some_and(|pending_url| pending_url == url);
        let request = Request {
            url: url.clone(),
            playlist,
            format: self.format,
            quality: self.quality,
            cookies: self.cookies,
            cookies_file: self.cookies_file.clone(),
            output_folder: self.output_folder.clone(),
            referer: self.pending_extension_referer.take(),
            origin: self.pending_extension_origin.take(),
            user_agent: self.pending_extension_user_agent.take(),
            media_url: is_extension_media_url,
            media_kind: self.pending_extension_media_kind.take(),
            // Only consulted for extension media URLs; always consumed so it cannot leak
            // into a later manual download.
            title: self.pending_extension_title.take(),
            connections: crate::downloader::configured_connections(),
        };

        self.downloading = true;
        self.progress = None;
        self.last_completed_folder = None;
        self.set_status(Tone::Info, if playlist { "Starting playlist download…" } else { "Starting download…" });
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

    fn restore_extension_folder_if_started(&mut self) {
        // Keep the one-off folder while a playlist-choice dialog is pending. Otherwise restore
        // the app's previous folder after the request has been started or rejected by validation.
        if self.downloading || self.playlist_prompt.is_none() {
            if let Some((folder, was_custom)) = self.pending_extension_folder_restore.take() {
                self.folder_is_custom = was_custom;
                self.output_folder = if was_custom {
                    folder
                } else {
                    self.default_folder(self.format)
                };
            }
        }
    }

    pub fn open_last_completed_folder(&self) {
        let Some(folder) = self.last_completed_folder.as_deref() else {
            return;
        };
        #[cfg(target_os = "windows")]
        let result = std::process::Command::new("explorer.exe").arg(folder).spawn();
        #[cfg(target_os = "macos")]
        let result = std::process::Command::new("open").arg(folder).spawn();
        #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
        let result = std::process::Command::new("xdg-open").arg(folder).spawn();
        if let Err(error) = result {
            eprintln!("Could not open download folder: {error}");
        }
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
                Message::Done { ok, text, output_folder } => {
                    self.downloading = false;
                    self.progress = None;
                    self.last_completed_folder = if ok { output_folder } else { None };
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
            self.pending_extension_media_url = incoming.media_url.then(|| incoming.url.clone());
            self.pending_extension_media_kind = incoming.media_kind;
            self.url = incoming.url;
            self.pending_extension_referer = incoming.referer;
            self.pending_extension_origin = incoming.origin;
            self.pending_extension_user_agent = incoming.user_agent;
            self.pending_extension_title = incoming.title;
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
                if folder_chosen && self.pending_extension_folder_restore.is_none() {
                    self.pending_extension_folder_restore = Some(previous_folder);
                }
                // Do not launch immediately. A short debounce lets the extension finish
                // resolving the current player's URL and coalesces rapid link messages.
                self.pending_extension_auto_start =
                    Some(Instant::now() + EXTENSION_AUTO_START_DELAY);
                self.set_status(Tone::Info, "Checking the latest browser link…");
            } else if self.downloading {
                self.pending_extension_auto_start = None;
                self.set_status(
                    Tone::Info,
                    "Link received from the browser. Press Download when the current one finishes.",
                );
            } else {
                self.pending_extension_auto_start = None;
                self.set_status(Tone::Info, "Link received from the browser. Press Download to start.");
            }
        }

        if !self.downloading
            && self.pending_extension_auto_start.is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.pending_extension_auto_start = None;
            self.start_download(ctx);
            self.restore_extension_folder_if_started();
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
        } else if self.pending_extension_auto_start.is_some() {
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

fn is_youtube_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("youtube.com/") || lower.contains("youtu.be/")
}

fn youtube_url_has_video_path(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    ["youtu.be/", "/shorts/", "/live/", "/embed/", "/v/"]
        .iter()
        .any(|marker| lower.contains(marker))
}

/// Detects a playlist-only YouTube URL. It is unambiguous and always downloads as a playlist.
fn is_pure_playlist_url(url: &str) -> bool {
    if !is_youtube_url(url) {
        return false;
    }
    let Some((_, query)) = url.split_once('?') else {
        return false;
    };
    let query = query.split('#').next().unwrap_or(query);
    let mut has_list = false;
    let mut has_video = false;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key.to_ascii_lowercase().as_str() {
            "list" if !value.is_empty() => has_list = true,
            "v" if !value.is_empty() => has_video = true,
            _ => {}
        }
    }
    has_list && !has_video && !youtube_url_has_video_path(url)
}

/// Detects YouTube-style URLs that identify both a specific video and a playlist.
fn is_video_with_playlist(url: &str) -> bool {
    if !is_youtube_url(url) {
        return false;
    }
    let Some((_, query)) = url.split_once('?') else {
        return false;
    };
    let query = query.split('#').next().unwrap_or(query);
    let mut has_list = false;
    let mut has_video = false;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key.to_ascii_lowercase().as_str() {
            "list" if !value.is_empty() => has_list = true,
            "v" if !value.is_empty() => has_video = true,
            _ => {}
        }
    }
    if youtube_url_has_video_path(url) {
        has_video = true;
    }
    has_list && has_video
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

#[cfg(test)]
mod playlist_url_tests {
    use super::{is_pure_playlist_url, is_video_with_playlist};

    #[test]
    fn detects_youtube_video_with_playlist_parameter() {
        assert!(is_video_with_playlist(
            "https://www.youtube.com/watch?v=abc123&list=PL123"
        ));
    }

    #[test]
    fn detects_short_video_with_playlist_parameter() {
        assert!(is_video_with_playlist("https://youtu.be/abc123?list=PL123"));
        assert!(is_video_with_playlist(
            "https://www.youtube.com/shorts/abc123?list=PL123"
        ));
    }

    #[test]
    fn pure_playlist_is_detected_without_ambiguity() {
        let url = "https://www.youtube.com/playlist?list=PL123";
        assert!(is_pure_playlist_url(url));
        assert!(!is_video_with_playlist(url));
    }

    #[test]
    fn ordinary_video_does_not_require_ambiguity_dialog() {
        assert!(!is_video_with_playlist("https://www.youtube.com/watch?v=abc123"));
    }
}
