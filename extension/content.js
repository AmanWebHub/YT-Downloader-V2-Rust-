(() => {
  "use strict";
  const HOST_ID = "__ytdownloader_overlay_host__";
  const BUTTON_LABEL = "Download with YTDownloader";
  const attached = new WeakSet();
  const overlays = new Map();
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
    document.documentElement.append(host);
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

  function positionButton(video, button) {
    if (!isVisible(video)) { button.style.display = "none"; return; }
    const rect = video.getBoundingClientRect();
    const playing = !video.paused && !video.ended;
    const hovering = video.matches(":hover") || button.matches(":hover");
    if (!playing && !hovering && activeVideo !== video) { button.style.display = "none"; return; }
    button.style.display = "block";
    const left = Math.max(6, Math.min(window.innerWidth - 190, rect.right - 154));
    const top = Math.max(6, rect.top + 10);
    button.style.left = `${left}px`;
    button.style.top = `${top}px`;
  }

  function schedulePosition() {
    if (raf) return;
    raf = requestAnimationFrame(() => {
      raf = 0;
      for (const [video, button] of overlays) positionButton(video, button);
    });
  }

  async function download(video, button) {
    if (button.disabled) return;
    button.disabled = true;
    button.textContent = "Sending…";
    const payload = {
      type: "YTDL_DOWNLOAD_VIDEO",
      currentSrc: video.currentSrc || video.src || "",
      sources: Array.from(video.querySelectorAll("source")).map((s) => s.src).filter(Boolean),
      pageUrl: location.href,
      videoTitle: document.title || "",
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
    video.addEventListener("play", () => { activeVideo = video; schedulePosition(); });
    video.addEventListener("pause", schedulePosition);
    video.addEventListener("ended", schedulePosition);
    video.addEventListener("mouseenter", () => { activeVideo = video; schedulePosition(); });
    video.addEventListener("mouseleave", () => { if (video.paused || video.ended) activeVideo = null; schedulePosition(); });
    if (typeof ResizeObserver !== "undefined") {
      const observer = new ResizeObserver(schedulePosition);
      observer.observe(video);
    }
    positionButton(video, button);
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
    if ([...overlays.keys()].some((video) => !video.paused && !video.ended)) schedulePosition();
  }, 350);
})();
