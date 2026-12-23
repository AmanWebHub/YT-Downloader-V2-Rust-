//! Running yt-dlp: options, argument building, process handling and temporary files.

mod args;
mod job;
mod options;
mod probe;
mod process;
mod temp;
mod tools;
mod urls;
#[cfg(test)]
mod tests;

pub use job::spawn;
pub use options::{CookieBrowser, DownloadFormat, Quality};
pub use urls::is_single_youtube_video_url;

pub struct Request {
    pub url: String,
    pub playlist: bool,
    pub format: DownloadFormat,
    pub quality: Quality,
    pub cookies: CookieBrowser,
    pub cookies_file: String,
    pub output_folder: String,
    pub referer: Option<String>,
    pub origin: Option<String>,
    /// True when the browser extension supplied a direct media/manifest URL.
    /// Such URLs may provide MPEG-TS or another non-MP4 format.
    pub media_url: bool,
    /// Browser-detected stream type for extension-supplied media URLs.
    pub media_kind: Option<String>,
    /// Page/video title supplied by the extension (og:title, page title or player title).
    /// Only used to name downloads of external media URLs, never YouTube downloads.
    pub title: Option<String>,
}

pub enum Message {
    Progress { text: String, fraction: Option<f32> },
    Done {
        ok: bool,
        text: String,
        output_folder: Option<String>,
    },
}
