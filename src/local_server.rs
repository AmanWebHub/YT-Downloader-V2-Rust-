//! A tiny local web server so the browser extension can hand a link to the running app.
//!
//! Safety rules:
//! - it only listens on 127.0.0.1 (never reachable from other computers)
//! - the Host header must be 127.0.0.1/localhost (blocks DNS-rebinding tricks)
//! - downloads are only accepted from our own extension (Origin check) with a custom header
//! - only links to the sites in `ALLOWED_HOSTS` are accepted

use eframe::egui;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;
use tiny_http::{Header, Method, Request, Response, Server};

pub const PORT: u16 = 47653;

/// Origins allowed to send links. Add the Chrome Web Store ID here if you ever publish the extension.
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

/// Starts listening on a background thread. Accepted links arrive through `sender`.
pub fn start(
    sender: Sender<String>,
    ctx: egui::Context,
    on_link: impl Fn() + Send + 'static,
    on_focus: impl Fn() + Send + 'static,
) -> Result<(), String> {
    let server = Server::http(("127.0.0.1", PORT)).map_err(|error| error.to_string())?;
    thread::spawn(move || {
        for request in server.incoming_requests() {
            handle(request, &sender, &ctx, &on_link, &on_focus);
        }
    });
    Ok(())
}

fn handle(
    mut request: Request,
    sender: &Sender<String>,
    ctx: &egui::Context,
    on_link: &dyn Fn(),
    on_focus: &dyn Fn(),
) {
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

    match (request.method().clone(), request.url().to_owned().as_str()) {
        (Method::Options, _) => respond(request, 200, "", origin),
        (Method::Get, "/ping") => respond(request, 200, r#"{"app":"YTDownloader"}"#, origin),
        // Used by a second copy of the app to bring this one forward. Browsers always send an
        // Origin header, so requiring its absence keeps web pages out.
        (Method::Post, "/focus") => {
            if header_value(&request, "Origin").is_some()
                || header_value(&request, "X-YTDownloader-Instance").is_none()
            {
                respond(request, 403, r#"{"error":"forbidden"}"#, None);
                return;
            }
            on_focus();
            respond(request, 200, r#"{"app":"YTDownloader"}"#, None);
        }
        (Method::Post, "/download") => {
            if origin.is_none() || header_value(&request, "X-YTDownloader").is_none() {
                respond(request, 403, r#"{"error":"forbidden"}"#, None);
                return;
            }
            let mut body = String::new();
            let read = request.as_reader().take(4096).read_to_string(&mut body);
            if read.is_err() {
                respond(request, 400, r#"{"error":"Could not read the link."}"#, origin);
                return;
            }
            let link = body.trim();
            if !is_allowed_link(link) {
                respond(
                    request,
                    400,
                    r#"{"error":"That is not a supported video link."}"#,
                    origin,
                );
                return;
            }
            let _ = sender.send(link.to_owned());
            on_link(); // e.g. bring the window back from the tray
            ctx.request_repaint();
            respond(request, 200, r#"{"ok":true}"#, origin);
        }
        _ => respond(request, 404, r#"{"error":"not found"}"#, origin),
    }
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
