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

// A short id for the video on a page, so "this video" can be told apart from the next one
// (including each YouTube Short). Links to the same video give the same key.
function videoKey(value) {
  try {
    const url = new URL(value);
    const host = url.hostname.toLowerCase();
    const parts = url.pathname.split("/").filter(Boolean);
    if (host === "youtu.be" && parts[0]) return "yt:" + parts[0];
    if (host === "youtube.com" || host.endsWith(".youtube.com")) {
      if (parts[0] === "watch" && url.searchParams.get("v")) return "yt:" + url.searchParams.get("v");
      if (["shorts", "live", "embed", "v"].includes(parts[0]) && parts[1]) return "yt:" + parts[1];
    }
    return url.origin + url.pathname + url.search;
  } catch {
    return String(value);
  }
}

// The app's answer to /ping ({ app, api }) or null when it cannot be reached.
async function pingApp() {
  try {
    const response = await fetch(`${APP_URL}/ping`, { cache: "no-store" });
    return response.ok ? await response.json() : null;
  } catch {
    return null;
  }
}

async function isAppRunning() {
  return (await pingApp()) !== null;
}

// The newest app version this extension is written for (see API_VERSION in src/local_server.rs).
var EXPECTED_API = 4;

// What the app currently has selected. Resolves with { data } or { error }.
// data: { format, quality, defaults: {video, audio}, picked, picked_for } where `picked` is a folder
// chosen with Browse in the last minute and `picked_for` the videoKey() it was chosen for.
async function getSettings() {
  try {
    const response = await fetch(`${APP_URL}/settings`, {
      cache: "no-store",
      headers: { "X-YTDownloader": "1" },
    });
    if (!response.ok) return { error: `the app answered ${response.status}` };
    return { data: await response.json() };
  } catch (error) {
    return { error: "the request failed" };
  }
}

// Opens the normal Windows folder window on this PC (it has its own "New folder" button).
// `start` is the folder it should open in. Resolves with the chosen folder's full path, or null
// if the window was closed without choosing. Note that the popup closes when that window takes
// focus; the app then keeps the choice (see `picked` in getSettings) for a couple of minutes.
async function pickFolder(start, forVideo) {
  let response;
  try {
    response = await fetch(`${APP_URL}/pick-folder`, {
      method: "POST",
      headers: { "Content-Type": "text/plain", "X-YTDownloader": "1" },
      body: JSON.stringify({ start, for: forVideo }),
    });
  } catch {
    throw new Error("YTDownloader isn't running.");
  }
  let data = {};
  try {
    data = await response.json();
  } catch {}
  if (!response.ok) throw new Error(data.error || "Could not open the folder window.");
  return data.path || null;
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

// YouTube playlist helpers. For a video URL carrying a `list` parameter, the popup can
// explicitly choose the individual video or normalize the URL to a playlist-only URL.
function youtubePlaylistInfo(value) {
  try {
    const url = new URL(value);
    const host = url.hostname.toLowerCase();
    if (!(host === "youtube.com" || host.endsWith(".youtube.com") || host === "youtu.be")) {
      return { isYouTube: false, hasPlaylist: false, hasVideo: false, playlistId: "" };
    }

    const playlistId = url.searchParams.get("list") || "";
    const parts = url.pathname.split("/").filter(Boolean);
    const hasVideo =
      (host === "youtu.be" && !!parts[0]) ||
      (!!url.searchParams.get("v")) ||
      (["shorts", "live", "embed", "v"].includes(parts[0]) && !!parts[1]);

    return {
      isYouTube: true,
      hasPlaylist: !!playlistId,
      hasVideo,
      playlistId,
      isVideoWithPlaylist: !!playlistId && hasVideo,
      isPlaylistOnly: !!playlistId && !hasVideo,
    };
  } catch {
    return { isYouTube: false, hasPlaylist: false, hasVideo: false, playlistId: "" };
  }
}

function youtubeVideoOnlyUrl(value) {
  const url = new URL(value);
  url.searchParams.delete("list");
  url.searchParams.delete("index");
  url.searchParams.delete("start_radio");
  return url.toString();
}

function youtubePlaylistOnlyUrl(value) {
  const info = youtubePlaylistInfo(value);
  if (!info.playlistId) return value;
  const url = new URL("https://www.youtube.com/playlist");
  url.searchParams.set("list", info.playlistId);
  return url.toString();
}

function prepareYouTubeDownloadUrl(value, mode = "video") {
  const info = youtubePlaylistInfo(value);
  if (!info.isYouTube || !info.hasPlaylist) return value;
  if (info.isPlaylistOnly) return youtubePlaylistOnlyUrl(value);
  return mode === "playlist" ? youtubePlaylistOnlyUrl(value) : youtubeVideoOnlyUrl(value);
}
