//! A tiny local web server so the browser extension can hand a link to the running app.
//!
//! Safety rules:
//! - it only listens on 127.0.0.1 (never reachable from other computers)
//! - the Host header must be 127.0.0.1/localhost (blocks DNS-rebinding tricks)
//! - settings and downloads are only accepted from our own extension (Origin check)
//! - only links to the sites in `ALLOWED_HOSTS` are accepted
//! - the options (format, quality, folder) are validated before they reach the app

use crate::downloader::{DownloadFormat, Quality};
use eframe::egui;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tiny_http::{Header, Method, Request, Response, Server};

pub const PORT: u16 = 47653;

/// Bumped when the extension needs something new from the app. The popup compares it with its own
/// number and tells the user when the running app is out of date.
const API_VERSION: u32 = 6;

/// Origins allowed to talk to the app. Add the Chrome Web Store ID here if you ever publish the extension.
const ALLOWED_ORIGINS: [&str; 1] = ["chrome-extension://aeafojgppecfanlbjiokfeecekcmddfb"];

/// Sites the extension may send (all supported by yt-dlp). Keep in sync with SUPPORTED_SITES in
/// extension/app.js. Subdomains such as www.facebook.com are allowed automatically.
const ALLOWED_HOSTS: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "facebook.com",
    "fb.watch",
    "instagram.com",
    "tiktok.com",
    "x.com",
    "twitter.com",
    "vimeo.com",
    "dailymotion.com",
    "reddit.com",
    "redd.it",
    "twitch.tv",
    "soundcloud.com",
    "bandcamp.com",
    "streamable.com",
    "rumble.com",
    "bilibili.com",
    "pinterest.com",
    "tumblr.com",
    "vk.com",
    "kick.com",
    "imgur.com",
    "bsky.app",
];

/// What the app currently has selected. The extension popup shows these as its defaults.
#[derive(Clone, PartialEq)]
pub struct Settings {
    pub format: DownloadFormat,
    pub quality: Quality,
    pub folder: String,
    /// False while the app uses its default folder for the chosen format.
    pub folder_is_custom: bool,
    pub default_video_folder: String,
    pub default_audio_folder: String,
}

pub type SharedSettings = Arc<Mutex<Settings>>;

/// A link from the extension, with the choices made in its popup (if any).
pub struct Incoming {
    pub url: String,
    pub format: Option<DownloadFormat>,
    pub quality: Option<Quality>,
    pub folder: Option<String>,
    pub referer: Option<String>,
    pub origin: Option<String>,
    pub user_agent: Option<String>,
    pub media_url: bool,
    /// Browser-detected stream type. This is important for opaque proxy URLs whose path
    /// does not contain an `.m3u8` or `.mpd` suffix.
    pub media_kind: Option<String>,
    /// Optional video/page title from the extension (API v6 stays compatible: older
    /// extensions simply never send it). Only used to name external media downloads.
    pub title: Option<String>,
}

/// A folder chosen in the Windows folder window, with the video it was chosen for. The popup closes
/// when that window opens, so the choice is kept here for a minute and shown again when the popup is
/// reopened on the same video (never for another video).
type PendingPick = Arc<Mutex<Option<(String, String, Instant)>>>;
const PICK_LIFETIME: Duration = Duration::from_secs(60);

struct State {
    pending_pick: PendingPick,
    picking: Arc<AtomicBool>,
    sender: Sender<Incoming>,
    ctx: egui::Context,
    settings: SharedSettings,
    on_link: Box<dyn Fn() + Send>,
    on_focus: Box<dyn Fn() + Send>,
}

/// Starts listening on a background thread. Accepted links arrive through `sender`.
pub fn start(
    sender: Sender<Incoming>,
    ctx: egui::Context,
    settings: SharedSettings,
    on_link: impl Fn() + Send + 'static,
    on_focus: impl Fn() + Send + 'static,
) -> Result<(), String> {
    let server = Server::http(("127.0.0.1", PORT)).map_err(|error| error.to_string())?;
    let state = State {
        pending_pick: Arc::new(Mutex::new(None)),
        picking: Arc::new(AtomicBool::new(false)),
        sender,
        ctx,
        settings,
        on_link: Box::new(on_link),
        on_focus: Box::new(on_focus),
    };
    thread::spawn(move || {
        for request in server.incoming_requests() {
            handle(request, &state);
        }
    });
    Ok(())
}

fn handle(mut request: Request, state: &State) {
    let host_ok = header_value(&request, "Host").is_some_and(|host| {
        host == format!("127.0.0.1:{PORT}") || host == format!("localhost:{PORT}")
    });
    if !host_ok {
        respond(request, 403, r#"{"error":"forbidden"}"#, None);
        return;
    }

    // Only an allowed origin gets CORS headers, so other web pages cannot read our answers.
    let origin = header_value(&request, "Origin")
        .filter(|origin| ALLOWED_ORIGINS.contains(&origin.as_str()));
    let origin = origin.as_deref();

    let method = request.method().clone();
    let path = request.url().to_owned();
    match (method, path.as_str()) {
        (Method::Options, _) => respond(request, 200, "", origin),
        (Method::Get, "/ping") => {
            let body = json!({ "app": "YTDownloader", "api": API_VERSION }).to_string();
            respond(request, 200, &body, origin);
        }
        (Method::Get, "/settings") => {
            // Our extension is identified by its Origin, or by the custom header (a web page cannot
            // send that header to us: the browser would first ask, and we never agree).
            let foreign_origin =
                origin.is_none() && header_value(&request, "Origin").is_some();
            if foreign_origin
                || (origin.is_none() && header_value(&request, "X-YTDownloader").is_none())
            {
                respond(request, 403, r#"{"error":"forbidden"}"#, None);
                return;
            }
            let current = state.settings.lock().map(|settings| settings.clone());
            let Ok(current) = current else {
                respond(request, 500, r#"{"error":"settings unavailable"}"#, origin);
                return;
            };
            let (picked, picked_for) = state
                .pending_pick
                .lock()
                .ok()
                .and_then(|pick| pick.clone())
                .filter(|(_, _, when)| when.elapsed() < PICK_LIFETIME)
                .map(|(path, video, _)| (Some(path), Some(video)))
                .unwrap_or((None, None));
            let body = json!({
                "app": "YTDownloader",
                "picked": picked,
                "picked_for": picked_for,
                "format": current.format.key(),
                "quality": current.quality.key(),
                "folder": current.folder,
                "folder_is_custom": current.folder_is_custom,
                "defaults": {
                    "video": current.default_video_folder,
                    "audio": current.default_audio_folder,
                },
            });
            respond(request, 200, &body.to_string(), origin);
        }
        // Used by a second copy of the app to bring this one forward. Browsers always send an
        // Origin header, so requiring its absence keeps web pages out.
        (Method::Post, "/focus") => {
            if header_value(&request, "Origin").is_some()
                || header_value(&request, "X-YTDownloader-Instance").is_none()
            {
                respond(request, 403, r#"{"error":"forbidden"}"#, None);
                return;
            }
            (state.on_focus)();
            respond(request, 200, r#"{"app":"YTDownloader"}"#, None);
        }
        // Opens the normal Windows folder window on this PC and answers with the chosen folder.
        (Method::Post, "/pick-folder") => {
            if origin.is_none() || header_value(&request, "X-YTDownloader").is_none() {
                respond(request, 403, r#"{"error":"forbidden"}"#, None);
                return;
            }
            let Some(body) = read_body(&mut request) else {
                respond(request, 400, r#"{"error":"Could not read the request."}"#, origin);
                return;
            };
            let value = serde_json::from_str::<Value>(&body).unwrap_or(Value::Null);
            let text = |key: &str| {
                value
                    .get(key)
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_default()
            };
            let start = text("start");
            // Identifies the video the folder is for, so another video never inherits it.
            let video: String = text("for").chars().take(300).collect();
            if state.picking.swap(true, Ordering::SeqCst) {
                let body = r#"{"error":"A folder window is already open on your PC."}"#;
                respond(request, 409, body, origin);
                return;
            }
            let pending = Arc::clone(&state.pending_pick);
            let picking = Arc::clone(&state.picking);
            let origin = origin.map(str::to_owned);
            // The dialog waits for the user, so it must not block the other requests.
            thread::spawn(move || {
                let picked = pick_folder(&start);
                picking.store(false, Ordering::SeqCst);
                let origin = origin.as_deref();
                match picked {
                    Some(path) => {
                        if let Ok(mut pending) = pending.lock() {
                            *pending = Some((path.clone(), video, Instant::now()));
                        }
                        let body = json!({ "path": path }).to_string();
                        respond(request, 200, &body, origin);
                    }
                    None => respond(request, 200, r#"{"cancelled":true}"#, origin),
                }
            });
        }
        (Method::Post, "/download") => {
            if origin.is_none() || header_value(&request, "X-YTDownloader").is_none() {
                respond(request, 403, r#"{"error":"forbidden"}"#, None);
                return;
            }
            let Some(body) = read_body(&mut request) else {
                respond(request, 400, r#"{"error":"Could not read the request."}"#, origin);
                return;
            };
            match parse_download(&body) {
                Ok(incoming) => {
                    if let Ok(mut pending) = state.pending_pick.lock() {
                        *pending = None;
                    }
                    let _ = state.sender.send(incoming);
                    (state.on_link)(); // e.g. bring the window back from the tray
                    state.ctx.request_repaint();
                    respond(request, 200, r#"{"ok":true}"#, origin);
                }
                Err(message) => {
                    let body = json!({ "error": message }).to_string();
                    respond(request, 400, &body, origin);
                }
            }
        }
        _ => respond(request, 404, r#"{"error":"not found"}"#, origin),
    }
}

fn read_body(request: &mut Request) -> Option<String> {
    let mut body = String::new();
    request
        .as_reader()
        .take(8192)
        .read_to_string(&mut body)
        .ok()
        .map(|_| body)
}

/// Shows the Windows folder window (it has its own "New folder" button).
fn pick_folder(start: &str) -> Option<String> {
    allow_foreground();
    let mut dialog = rfd::FileDialog::new().set_title("Choose the download folder");
    let mut dir = PathBuf::from(start.trim().trim_matches('"'));
    if dir.is_absolute() {
        while !dir.is_dir() {
            if !dir.pop() {
                break;
            }
        }
        if dir.is_dir() {
            dialog = dialog.set_directory(dir);
        }
    }
    dialog
        .pick_folder()
        .map(|path| path.to_string_lossy().into_owned())
}

/// The browser is in front when the extension asks, and Windows normally lets a background
/// program's window open *behind* it. A quick Alt tap makes Windows treat this program as having
/// just received input, so the folder window comes to the front.
#[cfg(windows)]
fn allow_foreground() {
    #[link(name = "user32")]
    extern "system" {
        fn keybd_event(virtual_key: u8, scan_code: u8, flags: u32, extra_info: usize);
    }
    const VK_MENU: u8 = 0x12;
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    // SAFETY: plain input events with no pointers involved.
    unsafe {
        keybd_event(VK_MENU, 0, 0, 0);
        keybd_event(VK_MENU, 0, KEYEVENTF_KEYUP, 0);
    }
}

#[cfg(not(windows))]
fn allow_foreground() {}

/// Accepts either a plain link (older extension) or JSON `{url, format, quality, folder}`.
fn parse_download(body: &str) -> Result<Incoming, &'static str> {
    const BAD_LINK: &str = "That is not a supported video link.";
    let body = body.trim();

    if !body.starts_with('{') {
        return if is_allowed_link(body) {
            Ok(Incoming {
                url: body.to_owned(),
                format: None,
                quality: None,
                folder: None,
                referer: None,
                origin: None,
                user_agent: None,
                media_url: false,
                media_kind: None,
                title: None,
            })
        } else {
            Err(BAD_LINK)
        };
    }

    let value: Value = serde_json::from_str(body).map_err(|_| "Could not read the request.")?;
    let url = value.get("url").and_then(Value::as_str).unwrap_or("").trim();
    let is_media_url = match value.get("media_url") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err("Invalid options."),
    };
    // Normal page/link requests remain restricted to the known yt-dlp site list.
    // The extension's explicit video context-menu action may submit an HTTPS media
    // URL hosted on a CDN/domain that is not itself a supported website.
    if !(is_allowed_link(url) || (is_media_url && is_valid_external_https_url(url))) {
        return Err(BAD_LINK);
    }
    let format = text_field(&value, "format")?
        .map(|key| DownloadFormat::from_key(key).ok_or("Unknown format."))
        .transpose()?;
    let quality = text_field(&value, "quality")?
        .map(|key| Quality::from_key(key).ok_or("Unknown quality."))
        .transpose()?;
    let folder = match text_field(&value, "folder")? {
        None => None,
        Some(folder) if folder.trim().is_empty() => None,
        Some(folder) => Some(
            valid_folder(folder)
                .ok_or("That folder is not valid. Use a full path such as D:\\Videos.")?,
        ),
    };
    let referer = text_field(&value, "referer")?
        .filter(|value| !value.trim().is_empty())
        .map(|value| {
            if is_valid_external_https_url(value) { Ok(value.to_owned()) }
            else { Err("Invalid Referer URL.") }
        }).transpose()?;
    let origin = text_field(&value, "origin")?
        .filter(|value| !value.trim().is_empty())
        .map(|value| {
            if is_valid_https_origin(value) { Ok(value.to_owned()) }
            else { Err("Invalid Origin URL.") }
        }).transpose()?;
    // Forward only the browser User-Agent. Cookies, Authorization and other credentials are
    // deliberately never accepted by this bridge. A bounded printable value prevents abuse.
    let user_agent = text_field(&value, "user_agent")?
        .filter(|value| !value.trim().is_empty() && value.len() <= 512 && !value.chars().any(char::is_control))
        .map(str::to_owned);

    // Optional and never an error: a malformed title is simply ignored so that an otherwise
    // valid download request still goes through.
    let media_kind = text_field(&value, "media_kind")?
        .map(|kind| match kind {
            "hls" | "dash" | "media" | "video" | "audio" | "segment" => Ok(kind.to_owned()),
            _ => Err("Invalid media type."),
        })
        .transpose()?;

    let title = match value.get("title") {
        Some(Value::String(text)) => {
            Some(crate::filename::clean_browser_title(text)).filter(|text| !text.is_empty())
        }
        _ => None,
    };

    Ok(Incoming {
        url: url.to_owned(),
        format,
        quality,
        folder,
        referer,
        origin,
        user_agent,
        media_url: is_media_url,
        media_kind,
        title,
    })
}

/// A missing or null field is fine; anything other than text is rejected.
fn text_field<'a>(value: &'a Value, key: &str) -> Result<Option<&'a str>, &'static str> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err("Invalid options."),
    }
}

/// A full (absolute) path without characters Windows does not allow in paths.
fn valid_folder(folder: &str) -> Option<String> {
    let folder = folder.trim().trim_matches('"');
    if folder.is_empty()
        || folder.len() > 260
        || folder
            .chars()
            .any(|c| c.is_control() || "<>\"|?*".contains(c))
    {
        return None;
    }
    Path::new(folder).is_absolute().then(|| folder.to_owned())
}

/// Asks an already running copy of the app to show its window. Returns true if one answered.
pub fn focus_running_instance() -> bool {
    let address = SocketAddr::from(([127, 0, 0, 1], PORT));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, Duration::from_millis(500)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let request = format!(
        "POST /focus HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nX-YTDownloader-Instance: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut bytes = Vec::new();
    let _ = stream.read_to_end(&mut bytes);
    let response = String::from_utf8_lossy(&bytes);
    response.starts_with("HTTP/1.1 200") && response.contains("YTDownloader")
}

/// True for an https link on one of the sites yt-dlp has its own extractor for (YouTube,
/// Facebook, Vimeo, ...). Those downloads keep yt-dlp's own `%(title)s` file naming.
pub fn is_known_site_url(url: &str) -> bool {
    is_allowed_link(url)
}

fn is_allowed_link(url: &str) -> bool {
    if url.is_empty()
        || url.len() > 2048
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    ALLOWED_HOSTS
        .iter()
        .any(|allowed| host == *allowed || host.ends_with(&format!(".{allowed}")))
}


/// Accepts an HTTPS media/page URL supplied by the extension's explicit video context menu.
/// The extension origin is still checked before this parser is reached.
fn is_valid_external_https_url(url: &str) -> bool {
    if url.is_empty()
        || url.len() > 2048
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }

    // Handle bracketed IPv6 authorities as well as ordinary host:port authorities.
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        let Some((host, _)) = bracketed.split_once(']') else {
            return false;
        };
        host
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.is_empty()
        || host.eq_ignore_ascii_case("localhost")
        || host.to_ascii_lowercase().ends_with(".localhost")
        || host.to_ascii_lowercase().ends_with(".local")
    {
        return false;
    }

    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            let octets = ip.octets();
            let link_local = octets[0] == 169 && octets[1] == 254;
            !(ip.is_loopback()
                || ip.is_private()
                || ip.is_unspecified()
                || ip == std::net::Ipv4Addr::BROADCAST
                || link_local)
        }
        Ok(std::net::IpAddr::V6(ip)) => {
            let octets = ip.octets();
            let unique_local = (octets[0] & 0xfe) == 0xfc;
            let link_local = octets[0] == 0xfe && (octets[1] & 0xc0) == 0x80;
            !(ip.is_loopback() || ip.is_unspecified() || unique_local || link_local)
        }
        Err(_) => true,
    }
}

fn is_valid_https_origin(value: &str) -> bool {
    if !value.starts_with("https://") || value.len() > 512
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    // An Origin is only scheme + authority: no path, query, fragment, or userinfo.
    let Some(authority) = value.strip_prefix("https://") else { return false; };
    !authority.is_empty() && !authority.contains(['/', '?', '#', '@'])
        && is_valid_external_https_url(value)
}

fn header_value(request: &Request, name: &str) -> Option<String> {
    request
        .headers()
        .iter()
        .find(|header| header.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|header| header.value.as_str().to_owned())
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid header")
}

fn respond(request: Request, status: u16, body: &str, cors_origin: Option<&str>) {
    let mut response = Response::from_string(body)
        .with_status_code(status)
        .with_header(header("Content-Type", "application/json"));
    if let Some(origin) = cors_origin {
        response = response
            .with_header(header("Access-Control-Allow-Origin", origin))
            .with_header(header("Vary", "Origin"))
            .with_header(header("Access-Control-Allow-Methods", "GET, POST, OPTIONS"))
            .with_header(header(
                "Access-Control-Allow-Headers",
                "Content-Type, X-YTDownloader",
            ))
            .with_header(header("Access-Control-Allow-Private-Network", "true"))
            .with_header(header("Access-Control-Max-Age", "600"));
    }
    let _ = request.respond(response);
}


#[cfg(test)]
mod external_media_url_tests {
    use super::is_valid_external_https_url;

    #[test]
    fn accepts_public_https_media_urls_on_unlisted_domains() {
        assert!(is_valid_external_https_url("https://cdn.example.org/video.mp4"));
        assert!(is_valid_external_https_url("https://media.example.org/stream.m3u8?token=abc"));
    }

    #[test]
    fn rejects_non_https_and_local_addresses() {
        assert!(!is_valid_external_https_url("http://cdn.example.org/video.mp4"));
        assert!(!is_valid_external_https_url("file:///C:/video.mp4"));
        assert!(!is_valid_external_https_url("https://localhost/video.mp4"));
        assert!(!is_valid_external_https_url("https://127.0.0.1/video.mp4"));
        assert!(!is_valid_external_https_url("https://192.168.1.20/video.mp4"));
        assert!(!is_valid_external_https_url("https://[::1]/video.mp4"));
        assert!(!is_valid_external_https_url("https://user@example.org/video.mp4"));
    }
}

#[cfg(test)]
mod download_url_validation_tests {
    use super::parse_download;

    #[test]
    fn unlisted_https_media_url_requires_media_flag() {
        let parsed = parse_download(r#"{"url":"https://cdn.example.org/movie.mp4","media_url":true,"format":"video","referer":"https://anisrc.com/anilist/21/1180/sub?autoplay=1","origin":"https://anisrc.com"}"#).unwrap();
        assert!(parsed.media_url);
        assert!(!parse_download(r#"{"url":"https://www.youtube.com/watch?v=abc"}"#).unwrap().media_url);
        assert!(parse_download(r#"{"url":"https://cdn.example.org/movie.mp4","format":"video"}"#).is_err());
        assert!(parse_download(r#"{"url":"https://cdn.example.org/movie.m3u8","media_url":true,"referer":"javascript:alert(1)"}"#).is_err());
        assert!(parse_download(r#"{"url":"https://cdn.example.org/movie.m3u8","media_url":true,"origin":"https://anisrc.com/path"}"#).is_err());
    }


    #[test]
    fn parses_browser_detected_opaque_hls_kind() {
        let parsed = parse_download(r#"{"url":"https://cdn.example.org/proxy?data=opaque-token","media_url":true,"media_kind":"hls"}"#).unwrap();
        assert_eq!(parsed.media_kind.as_deref(), Some("hls"));
        assert!(parse_download(r#"{"url":"https://cdn.example.org/proxy?data=opaque-token","media_url":true,"media_kind":"unknown"}"#).is_err());
    }

    #[test]
    fn forwards_only_a_bounded_browser_user_agent() {
        let parsed = parse_download(r#"{"url":"https://cdn.example.org/proxy?data=token","media_url":true,"user_agent":"Mozilla/5.0 Chrome/159.0"}"#).unwrap();
        assert_eq!(parsed.user_agent.as_deref(), Some("Mozilla/5.0 Chrome/159.0"));
        let too_long = "A".repeat(513);
        let body = format!(r#"{{"url":"https://cdn.example.org/movie.mp4","media_url":true,"user_agent":"{too_long}"}}"#);
        assert!(parse_download(&body).unwrap().user_agent.is_none());
        let with_newline = parse_download(r#"{"url":"https://cdn.example.org/movie.mp4","media_url":true,"user_agent":"bad\nheader"}"#).unwrap();
        assert!(with_newline.user_agent.is_none());
    }

    #[test]
    fn known_sites_keep_ytdlp_naming_but_cdn_urls_do_not() {
        use super::is_known_site_url;
        assert!(is_known_site_url("https://www.youtube.com/watch?v=abc"));
        assert!(is_known_site_url("https://youtu.be/abc"));
        assert!(is_known_site_url("https://vimeo.com/123"));
        assert!(!is_known_site_url("https://cdn.example.org/hls/master.m3u8"));
        assert!(!is_known_site_url("https://notyoutube.com/watch?v=abc"));
        assert!(!is_known_site_url("https://youtube.com.evil.example/watch?v=abc"));
    }

    #[test]
    fn optional_title_is_accepted_cleaned_and_never_required() {
        let with_title = parse_download(r#"{"url":"https://cdn.example.org/master.m3u8","media_url":true,"title":"  My \n Show\t- Ep 1  "}"#).unwrap();
        assert_eq!(with_title.title.as_deref(), Some("My Show - Ep 1"));
        // Older extensions send no title at all.
        let without = parse_download(r#"{"url":"https://cdn.example.org/master.m3u8","media_url":true}"#).unwrap();
        assert!(without.title.is_none());
        // Empty or wrongly typed titles are ignored, not rejected.
        let empty = parse_download(r#"{"url":"https://cdn.example.org/master.m3u8","media_url":true,"title":"   "}"#).unwrap();
        assert!(empty.title.is_none());
        let wrong_type = parse_download(r#"{"url":"https://cdn.example.org/master.m3u8","media_url":true,"title":42}"#).unwrap();
        assert!(wrong_type.title.is_none());
        // Plain-link requests from very old extensions still work.
        assert!(parse_download("https://www.youtube.com/watch?v=abc").unwrap().title.is_none());
    }
}
