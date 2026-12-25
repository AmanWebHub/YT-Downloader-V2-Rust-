const $ = (id) => document.getElementById(id);
const dot = $("dot");
const statusText = $("status");
const pageText = $("page");
const sendButton = $("send");
const message = $("message");
const qualityRow = $("quality-row");
const qualitySelect = $("quality");
const playlistRow = $("playlist-row");
const playlistVideoButton = $("playlist-video");
const playlistAllButton = $("playlist-all");
const folderBox = $("folder-box");
const browseButton = $("browse");
const recentSelect = $("recent");
const resetButton = $("reset");
const formatButtons = { video: $("fmt-video"), audio: $("fmt-audio") };

const MAX_RECENT = 5;
const choice = { format: "video" };
let settings = null;
let recent = [];
// The folder this download will go to. It is the default for the format until the user picks
// something else (Browse, Recent or a common folder).
let folder = "";
let customChosen = false;
let link = ""; // the page the popup was opened on (updated if the tab changes)
let isUsable = false;
let onSupportedSite = false;
let playlistMode = "video"; // video | playlist
let playlistChoiceAvailable = false;

function say(text, kind = "") {
  message.textContent = text;
  message.className = kind;
}

const normal = (path) => path.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
const samePath = (a, b) => !!a && !!b && normal(a) === normal(b);

function defaultPath(format) {
  return settings && settings.defaults ? settings.defaults[format] || "" : "";
}

// ---- recent folders (chrome.storage, with localStorage as a fallback) ----
async function loadRecents() {
  try {
    if (chrome.storage && chrome.storage.local) {
      const data = await chrome.storage.local.get("recentFolders");
      if (Array.isArray(data.recentFolders)) return data.recentFolders;
    }
  } catch {}
  try {
    const saved = JSON.parse(localStorage.getItem("recentFolders") || "[]");
    return Array.isArray(saved) ? saved : [];
  } catch {
    return [];
  }
}

async function saveRecents(list) {
  try {
    if (chrome.storage && chrome.storage.local) await chrome.storage.local.set({ recentFolders: list });
  } catch {}
  try {
    localStorage.setItem("recentFolders", JSON.stringify(list));
  } catch {}
}

async function rememberFolder(path) {
  recent = [path, ...recent.filter((p) => !samePath(p, path))].slice(0, MAX_RECENT);
  await saveRecents(recent);
}

// The last folders the app reported, so the box can still show a path when the app is closed.
async function loadCachedSettings() {
  try {
    if (chrome.storage && chrome.storage.local) {
      const data = await chrome.storage.local.get("lastSettings");
      if (data.lastSettings && data.lastSettings.defaults) return data.lastSettings;
    }
  } catch {}
  try {
    const saved = JSON.parse(localStorage.getItem("lastSettings") || "null");
    return saved && saved.defaults ? saved : null;
  } catch {
    return null;
  }
}

async function saveCachedSettings(data) {
  const value = { defaults: data.defaults, folders: data.folders || [] };
  try {
    if (chrome.storage && chrome.storage.local) await chrome.storage.local.set({ lastSettings: value });
  } catch {}
  try {
    localStorage.setItem("lastSettings", JSON.stringify(value));
  } catch {}
}

// ---- the Save to box ----
function showFolder() {
  if (!folder) return;
  folderBox.value = folder;
  folderBox.title = folder;
  folderBox.scrollLeft = folderBox.scrollWidth; // show the end of a long path
  resetButton.hidden = !customChosen;
}

function chooseFolder(path) {
  if (!path) return;
  customChosen = !samePath(path, defaultPath(choice.format));
  folder = customChosen ? path : defaultPath(choice.format);
  showFolder();
}

function useDefaultFolder() {
  customChosen = false;
  folder = defaultPath(choice.format);
  showFolder();
}

function buildRecentList() {
  const standard = [defaultPath("video"), defaultPath("audio")];
  const used = recent.filter((p) => !standard.some((s) => samePath(s, p)));

  recentSelect.textContent = "";
  const placeholder = document.createElement("option");
  placeholder.value = "";
  placeholder.textContent = "Recent folders…";
  recentSelect.appendChild(placeholder);
  for (const path of used) {
    const option = document.createElement("option");
    option.value = path;
    option.textContent = path.split(/[\\/]+/).filter(Boolean).slice(-2).join("\\");
    option.title = path;
    recentSelect.appendChild(option);
  }
  recentSelect.hidden = used.length === 0;
}

function setFormat(format) {
  choice.format = format;
  for (const [key, button] of Object.entries(formatButtons)) {
    button.classList.toggle("on", key === format);
  }
  qualityRow.hidden = format === "audio";
  if (!customChosen) {
    folder = defaultPath(format); // the default follows the format (Video <-> Music)
    showFolder();
  }
}

// Opens the Windows folder window. Chrome closes this popup as soon as that window takes focus;
// the app keeps the choice for a minute and the popup shows it again when it is reopened.
async function browse() {
  browseButton.disabled = true;
  say("Choose a folder in the Windows window…");
  try {
    const path = await pickFolder(folder, videoKey(link));
    if (path) {
      chooseFolder(path);
      say("");
    } else {
      say("No folder was chosen.");
    }
  } catch (error) {
    say(error.message, "error");
  }
  browseButton.disabled = false;
}

function setPlaylistMode(mode) {
  playlistMode = mode;
  playlistVideoButton.classList.toggle("on", mode === "video");
  playlistAllButton.classList.toggle("on", mode === "playlist");
  updateSendButton();
}

function updateSendButton() {
  sendButton.textContent = playlistMode === "playlist" ? "Download entire playlist" : (choice.format === "audio" ? "Download MP3 audio" : "Download video");
  sendButton.disabled = !(isUsable && /^https?:\/\//i.test(link) && !!folder);
}

function refreshPage(title) {
  onSupportedSite = isSupportedUrl(link);
  const playlist = youtubePlaylistInfo(link);
  playlistChoiceAvailable = !!playlist.isVideoWithPlaylist;
  playlistRow.hidden = !playlistChoiceAvailable;
  if (playlist.isPlaylistOnly) {
    playlistMode = "playlist";
    playlistRow.hidden = true;
    pageText.textContent = (title || "YouTube playlist") + " · Playlist";
  } else {
    if (!playlistChoiceAvailable) playlistMode = "video";
    pageText.textContent = onSupportedSite
      ? title || link
      : "Open a video page on a supported site (YouTube, Facebook, Instagram, TikTok, X, Vimeo and more).";
  }
  playlistVideoButton.classList.toggle("on", playlistMode === "video");
  playlistAllButton.classList.toggle("on", playlistMode === "playlist");
  updateSendButton();
}

async function init() {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  link = tab && tab.url ? tab.url : "";
  refreshPage(tab && tab.title);

  const ping = await pingApp();
  const running = ping !== null;
  const outdated = running && !(ping.api >= EXPECTED_API);
  dot.className = "dot " + (running && !outdated ? "ok" : "bad");
  statusText.textContent = !running
    ? "YTDownloader isn't running"
    : outdated
      ? "YTDownloader is running, but it's an old version"
      : "YTDownloader is running";

  recent = await loadRecents();
  const cached = await loadCachedSettings();

  // `settings` is only trusted when the app is current and answered properly.
  let problem = "";
  if (!running) {
    problem = "Open the YTDownloader app, then reopen this popup.";
  } else if (outdated) {
    problem =
      "The running YTDownloader is older than this extension. Quit it (right-click its tray icon, then Quit), start the new build, and reopen this popup.";
  } else {
    const result = await getSettings();
    if (result.data && result.data.defaults) {
      settings = result.data;
      saveCachedSettings(settings);
    } else {
      problem = result.data
        ? "The running YTDownloader doesn't report its default folders, so it's an old version. Quit it from the tray icon and start the new build."
        : `Could not read the app's settings (${result.error}).`;
    }
  }
  const usable = !!settings;
  isUsable = usable;
  if (!usable && cached) settings = cached; // only to show the last known folders
  if (problem) say(problem, "error");

  // Format and quality start from what the app currently has. The folder always starts at the
  // default for the format, unless a folder was just chosen with Browse.
  choice.format = usable && settings.format === "audio" ? "audio" : "video";
  if (usable && ["best", "1080", "720"].includes(settings.quality)) {
    qualitySelect.value = settings.quality;
  }
  folder = defaultPath(choice.format);
  customChosen = false;
  // A folder chosen with Browse belongs to the video it was chosen for; any other video starts at the default.
  if (usable && settings.picked && settings.picked_for === videoKey(link)) chooseFolder(settings.picked);
  if (!folder) folderBox.value = running ? "(folder unknown - see the message below)" : "Start YTDownloader to see the folder";
  else showFolder();
  setFormat(choice.format);
  buildRecentList();

  formatButtons.video.onclick = () => setFormat("video");
  formatButtons.audio.onclick = () => setFormat("audio");
  playlistVideoButton.onclick = () => setPlaylistMode("video");
  playlistAllButton.onclick = () => setPlaylistMode("playlist");
  browseButton.onclick = browse;
  resetButton.onclick = useDefaultFolder;
  recentSelect.onchange = () => {
    chooseFolder(recentSelect.value);
    recentSelect.value = ""; // back to the placeholder; the chosen folder is in the box
  };

  for (const control of [...Object.values(formatButtons), qualitySelect, browseButton, recentSelect, resetButton]) {
    control.disabled = !usable;
  }

  refreshPage(tab && tab.title);
  sendButton.onclick = async () => {
    sendButton.disabled = true;
    sendButton.textContent = "Detecting video…";
    try {
      const options = { format: choice.format };
      if (choice.format === "video") options.quality = qualitySelect.value;
      if (folder) options.folder = folder;

      const [activeTab] = await chrome.tabs.query({ active: true, currentWindow: true });
      if (!activeTab || !Number.isInteger(activeTab.id)) throw new Error("Could not identify the active tab.");
      const pageUrl = activeTab.url || link;
      const title = activeTab.title || "";
      let player = { currentSrc: "", sources: [], title: "" };
      try {
        const injected = await chrome.scripting.executeScript({
          target: { tabId: activeTab.id, frameIds: [0] },
          func: () => {
            const videos = [...document.querySelectorAll("video")];
            const video = videos.find((v) => !v.paused && v.readyState >= 2) ||
              videos.find((v) => v.currentSrc || v.src) || videos[0];
            return video ? {
              currentSrc: video.currentSrc || video.src || "",
              sources: [...video.querySelectorAll("source")].map((s) => s.src).filter(Boolean),
              title: document.querySelector('meta[property="og:title"]')?.content || document.title || ""
            } : { currentSrc: "", sources: [], title: document.title || "" };
          }
        });
        if (injected && injected[0] && injected[0].result) player = injected[0].result;
      } catch { /* Some restricted pages do not permit script injection. Network capture remains available. */ }

      sendButton.textContent = "Finding stream…";
      const discovered = await chrome.runtime.sendMessage({
        type: "YTDL_GET_MEDIA_CANDIDATES",
        format: choice.format,
        tabId: activeTab.id,
        frameId: 0,
        pageUrl,
        currentSrc: player.currentSrc,
        sources: player.sources,
        docTitle: player.title || title
      });
      if (!discovered || !discovered.ok) throw new Error((discovered && discovered.error) || "Could not detect a video on this page.");

      if (discovered.supported) {
        const downloadUrl = prepareYouTubeDownloadUrl(pageUrl, playlistMode);
        await sendToApp(downloadUrl, options);
      } else {
        const candidates = Array.isArray(discovered.candidates) ? discovered.candidates : [];
        // Use the same recommended-candidate decision as the right-click workflow. The old
        // popup simply took the first non-segment URL, which could be a tiny player endpoint.
        const selected = discovered.recommended || candidates[0] || null;
        if (!selected) throw new Error("No video stream was detected. Start playback, wait a few seconds, then click the extension again.");
        const result = await chrome.runtime.sendMessage({
          type: "YTDL_DOWNLOAD_VIDEO",
          tabId: activeTab.id,
          frameId: 0,
          pageUrl,
          selectedUrl: selected.url,
          selectedKind: selected.kind || "media",
          referer: selected.referer || pageUrl,
          origin: selected.origin || "",
          userAgent: selected.userAgent || "",
          format: choice.format,
          quality: choice.format === "video" ? qualitySelect.value : undefined,
          folder: folder || undefined,
          videoTitle: discovered.title || player.title || title,
          docTitle: discovered.title || player.title || title
        });
        if (!result || !result.ok) throw new Error((result && result.error) || "YTDownloader could not start this stream.");
      }

      const standard = [defaultPath("video"), defaultPath("audio")];
      if (folder && !standard.some((p) => samePath(p, folder))) await rememberFolder(folder);
      say("Sent to YTDownloader ✓", "success");
      setTimeout(() => window.close(), 900);
    } catch (error) {
      say(error.message, "error");
      sendButton.disabled = false;
      updateSendButton();
    }
  };
}

// If the tab moves on to another video (for example the next Short) while the popup is open,
// forget any chosen folder and go back to the default.
if (chrome.tabs && chrome.tabs.onUpdated) {
  chrome.tabs.onUpdated.addListener((tabId, changeInfo, updatedTab) => {
    if (!changeInfo.url || !updatedTab.active) return;
    if (videoKey(changeInfo.url) === videoKey(link)) return;
    link = changeInfo.url;
    setPlaylistMode("video");
    useDefaultFolder();
    refreshPage(updatedTab.title);
    say("");
  });
}

init().catch((error) => say("Something went wrong: " + error.message, "error"));
