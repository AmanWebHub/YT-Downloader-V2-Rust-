const $ = (id) => document.getElementById(id);
const dot = $("dot");
const statusText = $("status");
const pageText = $("page");
const sendButton = $("send");
const message = $("message");
const qualityRow = $("quality-row");
const qualitySelect = $("quality");
const folderSelect = $("folder");
const customFolder = $("custom-folder");
const folderPath = $("folder-path");
const formatButtons = { video: $("fmt-video"), audio: $("fmt-audio") };

const CUSTOM = "__custom__";
const MAX_RECENT = 5;
const choice = { format: "video" };
let settings = null;
let recent = [];

function say(text, kind = "") {
  message.textContent = text;
  message.className = kind;
}

// A full Windows path such as D:\Videos or \\server\share
function looksLikeFullPath(path) {
  return /^([A-Za-z]:[\\/]|\\\\)/.test(path);
}

function setFormat(format) {
  choice.format = format;
  for (const [key, button] of Object.entries(formatButtons)) {
    button.classList.toggle("on", key === format);
  }
  qualityRow.hidden = format === "audio";
}

function buildFolderOptions() {
  const seen = new Set();
  const options = [];
  const add = (label, path) => {
    if (!path || seen.has(path.toLowerCase())) return;
    seen.add(path.toLowerCase());
    options.push({ label, path });
  };
  if (settings) {
    add("Current folder", settings.folder);
    for (const folder of settings.folders || []) add(folder.name, folder.path);
  }
  for (const path of recent) add("Recent: " + path, path);

  folderSelect.textContent = "";
  for (const { label, path } of options) {
    const option = document.createElement("option");
    option.value = path;
    option.textContent = label;
    folderSelect.appendChild(option);
  }
  const custom = document.createElement("option");
  custom.value = CUSTOM;
  custom.textContent = "Choose another folder…";
  folderSelect.appendChild(custom);
  updateFolderUi();
}

function updateFolderUi() {
  const isCustom = folderSelect.value === CUSTOM;
  customFolder.hidden = !isCustom;
  folderPath.textContent = isCustom ? "Type or paste a full folder path." : folderSelect.value;
  if (isCustom) customFolder.focus();
}

function selectedFolder() {
  return folderSelect.value === CUSTOM ? customFolder.value.trim().replace(/^"|"$/g, "") : folderSelect.value;
}

async function rememberFolder(path) {
  recent = [path, ...recent.filter((p) => p.toLowerCase() !== path.toLowerCase())].slice(0, MAX_RECENT);
  try {
    await chrome.storage.local.set({ recentFolders: recent });
  } catch {}
}

async function init() {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  const link = tab && tab.url ? tab.url : "";
  const onSupportedSite = isSupportedUrl(link);
  pageText.textContent = onSupportedSite
    ? tab.title || link
    : "Open a video page on a supported site (YouTube, Facebook, Instagram, TikTok, X, Vimeo and more).";

  const running = await isAppRunning();
  dot.className = "dot " + (running ? "ok" : "bad");
  statusText.textContent = running ? "YTDownloader is running" : "YTDownloader isn't running";
  if (!running) say("Open the YTDownloader app, then reopen this popup.", "error");

  try {
    recent = (await chrome.storage.local.get("recentFolders")).recentFolders || [];
  } catch {}
  if (running) settings = await getSettings();

  // Start from what the app currently has selected.
  setFormat(settings && settings.format === "audio" ? "audio" : "video");
  if (settings && ["best", "1080", "720"].includes(settings.quality)) {
    qualitySelect.value = settings.quality;
  }
  buildFolderOptions();

  formatButtons.video.onclick = () => setFormat("video");
  formatButtons.audio.onclick = () => setFormat("audio");
  folderSelect.onchange = updateFolderUi;
  customFolder.oninput = () => say("");

  for (const control of [...Object.values(formatButtons), qualitySelect, folderSelect, customFolder]) {
    control.disabled = !running;
  }

  sendButton.disabled = !(running && onSupportedSite);
  sendButton.onclick = async () => {
    const folder = selectedFolder();
    if (folderSelect.value === CUSTOM && !looksLikeFullPath(folder)) {
      say("Enter a full folder path, like D:\\Videos.", "error");
      return;
    }
    const options = { format: choice.format };
    if (choice.format === "video") options.quality = qualitySelect.value;
    if (folder) options.folder = folder;

    sendButton.disabled = true;
    try {
      await sendToApp(link, options);
      if (folderSelect.value === CUSTOM) await rememberFolder(folder);
      say("Sent to YTDownloader ✓", "success");
      setTimeout(() => window.close(), 900);
    } catch (error) {
      say(error.message, "error");
      sendButton.disabled = false;
    }
  };
}

init();
