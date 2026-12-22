

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DownloadFormat {
    Video,
    Audio,
}

impl DownloadFormat {
    /// The name used by the browser extension.
    pub fn key(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "video" => Some(Self::Video),
            "audio" => Some(Self::Audio),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Audio => "Audio · MP3",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Best,
    Up1080,
    Up720,
}

impl Quality {
    pub const ALL: [Quality; 3] = [Quality::Best, Quality::Up1080, Quality::Up720];

    /// The name used by the browser extension.
    pub fn key(self) -> &'static str {
        match self {
            Self::Best => "best",
            Self::Up1080 => "1080",
            Self::Up720 => "720",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "best" => Some(Self::Best),
            "1080" => Some(Self::Up1080),
            "720" => Some(Self::Up720),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Best => "Best available",
            Self::Up1080 => "Up to 1080p",
            Self::Up720 => "Up to 720p",
        }
    }

    pub(super) fn selector(self) -> &'static str {
        match self {
            Self::Best => "bv*[ext=mp4]+ba[ext=m4a]/b[ext=mp4][acodec!=none]",
            Self::Up1080 => {
                "bv*[ext=mp4][height<=1080]+ba[ext=m4a]/b[ext=mp4][height<=1080][acodec!=none]"
            }
            Self::Up720 => {
                "bv*[ext=mp4][height<=720]+ba[ext=m4a]/b[ext=mp4][height<=720][acodec!=none]"
            }
        }
    }

    /// External media URLs can expose MPEG-TS/HLS formats rather than MP4/M4A.
    /// Keep the user's resolution ceiling while allowing yt-dlp to choose the
    /// actual container and codecs advertised by the manifest.
    pub(super) fn external_media_selector(self) -> &'static str {
        match self {
            Self::Best => "bv*+ba/b",
            Self::Up1080 => "bv*[height<=1080]+ba/b[height<=1080]",
            Self::Up720 => "bv*[height<=720]+ba/b[height<=720]",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CookieBrowser {
    Off,
    Firefox,
    Chrome,
    Edge,
    Brave,
    File,
}

impl CookieBrowser {
    pub const ALL: [CookieBrowser; 6] = [
        CookieBrowser::Off,
        CookieBrowser::Firefox,
        CookieBrowser::Chrome,
        CookieBrowser::Edge,
        CookieBrowser::Brave,
        CookieBrowser::File,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "None",
            Self::Firefox => "Firefox",
            Self::Chrome => "Chrome",
            Self::Edge => "Edge",
            Self::Brave => "Brave",
            Self::File => "Cookies file",
        }
    }

    /// The name yt-dlp expects after `--cookies-from-browser`.
    pub(super) fn arg(self) -> Option<&'static str> {
        match self {
            Self::Off | Self::File => None,
            Self::Firefox => Some("firefox"),
            Self::Chrome => Some("chrome"),
            Self::Edge => Some("edge"),
            Self::Brave => Some("brave"),
        }
    }
}
