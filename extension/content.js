(() => {
  "use strict";
  const HOST_ID = "__ytdownloader_overlay_host__";
  const BUTTON_LABEL = "Download with YTDownloader";
  // youtube.com and its subdomains (www., m., music.) host the player themselves. youtu.be only
  // redirects, so it never shows a player.
  const IS_YOUTUBE_HOST = /(?:^|\.)youtube\.com$/i.test(location.hostname);
  const attached = new WeakSet();
  const overlays = new Map();
  const cleanups = new Map();
  let host = null;
  let shadow = null;
  let activeVideo = null;
  let raf = 0;

  function ensureHost() {
    if (host && host.isConnected) return;
    host = document.createElement("div");
    host.id = HOST_ID;
    host.style.cssText = "all:initial;position:fixed;inset:0;z-index:2147483647;pointer-events:none;";
    shadow = host.attachShadow({ mode: "open" });
    const style = document.createElement("style");
    style.textContent = `
      .ytdl-button { position:fixed; display:none; pointer-events:auto; border:1px solid rgba(255,255,255,.28);
        border-radius:7px; padding:8px 11px; color:#fff; background:#d9272e; font:600 12px/1.2 Arial,sans-serif;
        box-shadow:0 2px 10px rgba(0,0,0,.38); cursor:pointer; white-space:nowrap; z-index:2147483647; }
      .ytdl-button:hover { background:#b91f26; }
      .ytdl-button:disabled { opacity:.7; cursor:wait; }
      .ytdl-toast { position:fixed; right:16px; bottom:16px; padding:9px 12px; border-radius:7px;
        background:#202124; color:white; font:13px Arial,sans-serif; box-shadow:0 2px 10px #0006; display:none; }
    `;
    shadow.append(style);
    const toast = document.createElement("div");
    toast.className = "ytdl-toast";
    shadow.append(toast);
    hostParent().append(host);
  }

  // Normally the overlay lives on <html>. Elements in fullscreen are drawn in the browser's top
  // layer, so on YouTube the overlay moves into the fullscreen element while it is fullscreen.
  function hostParent() {
    if (IS_YOUTUBE_HOST) {
      const fullscreen = document.fullscreenElement;
      if (fullscreen && !(fullscreen instanceof HTMLVideoElement) && fullscreen.appendChild) return fullscreen;
    }
    return document.documentElement;
  }

  function relocateHost() {
    if (!host || !host.isConnected) return;
    const parent = hostParent();
    if (host.parentNode !== parent) parent.append(host);
  }

  function showToast(message, error = false) {
    ensureHost();
    const toast = shadow.querySelector(".ytdl-toast");
    toast.textContent = message;
    toast.style.background = error ? "#a51d24" : "#202124";
    toast.style.display = "block";
    clearTimeout(showToast.timer);
    showToast.timer = setTimeout(() => { toast.style.display = "none"; }, 2800);
  }

  function isVisible(video) {
    if (!video.isConnected) return false;
    const rect = video.getBoundingClientRect();
    const style = getComputedStyle(video);
    return rect.width >= 80 && rect.height >= 45 && style.display !== "none" &&
      style.visibility !== "hidden" && Number(style.opacity || 1) > 0;
  }

  // ---- YouTube ----------------------------------------------------------------------------
  // YouTube draws its own controls in sibling layers on top of <video>, so the video element is
  // never :hover and its player container is what must be tracked. The video element itself is
  // not touched or wrapped: the button stays in this extension's own overlay.
  const YT_NOT_MAIN_PLAYER =
    "ytd-video-preview, ytd-miniplayer, ytd-thumbnail, ytd-moving-thumbnail-renderer, " +
    "ytd-rich-item-renderer, ytd-grid-video-renderer, ytd-compact-video-renderer, " +
    "ytd-video-renderer, ytd-playlist-panel-video-renderer";

  function isYouTubeVideoPage() {
    const path = location.pathname;
    return path === "/watch" || /^\/(?:shorts|live|embed|v)\/[^/]+/.test(path);
  }

  // null  -> not a YouTube page/player we handle differently
  // {show:false} -> a video element that must not get a button (hover preview, miniplayer, ...)
  function youTubeInfo(video) {
    if (!IS_YOUTUBE_HOST) return null;
    if (!isYouTubeVideoPage()) return { show: false };
    if (video.closest(YT_NOT_MAIN_PLAYER)) return { show: false };
    const container = video.closest(".html5-video-player") || video.closest("#movie_player");
    if (!container) return { show: false };
    // Shorts keep several players in a list; only the active one is the video being watched.
    const reel = video.closest("ytd-reel-video-renderer");
    if (reel && !reel.hasAttribute("is-active")) return { show: false };
    const classes = container.classList;
    return {
      show: true,
      container,
      controlsVisible: !classes.contains("ytp-autohide") && !classes.contains("ytp-hide-controls"),
      hovering: container.matches(":hover"),
    };
  }

  function positionButton(video, button) {
    const yt = youTubeInfo(video);
    if (yt && !yt.show) { button.style.display = "none"; return; }
    if (!isVisible(video)) { button.style.display = "none"; return; }
    const playing = !video.paused && !video.ended;
    const overButton = button.matches(":hover");
    let rect;
    if (yt) {
      // Follow YouTube's own controls: visible while paused, while the pointer is over the
      // player or the button, and while YouTube is showing its control bar.
      if (playing && !yt.controlsVisible && !yt.hovering && !overButton) { button.style.display = "none"; return; }
      rect = yt.container.getBoundingClientRect();
    } else {
      const hovering = video.matches(":hover") || overButton;
      if (!playing && !hovering && activeVideo !== video) { button.style.display = "none"; return; }
      rect = video.getBoundingClientRect();
    }
    button.style.display = "block";
    let left;
    if (yt) {
      const width = button.offsetWidth || 90;
      left = Math.max(6, Math.min(window.innerWidth - width - 6, rect.right - width - 14));
    } else {
      left = Math.max(6, Math.min(window.innerWidth - 190, rect.right - 154));
    }
    const top = Math.max(6, rect.top + (yt ? 14 : 10));
    button.style.left = `${left}px`;
    button.style.top = `${top}px`;
  }

  function schedulePosition() {
    if (raf) return;
    raf = requestAnimationFrame(() => {
      raf = 0;
      for (const [video, button] of overlays) {
        if (!video.isConnected) { detach(video, button); continue; }
        positionButton(video, button);
      }
    });
  }

  function tidy(value) {
    return typeof value === "string" ? value.replace(/\s+/g, " ").trim().slice(0, 200) : "";
  }

  // Titles the desktop app can use to name the file when the media URL itself is generic
  // (master.m3u8, index.m3u8, ...). Priority: og:title, document.title, then the player's own title.
  function collectTitles(video) {
    const meta = document.querySelector('meta[property="og:title"], meta[name="og:title"]');
    return {
      ogTitle: tidy(meta && meta.getAttribute("content")),
      docTitle: tidy(document.title),
      playerTitle: tidy(video.getAttribute("title") || video.getAttribute("aria-label") ||
        video.getAttribute("data-title") || ""),
    };
  }

  async function download(video, button) {
    if (button.disabled) return;
    button.disabled = true;
    button.textContent = "Sending…";
    const titles = collectTitles(video);
    const payload = {
      type: "YTDL_DOWNLOAD_VIDEO",
      currentSrc: video.currentSrc || video.src || "",
      sources: Array.from(video.querySelectorAll("source")).map((s) => s.src).filter(Boolean),
      pageUrl: location.href,
      videoTitle: titles.ogTitle || titles.docTitle || titles.playerTitle,
      ...titles,
    };
    try {
      const result = await chrome.runtime.sendMessage(payload);
      if (!result || !result.ok) throw new Error((result && result.error) || "Could not find a downloadable video source.");
      showToast("Sent to YTDownloader");
      button.textContent = "Sent ✓";
      setTimeout(() => { button.textContent = "Download"; }, 1800);
    } catch (error) {
      showToast(error && error.message ? error.message : "Could not contact YTDownloader.", true);
      button.textContent = "Try again";
    } finally {
      button.disabled = false;
    }
  }

  function attach(video) {
    if (!(video instanceof HTMLVideoElement) || attached.has(video)) return;
    attached.add(video);
    ensureHost();
    const button = document.createElement("button");
    button.className = "ytdl-button";
    button.type = "button";
    button.textContent = "Download";
    button.title = BUTTON_LABEL;
    button.addEventListener("pointerdown", (event) => { event.preventDefault(); event.stopPropagation(); }, true);
    button.addEventListener("click", (event) => {
      event.preventDefault(); event.stopPropagation();
      void download(video, button);
    }, true);
    shadow.append(button);
    overlays.set(video, button);
    const controller = new AbortController();
    const listen = (name, handler) => video.addEventListener(name, handler, { signal: controller.signal });
    listen("play", () => { activeVideo = video; schedulePosition(); });
    listen("pause", schedulePosition);
    listen("ended", schedulePosition);
    listen("mouseenter", () => { activeVideo = video; schedulePosition(); });
    listen("mouseleave", () => { if (video.paused || video.ended) activeVideo = null; schedulePosition(); });
    let resizeObserver = null;
    if (typeof ResizeObserver !== "undefined") {
      resizeObserver = new ResizeObserver(schedulePosition);
      resizeObserver.observe(video);
    }
    cleanups.set(video, () => { controller.abort(); if (resizeObserver) resizeObserver.disconnect(); });
    positionButton(video, button);
  }

  // The player was removed or replaced: drop its button and listeners. If the same element is
  // re-inserted later, the MutationObserver attaches it again from scratch.
  function detach(video, button) {
    button.remove();
    overlays.delete(video);
    attached.delete(video);
    const cleanup = cleanups.get(video);
    cleanups.delete(video);
    if (cleanup) cleanup();
    if (activeVideo === video) activeVideo = null;
  }

  function scan(root = document) {
    if (root instanceof HTMLVideoElement) attach(root);
    if (root.querySelectorAll) root.querySelectorAll("video").forEach(attach);
  }

  scan();
  const observer = new MutationObserver((records) => {
    for (const record of records) for (const node of record.addedNodes) scan(node);
    schedulePosition();
  });
  observer.observe(document.documentElement, { childList: true, subtree: true });
  window.addEventListener("scroll", schedulePosition, true);
  window.addEventListener("resize", schedulePosition, true);
  document.addEventListener("play", (event) => {
    if (event.target instanceof HTMLVideoElement) { activeVideo = event.target; schedulePosition(); }
  }, true);
  // Keep the button aligned with moving/resizing players while playback is active.
  setInterval(() => {
    if (IS_YOUTUBE_HOST ? overlays.size > 0 :
        [...overlays.keys()].some((video) => !video.paused && !video.ended)) schedulePosition();
  }, 350);

  if (IS_YOUTUBE_HOST) {
    // YouTube is a single-page app: moving between videos does not reload this script. These
    // events (and the MutationObserver above) re-scan for the possibly replaced <video> element.
    const rescan = () => { scan(); schedulePosition(); };
    for (const name of ["yt-navigate-start", "yt-navigate-finish", "yt-page-data-updated", "popstate"]) {
      window.addEventListener(name, rescan, true);
    }
    // Late-created players that no mutation reported (e.g. moved between containers).
    setInterval(() => { if (isYouTubeVideoPage()) scan(); }, 2000);
    // Show the control bar's state changes (autohide) without waiting for the next poll.
    window.addEventListener("mousemove", schedulePosition, { capture: true, passive: true });
    document.addEventListener("fullscreenchange", () => { relocateHost(); schedulePosition(); });
  }
})();
