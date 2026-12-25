(() => {
  "use strict";
  const HOST_ID = "__ytdownloader_overlay_host__";
  const BUTTON_LABEL = "Download with YTDownloader";
  const MAIN_LABEL = "Download ▾";
  const FORMAT_OPTIONS = [
    ["video", "MP4", "Download video (MP4)"],
    ["audio", "MP3", "Download audio only (MP3)"],
  ];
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
      .ytdl-button { position:fixed; display:none; pointer-events:auto; white-space:nowrap; z-index:2147483647; }
      .ytdl-main { border:1px solid rgba(255,255,255,.28); border-radius:7px; padding:8px 11px; color:#fff;
        background:#d9272e; font:600 12px/1.2 Arial,sans-serif; box-shadow:0 2px 10px rgba(0,0,0,.38);
        cursor:pointer; white-space:nowrap; }
      .ytdl-main:hover, .ytdl-button.open .ytdl-main { background:#b91f26; }
      .ytdl-main:disabled { opacity:.7; cursor:wait; }
      .ytdl-menu { position:absolute; top:calc(100% + 4px); right:0; min-width:100%; display:none;
        flex-direction:column; background:#202124; border:1px solid rgba(255,255,255,.2); border-radius:7px;
        box-shadow:0 4px 14px rgba(0,0,0,.5); overflow:hidden; }
      .ytdl-button.open .ytdl-menu { display:flex; }
      .ytdl-opt { border:0; background:transparent; color:#fff; text-align:left; padding:9px 14px;
        font:600 12px/1.2 Arial,sans-serif; cursor:pointer; white-space:nowrap; }
      .ytdl-opt:hover { background:#d9272e; }
      .ytdl-opt:disabled { opacity:.6; cursor:wait; }
      .ytdl-picker-backdrop { position:fixed; inset:0; z-index:2147483647; pointer-events:auto; display:flex;
        align-items:center; justify-content:center; padding:18px; background:rgba(0,0,0,.58); font-family:Arial,sans-serif; }
      .ytdl-picker { width:min(520px, calc(100vw - 36px)); max-height:min(680px, calc(100vh - 36px)); overflow:auto;
        color:#f5f5f5; background:#202124; border:1px solid #555; border-radius:12px; box-shadow:0 16px 55px #0009; padding:18px; }
      .ytdl-picker-head { display:flex; align-items:center; justify-content:space-between; gap:12px; margin-bottom:7px; }
      .ytdl-picker-title { font-size:17px; font-weight:700; }
      .ytdl-picker-sub { color:#b8b8b8; font-size:12px; margin-bottom:14px; }
      .ytdl-picker-close { border:0; background:transparent; color:#ddd; font-size:22px; cursor:pointer; padding:2px 7px; }
      .ytdl-candidates { display:flex; flex-direction:column; gap:7px; }
      .ytdl-candidate { display:flex; width:100%; flex-direction:column; gap:4px; text-align:left; color:#eee; background:#2b2c30;
        border:1px solid #48494d; border-radius:8px; padding:11px; cursor:pointer; }
      .ytdl-candidate.selected { border:2px solid #e3343c; padding:10px; background:#382629; }
      .ytdl-candidate-name { font-size:13px; font-weight:700; }
      .ytdl-candidate-meta { font-size:11px; color:#bdbdbd; overflow-wrap:anywhere; }
      .ytdl-picker-actions { display:flex; justify-content:flex-end; gap:8px; margin-top:15px; }
      .ytdl-picker-actions button { border:0; border-radius:7px; padding:9px 13px; font-size:12px; font-weight:700; cursor:pointer; }
      .ytdl-picker-cancel { color:#eee; background:#45464a; }
      .ytdl-picker-download { color:white; background:#d9272e; }
      .ytdl-picker-download:disabled { opacity:.5; cursor:wait; }
      .ytdl-picker-empty { color:#ddd; font-size:13px; padding:14px 4px; }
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

  function hideButton(button) {
    button.style.display = "none";
    setMenuOpen(button, false);
  }

  function positionButton(video, button) {
    const yt = youTubeInfo(video);
    if (yt && !yt.show) { hideButton(button); return; }
    if (!isVisible(video)) { hideButton(button); return; }
    const playing = !video.paused && !video.ended;
    const overButton = button.matches(":hover") || button.classList.contains("open");
    let rect;
    if (yt) {
      // Follow YouTube's own controls: visible while paused, while the pointer is over the
      // player or the button, and while YouTube is showing its control bar.
      if (playing && !yt.controlsVisible && !yt.hovering && !overButton) { hideButton(button); return; }
      rect = yt.container.getBoundingClientRect();
    } else {
      const hovering = video.matches(":hover") || overButton;
      if (!playing && !hovering && activeVideo !== video) { hideButton(button); return; }
      rect = video.getBoundingClientRect();
    }
    button.style.display = "block";
    let left;
    if (yt) {
      const width = button.offsetWidth || 90;
      left = Math.max(6, Math.min(window.innerWidth - width - 6, rect.right - width - 14));
    } else {
      // Same right edge as the single button had (68px in from the video's right side).
      const width = button.offsetWidth || 86;
      left = Math.max(6, Math.min(window.innerWidth - width - 6, rect.right - 68 - width));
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

  function formatBytes(value) {
    const bytes = Number(value) || 0;
    if (bytes <= 0) return "Size unknown";
    const units = ["B", "KB", "MB", "GB", "TB"];
    const index = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
    return `${(bytes / Math.pow(1024, index)).toFixed(index ? 1 : 0)} ${units[index]}`;
  }

  function candidateDescription(candidate) {
    const kind = candidate.kind === "hls" ? "HLS stream" : candidate.kind === "dash" ? "DASH stream" :
      candidate.kind === "audio" || String(candidate.mime || "").startsWith("audio/") ? "Audio" : "Video / media";
    const details = [kind, candidate.preferred ? "Player source" : (candidate.source || "Browser detected"),
      candidate.mime || "MIME unknown", formatBytes(candidate.length)];
    try { details.push(new URL(candidate.url).hostname); } catch {}
    return details.join(" · ");
  }

  async function submitDownload(video, group, format, selected, quality = null) {
    const main = group.querySelector(".ytdl-main");
    const titles = collectTitles(video);
    const payload = {
      type: "YTDL_DOWNLOAD_VIDEO",
      currentSrc: video.currentSrc || video.src || "",
      sources: Array.from(video.querySelectorAll("source")).map((s) => s.src).filter(Boolean),
      pageUrl: location.href,
      format,
      ...(quality ? { quality } : {}),
      selectedUrl: selected && selected.url,
      selectedKind: selected && selected.kind,
      videoTitle: titles.ogTitle || titles.docTitle || titles.playerTitle,
      ...titles,
    };
    main.disabled = true;
    main.textContent = "Sending…";
    try {
      const result = await chrome.runtime.sendMessage(payload);
      if (!result || !result.ok) throw new Error((result && result.error) || "Could not start the download.");
      showToast("Sent to YTDownloader");
      main.textContent = "Sent ✓";
      setTimeout(() => { main.textContent = MAIN_LABEL; }, 1800);
    } catch (error) {
      showToast(error && error.message ? error.message : "Could not contact YTDownloader.", true);
      main.textContent = "Try again";
      setTimeout(() => { main.textContent = MAIN_LABEL; }, 2500);
    } finally {
      main.disabled = false;
    }
  }

  function showMediaPicker(video, group, format, result) {
    const previous = shadow.querySelector(".ytdl-picker-backdrop");
    if (previous) previous.remove();
    const backdrop = document.createElement("div");
    backdrop.className = "ytdl-picker-backdrop";
    const panel = document.createElement("section");
    panel.className = "ytdl-picker";
    panel.setAttribute("role", "dialog");
    panel.setAttribute("aria-modal", "true");
    const head = document.createElement("div");
    head.className = "ytdl-picker-head";
    const heading = document.createElement("div");
    heading.className = "ytdl-picker-title";
    heading.textContent = "Choose a media source";
    const close = document.createElement("button");
    close.className = "ytdl-picker-close";
    close.type = "button";
    close.textContent = "×";
    close.title = "Close";
    close.addEventListener("click", () => backdrop.remove());
    head.append(heading, close);
    const subtitle = document.createElement("div");
    subtitle.className = "ytdl-picker-sub";
    subtitle.textContent = `${result.candidates.length} useful source${result.candidates.length === 1 ? "" : "s"} detected · ${format === "audio" ? "Audio extraction" : "Video download"}`;
    const qualityRow = document.createElement("label");
    qualityRow.style.cssText = "display:flex;align-items:center;justify-content:space-between;gap:12px;margin:0 0 12px;color:#ddd;font:12px Arial,sans-serif;";
    qualityRow.textContent = "Maximum video quality";
    const qualitySelect = document.createElement("select");
    qualitySelect.style.cssText = "min-width:150px;padding:7px 9px;border:1px solid #555;border-radius:6px;background:#303136;color:#fff;font:12px Arial,sans-serif;";
    for (const [value, label] of [["best", "Best available"], ["1080", "Up to 1080p"], ["720", "Up to 720p"]]) {
      const option = document.createElement("option");
      option.value = value;
      option.textContent = label;
      qualitySelect.append(option);
    }
    qualityRow.append(qualitySelect);
    const list = document.createElement("div");
    list.className = "ytdl-candidates";
    const candidates = result.candidates;
    let selectedIndex = candidates.length ? 0 : -1;
    const rows = [];
    const updateSelection = () => rows.forEach((row, index) => {
      row.classList.toggle("selected", index === selectedIndex);
      row.setAttribute("aria-pressed", index === selectedIndex ? "true" : "false");
    });
    candidates.forEach((candidate, index) => {
      const row = document.createElement("button");
      row.type = "button";
      row.className = "ytdl-candidate";
      const name = document.createElement("span");
      name.className = "ytdl-candidate-name";
      name.textContent = `${index === 0 ? "Recommended · " : ""}${candidate.kind === "hls" ? "HLS stream" : candidate.kind === "dash" ? "MPEG-DASH stream" : "Direct media"}`;
      const meta = document.createElement("span");
      meta.className = "ytdl-candidate-meta";
      meta.textContent = candidateDescription(candidate);
      row.append(name, meta);
      row.addEventListener("click", () => { selectedIndex = index; updateSelection(); });
      rows.push(row);
      list.append(row);
    });
    if (!candidates.length) {
      const empty = document.createElement("div");
      empty.className = "ytdl-picker-empty";
      empty.textContent = "No downloadable media response was detected yet. Start or resume playback, wait a moment, then try again.";
      list.append(empty);
    }
    updateSelection();
    const actions = document.createElement("div");
    actions.className = "ytdl-picker-actions";
    const cancel = document.createElement("button");
    cancel.className = "ytdl-picker-cancel";
    cancel.type = "button";
    cancel.textContent = "Cancel";
    cancel.addEventListener("click", () => backdrop.remove());
    const downloadButton = document.createElement("button");
    downloadButton.className = "ytdl-picker-download";
    downloadButton.type = "button";
    downloadButton.textContent = format === "audio" ? "Download audio" : "Download video";
    downloadButton.disabled = selectedIndex < 0;
    downloadButton.addEventListener("click", () => {
      const selected = candidates[selectedIndex];
      if (!selected) return;
      backdrop.remove();
      void submitDownload(video, group, format, selected, qualitySelect.value);
    });
    actions.append(cancel, downloadButton);
    panel.append(head, subtitle, qualityRow, list, actions);
    backdrop.append(panel);
    backdrop.addEventListener("click", (event) => { if (event.target === backdrop) backdrop.remove(); });
    shadow.append(backdrop);
    close.focus();
  }

  async function download(video, group, option) {
    const format = option.dataset.format === "audio" ? "audio" : "video";
    const titles = collectTitles(video);
    const request = {
      type: "YTDL_GET_MEDIA_CANDIDATES",
      currentSrc: video.currentSrc || video.src || "",
      sources: Array.from(video.querySelectorAll("source")).map((s) => s.src).filter(Boolean),
      pageUrl: location.href,
      format,
      videoTitle: titles.ogTitle || titles.docTitle || titles.playerTitle,
      ...titles,
    };
    const main = group.querySelector(".ytdl-main");
    main.disabled = true;
    main.textContent = "Scanning…";
    try {
      const result = await chrome.runtime.sendMessage(request);
      if (!result || !result.ok) throw new Error((result && result.error) || "Could not detect media sources.");
      // Dedicated yt-dlp extractors retain their existing one-click workflow and playlist support.
      if (result.supported) {
        await submitDownload(video, group, format, null);
        return;
      }
      showMediaPicker(video, group, format, result);
    } catch (error) {
      showToast(error && error.message ? error.message : "Could not scan this page.", true);
    } finally {
      main.disabled = false;
      main.textContent = MAIN_LABEL;
    }
  }

  function setMenuOpen(button, open) {
    button.classList.toggle("open", open);
    const main = button.querySelector(".ytdl-main");
    if (main) main.setAttribute("aria-expanded", open ? "true" : "false");
  }

  function closeMenus() {
    for (const button of overlays.values()) setMenuOpen(button, false);
  }

  function attach(video) {
    if (!(video instanceof HTMLVideoElement) || attached.has(video)) return;
    attached.add(video);
    ensureHost();
    // One button with a dropdown of two explicit choices, like the right-click menu: MP4 (video)
    // and MP3 (audio only). They do not depend on the format last selected in the desktop app.
    const button = document.createElement("div");
    button.className = "ytdl-button";
    button.title = BUTTON_LABEL;
    const main = document.createElement("button");
    main.className = "ytdl-main";
    main.type = "button";
    main.textContent = MAIN_LABEL;
    main.setAttribute("aria-haspopup", "menu");
    main.setAttribute("aria-expanded", "false");
    const menu = document.createElement("div");
    menu.className = "ytdl-menu";
    menu.setAttribute("role", "menu");
    const swallow = (event) => { event.preventDefault(); event.stopPropagation(); };
    main.addEventListener("pointerdown", swallow, true);
    main.addEventListener("click", (event) => {
      swallow(event);
      if (main.disabled) return;
      const wasOpen = button.classList.contains("open");
      closeMenus();
      if (!wasOpen) setMenuOpen(button, true);
    }, true);
    for (const [format, label, hint] of FORMAT_OPTIONS) {
      const option = document.createElement("button");
      option.className = "ytdl-opt";
      option.type = "button";
      option.setAttribute("role", "menuitem");
      option.dataset.format = format;
      option.textContent = label;
      option.title = hint;
      option.addEventListener("pointerdown", swallow, true);
      option.addEventListener("click", (event) => {
        swallow(event);
        setMenuOpen(button, false);
        void download(video, button, option);
      }, true);
      menu.append(option);
    }
    button.append(main, menu);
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
  // Close an open dropdown on an outside click, Escape, or when the tab loses focus.
  document.addEventListener("pointerdown", (event) => {
    if (host && event.composedPath && event.composedPath().includes(host)) return;
    closeMenus();
  }, true);
  document.addEventListener("keydown", (event) => { if (event.key === "Escape") closeMenus(); }, true);
  window.addEventListener("blur", closeMenus);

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
