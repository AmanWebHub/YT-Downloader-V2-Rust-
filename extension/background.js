importScripts("app.js");

// Capture playlist and direct media request URLs as the page/player requests them. Resource
// Timing can omit cross-origin entries, especially inside embedded player frames; webRequest
// sees the request before that page-level visibility restriction applies.
const recentPlaylistsByTab = new Map();
const recentMediaByTab = new Map();
const PLAYLIST_TTL_MS = 2 * 60 * 1000;
const MAX_PLAYLISTS_PER_TAB = 30;
const MEDIA_TTL_MS = 2 * 60 * 1000;
const MAX_MEDIA_CANDIDATES_PER_TAB = 40;

// Keep only non-secret request context needed to reproduce the media request. Never capture
// Cookie, Authorization, Proxy-Authorization or arbitrary custom headers.
function safeRequestContext(details) {
  const headers = details && Array.isArray(details.requestHeaders) ? details.requestHeaders : [];
  const read = (name) => {
    const item = headers.find((header) => String(header.name || "").toLowerCase() === name);
    return item && typeof item.value === "string" ? item.value.slice(0, 512) : "";
  };
  const referer = read("referer");
  const origin = read("origin");
  const userAgent = read("user-agent");
  return {
    referer: /^https:\/\//i.test(referer) ? referer : "",
    origin: /^https:\/\//i.test(origin) ? origin : "",
    userAgent: userAgent && !/[\r\n]/.test(userAgent) ? userAgent : "",
  };
}

function rememberRequestContext(details) {
  if (!details || !Number.isInteger(details.tabId) || details.tabId < 0 || !isHttpUrl(details.url)) return;
  const context = safeRequestContext(details);
  if (!context.referer && !context.origin && !context.userAgent) return;
  const items = recentMediaByTab.get(details.tabId) || [];
  const existing = items.find((item) => item.url === details.url && item.frameId === details.frameId);
  if (existing) Object.assign(existing, Object.fromEntries(Object.entries(context).filter(([, value]) => !!value)));
  else {
    items.unshift({ url: details.url, kind: "media", ...context, frameId: details.frameId, seenAt: Date.now(), source: "request headers" });
    recentMediaByTab.set(details.tabId, items.slice(0, MAX_MEDIA_CANDIDATES_PER_TAB));
  }
  if (chrome.storage && chrome.storage.session) {
    chrome.storage.session.set({ [`media_tab_${details.tabId}`]: recentMediaByTab.get(details.tabId) }).catch(() => {});
  }
}

// Subtitle playlists are valid HLS manifests too, but they are not downloadable video.
// Keep them out of both network capture and page-level Resource Timing discovery.
function isSubtitlePlaylistUrl(value) {
  if (typeof value !== "string") return false;
  try {
    const url = new URL(value);
    const path = url.pathname.toLowerCase();
    const segments = path.split("/").filter(Boolean);
    return segments.some((part) => /^(?:subs?|subtitles?|captions?)$/i.test(part)) ||
      /(?:^|[-_.])(?:subtitle|caption)(?:[-_.]|$)/i.test(segments.at(-1) || "") ||
      /(?:^|[?&])(?:type|kind|track)=subtitle(?:&|$)/i.test(url.search);
  } catch {
    return false;
  }
}

// Higher scores mean a stronger likelihood that the URL is the main video manifest.
// The AniSrc-style /proxy/m3u8?d=... route is deliberately ranked above generic playlists.
function getPlaylistPriority(value) {
  if (typeof value !== "string" || !/^https:\/\//i.test(value) || isSubtitlePlaylistUrl(value)) return 0;
  try {
    const url = new URL(value);
    const path = url.pathname.toLowerCase();
    if (/\.mpd$/i.test(path) || /\/(?:proxy\/)?mpd(?:\/|$)/i.test(path)) {
      return /\/proxy\/mpd(?:\/|$)/i.test(path) ? 280 : 190;
    }
    if (/\.m3u8$/i.test(path) || /\/(?:proxy\/)?m3u8(?:\/|$)/i.test(path)) {
      if (/\/proxy\/m3u8(?:\/|$)/i.test(path)) return 400;
      if (/(?:^|\/)(?:master|index|playlist)(?:[-_.][^/]*)?\.m3u8$/i.test(path)) return 320;
      return 210;
    }
  } catch {}
  return 0;
}

function isPlaylistRequestUrl(value) {
  return getPlaylistPriority(value) > 0;
}

function isDirectVideoUrl(value) {
  if (typeof value !== "string" || !/^https?:\/\//i.test(value)) return false;
  try {
    const url = new URL(value);
    return /\.(?:mkv|mp4|m4v|webm|mov|ogv|avi)(?:$|[?#])/i.test(url.href) &&
      !isSubtitlePlaylistUrl(value);
  } catch { return false; }
}

// Some players hide their HLS/DASH manifest behind extensionless XHR endpoints such as
// /proxy?data=... or /getvid?evid=.... Capture a bounded shortlist of these requests too;
// the desktop app inspects their response bytes before deciding whether they are media.
function isLikelyMediaEndpoint(value) {
  if (typeof value !== "string" || !/^https?:\/\//i.test(value)) return false;
  try {
    const url = new URL(value);
    const text = `${url.pathname} ${url.search}`.toLowerCase();
    return /(?:m3u8|mpd|manifest|playlist|video|stream|proxy|getvid|getvideo|evid=|media|segment)/i.test(text) &&
      !isSubtitlePlaylistUrl(value) &&
      !/\.(?:ts|m4s|cmfv|cmfa)(?:$|[?#])/i.test(url.href);
  } catch { return false; }
}

if (chrome.webRequest && chrome.webRequest.onBeforeRequest) {
  chrome.webRequest.onBeforeRequest.addListener((details) => {
    if (!Number.isInteger(details.tabId) || details.tabId < 0) return;
    const now = Date.now();
    const referer = details.documentUrl || details.initiator || "";

    // A full page navigation starts a new media context. Discard sources from the
    // previous page so a fast click on the extension cannot select its old stream.
    if (details.type === "main_frame") {
      recentPlaylistsByTab.delete(details.tabId);
      recentMediaByTab.delete(details.tabId);
      if (chrome.storage && chrome.storage.session) {
        chrome.storage.session.remove([
          `playlist_tab_${details.tabId}`,
          `media_tab_${details.tabId}`,
        ]).catch(() => {});
      }
      return;
    }

    if (isPlaylistRequestUrl(details.url)) {
      const previous = (recentPlaylistsByTab.get(details.tabId) || [])
        .filter((item) => now - item.seenAt < PLAYLIST_TTL_MS);
      const next = previous.filter((item) => item.url !== details.url);
      next.unshift({
        url: details.url,
        referer: /^https:\/\//i.test(referer) ? referer : "",
        frameId: details.frameId,
        priority: getPlaylistPriority(details.url),
        seenAt: now,
      });
      const bounded = next.slice(0, MAX_PLAYLISTS_PER_TAB);
      recentPlaylistsByTab.set(details.tabId, bounded);
      if (chrome.storage && chrome.storage.session) {
        chrome.storage.session.set({ [`playlist_tab_${details.tabId}`]: bounded }).catch(() => {});
      }
    }

    // Capture direct file requests too, especially MKV URLs that may not appear in
    // the page's Resource Timing buffer because of cross-origin timing restrictions.
    if (isDirectVideoUrl(details.url) || (details.type === "media" && isHttpUrl(details.url)) ||
        (details.type === "xmlhttprequest" && isLikelyMediaEndpoint(details.url))) {
      const previous = (recentMediaByTab.get(details.tabId) || [])
        .filter((item) => now - item.seenAt < MEDIA_TTL_MS);
      const next = previous.filter((item) => item.url !== details.url);
      next.unshift({
        url: details.url,
        referer: /^https:\/\//i.test(referer) ? referer : "",
        frameId: details.frameId,
        seenAt: now,
        source: details.type === "xmlhttprequest" ? "XHR endpoint" : "webRequest",
        score: details.type === "xmlhttprequest" ? -20 : 0,
      });
      const bounded = next.slice(0, MAX_MEDIA_CANDIDATES_PER_TAB);
      recentMediaByTab.set(details.tabId, bounded);
      if (chrome.storage && chrome.storage.session) {
        chrome.storage.session.set({ [`media_tab_${details.tabId}`]: bounded }).catch(() => {});
      }
    }
  }, { urls: ["<all_urls>"] });

  // Capture the browser's actual non-secret request context. Some CDNs reject a request made
  // with a generic desktop User-Agent or without the player frame's Referer/Origin.
  if (chrome.webRequest.onBeforeSendHeaders) {
    chrome.webRequest.onBeforeSendHeaders.addListener((details) => {
      if (details.type === "media" || details.type === "xmlhttprequest" || details.type === "fetch") {
        rememberRequestContext(details);
      }
    }, { urls: ["<all_urls>"] }, ["requestHeaders", "extraHeaders"]);
  }

  // Capture response metadata as well as URL patterns. This finds extensionless media
  // endpoints when the server declares a video/audio MIME type. No cookies or auth headers
  // are stored; only descriptive response metadata is retained for the selection UI.
  if (chrome.webRequest.onHeadersReceived) {
    chrome.webRequest.onHeadersReceived.addListener((details) => {
      if (!Number.isInteger(details.tabId) || details.tabId < 0 || !isHttpUrl(details.url)) return;
      const headers = details.responseHeaders || [];
      const getHeader = (name) => {
        const item = headers.find((h) => String(h.name || "").toLowerCase() === name);
        return item && typeof item.value === "string" ? item.value : "";
      };
      const mime = getHeader("content-type").split(";")[0].trim().toLowerCase();
      const lengthText = getHeader("content-length");
      const length = /^\d+$/.test(lengthText) ? Number(lengthText) : 0;
      const disposition = getHeader("content-disposition").slice(0, 300);
      const dispositionMedia = /filename\*?=[^;]*\.(?:mp4|m4v|mkv|webm|mov|avi|mp3|m4a|aac|ogg|flac)(?:["']?)(?:;|$)/i.test(disposition);
      const playlist = /(?:mpegurl|vnd\.apple\.mpegurl)/i.test(mime) || /dash\+xml/i.test(mime);
      const media = /^(?:video|audio)\//i.test(mime) || isDirectVideoUrl(details.url) || dispositionMedia;
      if (!playlist && !media) return;
      if (isSubtitlePlaylistUrl(details.url)) return;
      const allPrevious = (recentMediaByTab.get(details.tabId) || [])
        .filter((entry) => Date.now() - entry.seenAt < MEDIA_TTL_MS);
      const requestContext = allPrevious.find((entry) => entry.url === details.url && entry.frameId === details.frameId) || {};
      const item = {
        url: details.url,
        kind: playlist ? (/dash\+xml/i.test(mime) ? "dash" : "hls") : "media",
        mime,
        length,
        disposition,
        statusCode: details.statusCode || 0,
        frameId: details.frameId,
        referer: requestContext.referer || (/^https:\/\//i.test(details.documentUrl || details.initiator || "") ? (details.documentUrl || details.initiator) : ""),
        origin: requestContext.origin || "",
        userAgent: requestContext.userAgent || "",
        seenAt: Date.now(),
        source: "response headers",
      };
      const previous = allPrevious.filter((entry) => entry.url !== item.url);
      const bounded = [item, ...previous].slice(0, MAX_MEDIA_CANDIDATES_PER_TAB);
      recentMediaByTab.set(details.tabId, bounded);
      if (chrome.storage && chrome.storage.session) {
        chrome.storage.session.set({ [`media_tab_${details.tabId}`]: bounded }).catch(() => {});
      }
    }, { urls: ["<all_urls>"] }, ["responseHeaders"]);
  }
}

chrome.tabs && chrome.tabs.onRemoved && chrome.tabs.onRemoved.addListener((tabId) => {
  recentPlaylistsByTab.delete(tabId);
  recentMediaByTab.delete(tabId);
  if (chrome.storage && chrome.storage.session) {
    chrome.storage.session.remove([`playlist_tab_${tabId}`, `media_tab_${tabId}`]).catch(() => {});
  }
});

chrome.runtime.onInstalled.addListener(() => {
  // Rebuild the menu to avoid duplicate IDs when upgrading an existing installation.
  chrome.contextMenus.removeAll(() => {
    // Page/link action keeps the existing supported-site workflow (including YouTube playlists).
    chrome.contextMenus.create({
      id: "ytdownloader-send",
      title: "Download with YTDownloader",
      contexts: ["page", "link"],
    });

    // Video actions target the HTML5 video under the pointer, including ordinary websites.
    chrome.contextMenus.create({
      id: "ytdownloader-video-parent",
      title: "YTDownloader",
      contexts: ["video"],
    });
    chrome.contextMenus.create({
      id: "ytdownloader-video-mp4",
      parentId: "ytdownloader-video-parent",
      title: "Download Video",
      contexts: ["video"],
    });
    chrome.contextMenus.create({
      id: "ytdownloader-video-mp3",
      parentId: "ytdownloader-video-parent",
      title: "Download as MP3",
      contexts: ["video"],
    });
  });
});

async function flashBadge(text, color) {
  await chrome.action.setBadgeBackgroundColor({ color });
  await chrome.action.setBadgeText({ text });
  setTimeout(() => chrome.action.setBadgeText({ text: "" }), 2500);
}

function isHttpUrl(value) {
  return typeof value === "string" && /^https?:\/\//i.test(value);
}

// True for a page/frame that is served from youtube.com (including embeds and music.youtube.com).
function isYouTubePageUrl(value) {
  try {
    const url = new URL(value);
    const host = url.hostname.toLowerCase();
    return url.protocol === "https:" && (host === "youtube.com" || host.endsWith(".youtube.com"));
  } catch {
    return false;
  }
}

function tidyTitle(value) {
  return typeof value === "string" ? value.replace(/\s+/g, " ").trim().slice(0, 200) : "";
}

// File-name title for downloads of external media. Priority: og:title, the page title,
// the player's own title. (The desktop app tries yt-dlp's title before any of these.)
// `tabTitle` is the top-level document.title, which is the better page title for embedded players.
function pickTitle({ ogTitle, tabTitle, docTitle, playerTitle }) {
  for (const candidate of [ogTitle, tabTitle, docTitle, playerTitle]) {
    const title = tidyTitle(candidate);
    if (title) return title;
  }
  return "";
}

// Runs in the frame containing the clicked video. It deliberately reads only the current
// document's media elements and Resource Timing entries; it does not inspect unrelated tabs.
function discoverPageMedia() {
  const isPageHttpUrl = (value) => typeof value === "string" && /^https?:\/\//i.test(value);
  const candidates = [];
  const seen = new Set();
  const isSubtitlePlaylist = (value) => {
    try {
      const parsed = new URL(value);
      const parts = parsed.pathname.toLowerCase().split("/").filter(Boolean);
      return parts.some((part) => /^(?:subs?|subtitles?|captions?)$/i.test(part)) ||
        /(?:^|[-_.])(?:subtitle|caption)(?:[-_.]|$)/i.test(parts.at(-1) || "") ||
        /(?:^|[?&])(?:type|kind|track)=subtitle(?:&|$)/i.test(parsed.search);
    } catch { return false; }
  };
  const add = (url, kind, score, source) => {
    if (!url || typeof url !== "string" || !/^https?:\/\//i.test(url) || seen.has(url) ||
        isSubtitlePlaylist(url)) return;
    seen.add(url);
    candidates.push({ url, kind, score, source });
  };

  const videos = Array.from(document.querySelectorAll("video"));
  const visibleVideos = videos.map((video, index) => {
    const rect = video.getBoundingClientRect();
    const visible = rect.width > 0 && rect.height > 0;
    const area = visible ? rect.width * rect.height : 0;
    const playing = !video.paused && !video.ended;
    return { video, index, area, playing };
  }).sort((a, b) => Number(b.playing) - Number(a.playing) || b.area - a.area);

  for (const [rank, item] of visibleVideos.entries()) {
    const video = item.video;
    // currentSrc is the browser's resolved source and is usually the best direct candidate.
    add(video.currentSrc, "video", 120 - rank, "video.currentSrc");
    add(video.src, "video", 110 - rank, "video.src");
    for (const source of Array.from(video.querySelectorAll("source"))) {
      add(source.src, "video", 100 - rank, "source.src");
    }
  }

  // HLS/DASH players often expose a blob: URL on the <video> element while the real
  // manifest is visible in the frame's Resource Timing buffer.
  let resources = [];
  try {
    resources = performance.getEntriesByType("resource");
  } catch {}

  for (const entry of resources) {
    const url = entry.name || "";
    if (!isPageHttpUrl(url)) continue;
    const lower = url.toLowerCase();
    const mime = String(entry.initiatorType || "").toLowerCase();
    let score = 0;
    let kind = "media";
    // Some custom players proxy HLS manifests through paths such as /proxy/m3u8?d=...
    // and disguise MPEG-TS segments with names like /proxy/segment/v.jpg. Match the
    // manifest route explicitly; never mistake the disguised segment for the playlist.
    if (/\.m3u8(?:$|[?#])/i.test(lower) || /\/(?:proxy\/)?m3u8(?:\/|$|[?#])/i.test(lower)) {
      score = 160;
      kind = "hls";
    } else if (/\.mpd(?:$|[?#])/i.test(lower) || /\/(?:proxy\/)?mpd(?:\/|$|[?#])/i.test(lower)) {
      score = 145;
      kind = "dash";
    } else if (/\/proxy\/segment\//i.test(lower) || /\.(?:ts|m4s|cmfv|cmfa)(?:$|[?#])/i.test(lower)) {
      score = 15;
      kind = "segment";
    } else if (/\.(?:mkv|mp4|m4v|webm|mov|avi|mp3|m4a|aac|ogg|ogv)(?:$|[?#])/i.test(lower)) {
      score = 70;
      kind = "media";
    } else if (mime === "video" || mime === "audio") {
      score = 50;
      kind = "media";
    }
    if (score) add(url, kind, score, "performance.resource");
  }

  candidates.sort((a, b) => b.score - a.score);

  // Titles for naming the file; many HLS/DASH manifests have only generic names.
  const tidy = (value) => (typeof value === "string" ? value.replace(/\s+/g, " ").trim().slice(0, 200) : "");
  const meta = document.querySelector('meta[property="og:title"], meta[name="og:title"]');
  const mainVideo = visibleVideos.length ? visibleVideos[0].video : null;
  return {
    pageUrl: location.href,
    candidates: candidates.slice(0, 12),
    videoCount: videos.length,
    ogTitle: tidy(meta && meta.getAttribute("content")),
    docTitle: tidy(document.title),
    playerTitle: mainVideo
      ? tidy(mainVideo.getAttribute("title") || mainVideo.getAttribute("aria-label") ||
          mainVideo.getAttribute("data-title") || "")
      : "",
  };
}

async function discoverMediaInFrame(tabId, frameId) {
  try {
    const results = await chrome.scripting.executeScript({
      target: { tabId, frameIds: [frameId] },
      func: discoverPageMedia,
    });
    return results && results[0] && results[0].result ? results[0].result : null;
  } catch {
    // Some protected/extension frames cannot be injected into. Keep the old URL fallback.
    return null;
  }
}

function chooseMediaCandidate(discovery, contextSource) {
  const candidates = discovery && Array.isArray(discovery.candidates) ? discovery.candidates : [];
  const isManifest = (item) => item && (item.kind === "hls" || item.kind === "dash") &&
    !isSubtitlePlaylistUrl(item.url);
  const isSegment = (value) => /\/proxy\/segment\//i.test(value || "") || /\.(?:ts|m4s|cmfv|cmfa)(?:$|[?#])/i.test(value || "");

  // If the selected player exposes a direct file (including MKV), use that exact source
  // rather than an unrelated manifest belonging to another player on the same page.
  if (isHttpUrl(contextSource) && !isSegment(contextSource)) {
    const exact = candidates.find((item) => item.url === contextSource);
    return exact || { url: contextSource, kind: "media", source: "selected-video", score: 180 };
  }

  // Blob-based HLS/DASH players need their manifest, not an individual TS/fMP4 segment.
  const manifest = candidates.find(isManifest);
  if (manifest) return manifest;
  return candidates.find((item) => !isSegment(item.url)) || candidates[0] || null;
}

async function getRecentPlaylist(tabId, frameId) {
  const now = Date.now();
  let items = recentPlaylistsByTab.get(tabId) || [];
  if (!items.length && chrome.storage && chrome.storage.session) {
    try {
      const stored = await chrome.storage.session.get(`playlist_tab_${tabId}`);
      items = stored[`playlist_tab_${tabId}`] || [];
    } catch {}
  }
  // Reclassify stored entries too, so stale v1.6 session data cannot select subtitle tracks.
  items = items
    .filter((item) => item && typeof item.url === "string" && now - item.seenAt < PLAYLIST_TTL_MS)
    .map((item) => ({ ...item, priority: getPlaylistPriority(item.url) }))
    .filter((item) => item.priority > 0);
  recentPlaylistsByTab.set(tabId, items);

  // Prefer the newest valid playlist from the clicked frame. Priority is only a tie-breaker:
  // a fresh stream for the current video must beat a higher-ranked stale stream.
  const frameItems = items.filter((item) => item.frameId === frameId);
  const pool = frameItems.length ? frameItems : items;
  pool.sort((a, b) => b.seenAt - a.seenAt || b.priority - a.priority);
  return pool[0] || null;
}

async function getRecentDirectMedia(tabId, frameId) {
  const now = Date.now();
  let items = recentMediaByTab.get(tabId) || [];
  if (!items.length && chrome.storage && chrome.storage.session) {
    try {
      const stored = await chrome.storage.session.get(`media_tab_${tabId}`);
      items = stored[`media_tab_${tabId}`] || [];
    } catch {}
  }
  items = items.filter((item) => item && isHttpUrl(item.url) && now - item.seenAt < MEDIA_TTL_MS);
  recentMediaByTab.set(tabId, items);
  const frameItems = items.filter((item) => item.frameId === frameId);
  const pool = frameItems.length ? frameItems : items;
  return pool[0] || null;
}

function isSegmentCandidate(item) {
  const value = item && item.url || "";
  return item && item.kind === "segment" || /\/proxy\/segment\//i.test(value) ||
    /\.(?:ts|m4s|cmfv|cmfa)(?:$|[?#])/i.test(value);
}

function scoreMediaCandidate(item) {
  let score = Number(item.score) || 0;
  // A source exposed by the actual <video> element is more reliable than an
  // unrelated request elsewhere on the page. Preserve the exact currentSrc choice.
  if (item.preferred) score += 1000;
  if (item.source === "video.currentSrc" || item.source === "selected-video") score += 350;
  if (item.source === "video.src") score += 250;
  if (item.source === "source.src") score += 180;
  if (item.kind === "hls" || item.kind === "dash") score += 100;
  if (item.kind === "media" || item.kind === "video" || item.kind === "audio") score += 70;
  if (item.mime && /^(?:video|audio)\//i.test(item.mime)) score += 45;
  if (item.source === "XHR endpoint") score -= 25;
  if (item.length > 1024 * 1024) score += 20;
  else if (item.length > 0) score += 5;
  // Segment URLs are never useful as a standalone download choice.
  if (isSegmentCandidate(item)) score -= 1000;
  const ageSeconds = Math.max(0, (Date.now() - (Number(item.seenAt) || Date.now())) / 1000);
  score -= Math.min(90, ageSeconds * 0.75);
  return score;
}

async function getMediaCandidates(tabId, frameId, discovery, preferredUrls = [], format = "video") {
  const now = Date.now();
  let stored = recentMediaByTab.get(tabId) || [];
  if (!stored.length && chrome.storage && chrome.storage.session) {
    try {
      const result = await chrome.storage.session.get(`media_tab_${tabId}`);
      stored = result[`media_tab_${tabId}`] || [];
    } catch {}
  }
  const fresh = stored.filter((item) => item && isHttpUrl(item.url) && now - item.seenAt < MEDIA_TTL_MS);
  const frameItems = fresh.filter((item) => item.frameId === frameId);
  // The browser-action popup always starts in the top frame (0), even when the actual
  // player is embedded in another frame. For that request, merge recent candidates from
  // every frame instead of allowing unrelated top-frame requests to hide the player stream.
  const pool = frameId === 0 ? fresh : (frameItems.length ? frameItems : fresh);
  const byUrl = new Map();
  const add = (item) => {
    if (!item || !isHttpUrl(item.url) || isSubtitlePlaylistUrl(item.url)) return;
    const existing = byUrl.get(item.url);
    const next = {
      url: item.url,
      kind: item.kind || (String(item.mime || "").startsWith("audio/") ? "audio" : "media"),
      mime: item.mime || "",
      length: Number(item.length) || 0,
      source: item.source || "browser discovery",
      score: Number(item.score) || 0,
      seenAt: Number(item.seenAt) || now,
      referer: item.referer || "",
      origin: item.origin || "",
      userAgent: item.userAgent || "",
      preferred: preferredUrls.includes(item.url),
    };
    if (!existing) byUrl.set(item.url, next);
    else {
      // Merge network metadata into the page-discovered candidate instead of losing
      // Content-Type/Content-Length merely because Resource Timing found the URL first.
      if (!existing.mime && next.mime) existing.mime = next.mime;
      if (!existing.length && next.length) existing.length = next.length;
      if (next.kind === "hls" || next.kind === "dash") existing.kind = next.kind;
      existing.score = Math.max(existing.score, next.score);
      existing.seenAt = Math.max(existing.seenAt, next.seenAt);
      existing.preferred = existing.preferred || next.preferred;
      if (next.referer) existing.referer = next.referer;
      if (next.origin) existing.origin = next.origin;
      if (next.userAgent) existing.userAgent = next.userAgent;
      if (next.source === "video.currentSrc" || next.source === "response headers") existing.source = next.source;
    }
  };
  for (const item of (discovery && discovery.candidates) || []) add(item);
  for (const item of pool) add(item);
  const playlist = await getRecentPlaylist(tabId, frameId);
  if (playlist) add({ ...playlist, kind: /\.mpd(?:$|[?#])|\/mpd(?:\/|$|[?#])/i.test(playlist.url) ? "dash" : "hls", source: "network manifest" });

  const ranked = [...byUrl.values()]
    .filter((item) => !isSegmentCandidate(item))
    // Ignore tiny direct-media responses (tracking beacons, player thumbnails, partial
    // probes and error payloads). Small HLS/DASH manifests remain valid and are retained.
    .filter((item) => item.kind === "hls" || item.kind === "dash" || !item.length || item.length >= 64 * 1024)
    // Audio-only side requests are not useful choices in the MP4/video picker. Keep them
    // available when the user explicitly chose MP3 extraction. The HLS/DASH manifest itself
    // remains available in either mode, so associated audio renditions are handled by the engine.
    .filter((item) => format !== "video" || !(item.mime && /^audio\//i.test(item.mime)))
    .map((item) => ({ ...item, rank: scoreMediaCandidate(item) }))
    .sort((a, b) => b.rank - a.rank || b.seenAt - a.seenAt);
  return ranked.slice(0, 12);
}

function normalizeMediaKind(candidate) {
  if (!candidate || typeof candidate !== "object") return "media";
  const kind = String(candidate.kind || "").toLowerCase();
  if (["hls", "dash", "media", "video", "audio", "segment"].includes(kind)) return kind;
  const value = String(candidate.url || "");
  if (/\.mpd(?:$|[?#])|\/mpd(?:\/|$|[?#])/i.test(value)) return "dash";
  if (/\.m3u8(?:$|[?#])|\/m3u8(?:\/|$|[?#])/i.test(value)) return "hls";
  return "media";
}

function selectBestMediaCandidate(candidates, preferredUrl = "") {
  if (!Array.isArray(candidates) || !candidates.length) return null;
  if (isHttpUrl(preferredUrl)) {
    const exact = candidates.find((item) => item.url === preferredUrl);
    if (exact) return exact;
    // The browser's clicked source can be absent from the network log; retain it
    // as a direct-media fallback rather than silently choosing another player's stream.
    if (!/\/proxy\/segment\//i.test(preferredUrl) && !/\.(?:ts|m4s|cmfv|cmfa)(?:$|[?#])/i.test(preferredUrl)) {
      return { url: preferredUrl, kind: "media", source: "selected-video", score: 999, rank: 999 };
    }
  }
  return candidates[0] || null;
}

chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  if (!message || !["YTDL_DOWNLOAD_VIDEO", "YTDL_GET_MEDIA_CANDIDATES"].includes(message.type)) return false;
  (async () => {
    try {
      // Popup-originated requests do not have sender.tab. Accept the active tab ID
      // explicitly from the popup while retaining the content-script path.
      const tabId = sender && sender.tab && sender.tab.id != null ? sender.tab.id : message.tabId;
      const frameId = Number.isInteger(sender && sender.frameId) ? sender.frameId :
        (Number.isInteger(message.frameId) ? message.frameId : 0);
      if (!Number.isInteger(tabId)) throw new Error("Could not identify the browser tab.");

      // YouTube players do not expose a downloadable media URL (the <video> uses a blob: URL), so
      // use the same page-URL workflow as the right-click menu: yt-dlp resolves the video itself,
      // names the file from its title and handles playlists exactly as before.
      // The floating button offers MP4 and MP3 explicitly (like the right-click menu); an older
      // content script sends no format and gets video as before.
      const format = message.format === "audio" ? "audio" : "video";

      // Supported extractor sites keep their existing page-URL workflow. Unknown sites
      // return a complete candidate list for the IDM-style picker before any download starts.
      const pageCandidates = [message.pageUrl, sender && sender.url, sender && sender.tab && sender.tab.url];
      const supportedPage = pageCandidates.find(isSupportedUrl);
      if (message.type === "YTDL_GET_MEDIA_CANDIDATES") {
        if (supportedPage) {
          sendResponse({ ok: true, supported: true, candidates: [] });
          return;
        }
        const discovery = await discoverMediaInFrame(tabId, frameId);
        const preferredUrls = [message.currentSrc, ...(Array.isArray(message.sources) ? message.sources : [])]
          .filter(isHttpUrl);
        const candidates = await getMediaCandidates(tabId, frameId, discovery, preferredUrls, format);
        const recommended = selectBestMediaCandidate(candidates, message.currentSrc || preferredUrls[0] || "");
        sendResponse({ ok: true, supported: false, candidates, recommended, title: pickTitle({
          ogTitle: (discovery && discovery.ogTitle) || message.ogTitle,
          tabTitle: sender && sender.tab && sender.tab.title,
          docTitle: (discovery && discovery.docTitle) || message.docTitle || message.videoTitle,
          playerTitle: (discovery && discovery.playerTitle) || message.playerTitle,
        }) });
        return;
      }

      // Known yt-dlp-supported sites should use their page URL, not the universal player
      // scanner. Their extractors understand the page/player and resolve the correct stream
      // (including site-specific audio/video variants, titles and authentication).
      // The universal media scanner is reserved for sites without a dedicated workflow.
      if (supportedPage) {
        if (isYouTubePageUrl(supportedPage) && !youtubePlaylistInfo(supportedPage).hasVideo) {
          throw new Error("Open a YouTube video first, then try again.");
        }
        await sendToApp(prepareYouTubeDownloadUrl(supportedPage, "video"), { format });
        await flashBadge("OK", "#1e8e3e");
        sendResponse({ ok: true });
        return;
      }


      const discovery = await discoverMediaInFrame(tabId, frameId);
      const observedPlaylist = await getRecentPlaylist(tabId, frameId);
      const observedMedia = await getRecentDirectMedia(tabId, frameId);
      const sources = [message.currentSrc, ...(Array.isArray(message.sources) ? message.sources : [])]
        .filter((value) => isHttpUrl(value));
      let candidate = isHttpUrl(message.selectedUrl)
        ? {
            url: message.selectedUrl,
            kind: message.selectedKind || "media",
            source: "user selection",
            score: 999,
            referer: message.referer || "",
            origin: message.origin || "",
            userAgent: message.userAgent || "",
          }
        : null;
      if (!candidate) {
        for (const source of sources) {
          candidate = chooseMediaCandidate(discovery, source);
          if (candidate) break;
        }
      }
      // For players hiding their source, prefer a recent direct media request in the same
      // frame (including MKV), then fall back to the observed HLS/DASH manifest.
      if ((!candidate || !isHttpUrl(candidate.url)) && observedMedia) {
        candidate = { url: observedMedia.url, kind: "media", source: "webRequest" };
      }
      if ((!candidate || !isHttpUrl(candidate.url)) && observedPlaylist) {
        candidate = { url: observedPlaylist.url, kind: /\.mpd(?:$|[?#])|\/mpd(?:\/|$|[?#])/i.test(observedPlaylist.url) ? "dash" : "hls", source: "webRequest", referer: observedPlaylist.referer || "" };
      }
      if (!candidate && discovery) candidate = chooseMediaCandidate(discovery, "");
      const targetUrl = candidate && candidate.url;
      if (!isHttpUrl(targetUrl)) throw new Error("No supported video source was found. Try starting playback first.");
      const pageUrl = (discovery && discovery.pageUrl) || message.pageUrl || sender.url || "";
      let origin = candidate.origin || "";
      let referer = candidate.referer || "";
      try {
        const page = new URL(pageUrl);
        if (page.protocol === "https:") {
          if (!origin) origin = page.origin;
          if (!referer) referer = page.href;
        }
      } catch {}
      const user_agent = candidate.userAgent || "";
      const title = pickTitle({
        ogTitle: (discovery && discovery.ogTitle) || message.ogTitle,
        tabTitle: sender && sender.tab && sender.tab.title,
        docTitle: (discovery && discovery.docTitle) || message.docTitle || message.videoTitle,
        playerTitle: (discovery && discovery.playerTitle) || message.playerTitle,
      });
      // Sites with a dedicated yt-dlp extractor (YouTube, Vimeo, ...) already get correct names.
      const sendTitle = title && !isSupportedUrl(targetUrl);
      await sendToApp(targetUrl, { format, quality: message.quality, folder: message.folder, media_url: true, media_kind: normalizeMediaKind(candidate), referer, origin, ...(user_agent ? { user_agent } : {}), ...(sendTitle ? { title } : {}) });
      await flashBadge("OK", "#1e8e3e");
      sendResponse({ ok: true });
    } catch (error) {
      await flashBadge("!", "#d93025");
      sendResponse({ ok: false, error: error && error.message ? error.message : "Download request failed." });
    }
  })();
  return true;
});

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  try {
    if (info.menuItemId === "ytdownloader-video-mp4" || info.menuItemId === "ytdownloader-video-mp3") {
      const format = info.menuItemId === "ytdownloader-video-mp3" ? "audio" : "video";
      const frameId = Number.isInteger(info.frameId) ? info.frameId : 0;
      const pageCandidates = [info.pageUrl, tab && tab.url, info.frameUrl];
      const supportedPage = pageCandidates.find(isSupportedUrl);
      // On supported services, let yt-dlp's site extractor resolve the page. Do not replace
      // it with a raw media/manifest URL discovered by the generic scanner.
      if (supportedPage) {
        if (isYouTubePageUrl(supportedPage) && !youtubePlaylistInfo(supportedPage).hasVideo) {
          await flashBadge("!", "#d93025");
          return;
        }
        await sendToApp(prepareYouTubeDownloadUrl(supportedPage, "video"), { format });
        await flashBadge("OK", "#1e8e3e");
        return;
      }

      const discovery = tab && Number.isInteger(tab.id)
        ? await discoverMediaInFrame(tab.id, frameId)
        : null;
      const preferredUrls = isHttpUrl(info.srcUrl) ? [info.srcUrl] : [];
      const candidates = tab && Number.isInteger(tab.id)
        ? await getMediaCandidates(tab.id, frameId, discovery, preferredUrls, format)
        : (discovery && discovery.candidates) || [];
      const candidate = selectBestMediaCandidate(candidates, info.srcUrl || "");
      const observedPlaylist = tab && Number.isInteger(tab.id)
        ? await getRecentPlaylist(tab.id, frameId)
        : null;
      const observedMedia = tab && Number.isInteger(tab.id)
        ? await getRecentDirectMedia(tab.id, frameId)
        : null;
      // A webpage URL is not a media URL. Never pass it to yt-dlp's generic extractor as if
      // it were a direct stream; this was the source of misleading Unsupported URL failures.
      const fallbackPage = (observedPlaylist && observedPlaylist.referer) ||
        (observedMedia && observedMedia.referer) || (discovery && discovery.pageUrl) ||
        info.frameUrl || info.pageUrl || (tab && tab.url) || "";
      const targetUrl = candidate && candidate.url;
      if (!isHttpUrl(targetUrl)) {
        await flashBadge("!", "#d93025");
        return;
      }

      // Pass the page's Referer and Origin: some HLS proxy endpoints validate both headers.
      // The desktop bridge validates these fields and only accepts requests from this extension ID.
      let referer = (candidate && candidate.referer) || fallbackPage;
      let origin = (candidate && candidate.origin) || "";
      try {
        const page = new URL(fallbackPage);
        if (page.protocol === "https:" && !origin) origin = page.origin;
      } catch {}
      const user_agent = (candidate && candidate.userAgent) || "";
      const title = pickTitle({
        ogTitle: discovery && discovery.ogTitle,
        tabTitle: tab && tab.title,
        docTitle: discovery && discovery.docTitle,
        playerTitle: discovery && discovery.playerTitle,
      });
      const sendTitle = title && !isSupportedUrl(targetUrl);
      await sendToApp(targetUrl, { format, media_url: true, media_kind: normalizeMediaKind(candidate), referer, origin, ...(user_agent ? { user_agent } : {}), ...(sendTitle ? { title } : {}) });
      await flashBadge("OK", "#1e8e3e");
      return;
    }

    const link = info.linkUrl || info.pageUrl;
    if (!isSupportedUrl(link)) {
      await flashBadge("!", "#d93025");
      return;
    }
    // Existing page/link workflow and explicit playlist selection remain unchanged.
    await sendToApp(prepareYouTubeDownloadUrl(link, "video"));
    await flashBadge("OK", "#1e8e3e");
  } catch {
    await flashBadge("!", "#d93025");
  }
});
