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
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tiny_http::{Header, Method, Request, Response, Server};

pub const PORT: u16 = 47653;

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
}

pub type SharedSettings = Arc<Mutex<Settings>>;

/// A link from the extension, with the choices made in its popup (if any).
pub struct Incoming {
    pub url: String,
    pub format: Option<DownloadFormat>,
    pub quality: Option<Quality>,
    pub folder: Option<String>,
}

struct State {
    sender: Sender<Incoming>,
    ctx: egui::Context,
    settings: SharedSettings,
    folders: Vec<(String, String)>,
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
        sender,
        ctx,
        settings,
        folders: known_folders(),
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
        (Method::Get, "/ping") => respond(request, 200, r#"{"app":"YTDownloader"}"#, origin),
        (Method::Get, "/settings") => {
            if origin.is_none() {
                respond(request, 403, r#"{"error":"forbidden"}"#, None);
                return;
            }
            let current = state.settings.lock().map(|settings| settings.clone());
            let Ok(current) = current else {
                respond(request, 500, r#"{"error":"settings unavailable"}"#, origin);
                return;
            };
            let folders: Vec<Value> = state
                .folders
                .iter()
                .map(|(name, path)| json!({ "name": name, "path": path }))
                .collect();
            let body = json!({
                "app": "YTDownloader",
                "format": current.format.key(),
                "quality": current.quality.key(),
                "folder": current.folder,
                "folders": folders,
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
        (Method::Post, "/download") => {
            if origin.is_none() || header_value(&request, "X-YTDownloader").is_none() {
                respond(request, 403, r#"{"error":"forbidden"}"#, None);
                return;
            }
            let mut body = String::new();
            let read = request.as_reader().take(8192).read_to_string(&mut body);
            if read.is_err() {
                respond(request, 400, r#"{"error":"Could not read the request."}"#, origin);
                return;
            }
            match parse_download(&body) {
                Ok(incoming) => {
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
            })
        } else {
            Err(BAD_LINK)
        };
    }

    let value: Value = serde_json::from_str(body).map_err(|_| "Could not read the request.")?;
    let url = value.get("url").and_then(Value::as_str).unwrap_or("").trim();
    if !is_allowed_link(url) {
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

    Ok(Incoming {
        url: url.to_owned(),
        format,
        quality,
        folder,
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

/// Common folders offered in the extension popup (only those that exist).
fn known_folders() -> Vec<(String, String)> {
    let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) else {
        return Vec::new();
    };
    let home = PathBuf::from(home);
    ["Downloads", "Videos", "Music", "Desktop"]
        .iter()
        .filter_map(|name| {
            let path = home.join(name);
            path.is_dir()
                .then(|| (name.to_string(), path.to_string_lossy().into_owned()))
        })
        .collect()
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
