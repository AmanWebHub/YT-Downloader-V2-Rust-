// Shared by the popup and the background service worker.
// Talks to the YTDownloader desktop app on this computer only (127.0.0.1).
const APP_URL = "http://127.0.0.1:47653";

const SUPPORTED_SITES = [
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

// True for https links on a supported site (www., m., etc. subdomains included).
function isSupportedUrl(value) {
  try {
    const url = new URL(value);
    const host = url.hostname.toLowerCase();
    return (
      url.protocol === "https:" &&
      SUPPORTED_SITES.some((site) => host === site || host.endsWith("." + site))
    );
  } catch {
    return false;
  }
}

async function isAppRunning() {
  try {
    const response = await fetch(`${APP_URL}/ping`, { cache: "no-store" });
    return response.ok;
  } catch {
    return false;
  }
}

// What the app currently has selected: { format, quality, folder, folders: [{name, path}] }.
// Returns null when the app is not running.
async function getSettings() {
  try {
    const response = await fetch(`${APP_URL}/settings`, { cache: "no-store" });
    return response.ok ? await response.json() : null;
  } catch {
    return null;
  }
}

// Sends a link to the app. `options` may hold { format: "video"|"audio",
// quality: "best"|"1080"|"720", folder: "D:\\Videos" }; anything left out uses the app's setting.
// Resolves when the app accepted it, throws an Error with a readable message otherwise.
async function sendToApp(link, options = {}) {
  let response;
  try {
    response = await fetch(`${APP_URL}/download`, {
      method: "POST",
      headers: { "Content-Type": "text/plain", "X-YTDownloader": "1" },
      body: JSON.stringify({ url: link, ...options }),
    });
  } catch {
    throw new Error("YTDownloader isn't running. Open the app and try again.");
  }
  if (!response.ok) {
    let message = "The app rejected that link.";
    try {
      const data = await response.json();
      if (data && data.error) message = data.error;
    } catch {}
    throw new Error(message);
  }
}
