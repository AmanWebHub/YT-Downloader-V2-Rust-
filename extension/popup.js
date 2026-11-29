const $ = (id) => document.getElementById(id);
const dot = $("dot");
const statusText = $("status");
const pageText = $("page");
const sendButton = $("send");
const message = $("message");
const qualityRow = $("quality-row");
const qualitySelect = $("quality");
const folderSelect = $("folder");
const browseButton = $("browse");
const folderPath = $("folder-path");
const formatButtons = { video: $("fmt-video"), audio: $("fmt-audio") };

const DEFAULT = "__default__"; // Downloads\Video for video, Downloads\Music for audio
const MAX_RECENT = 5;
const choice = { format: "video" };
let settings = null;
let recent = [];
let picked = null; // a folder chosen with Browse; listed as its own entry

function say(text, kind = "") {
  message.textContent = text;
  message.className = kind;
}

const normal = (path) => path.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
const samePath = (a, b) => !!a && !!b && normal(a) === normal(b);

// The last two folders, e.g. C:\Users\Me\Downloads\Video -> Downloads\Video
function tail(path) {
  return path.split(/[\\/]+/).filter(Boolean).slice(-2).join("\\");
}

function defaultPath(format) {
  return settings && settings.defaults ? settings.defaults[format] || "" : "";
}

function setFormat(format) {
  choice.format = format;
  for (const [key, button] of Object.entries(formatButtons)) {
    button.classList.toggle("on", key === format);
  }
  qualityRow.hidden = format === "audio";
  // The "Default" entry follows the format; keep whatever else is selected.
  if (folderSelect.options.length) buildFolderOptions(folderSelect.value);
}

function buildFolderOptions(select) {
  const seen = new Set([normal(defaultPath("video")), normal(defaultPath("audio"))]);
  const options = [];
  const add = (label, path) => {
    if (!path || seen.has(normal(path))) return;
    seen.add(normal(path));
    options.push({ value: path, label });
  };

  const fallback = defaultPath(choice.format);
  if (fallback) options.push({ value: DEFAULT, label: "Default · " + tail(fallback) });
  if (picked) {
    // Always listed, even when it is the other format's default folder.
    options.push({ value: picked, label: "Selected · " + tail(picked) });
    seen.add(normal(picked));
  }
  if (settings) {
    for (const folder of settings.folders || []) add(folder.name, folder.path);
  }
  for (const path of recent) add("Recent · " + tail(path), path);

  folderSelect.textContent = "";
  for (const { value, label } of options) {
    const option = document.createElement("option");
    option.value = value;
    option.textContent = label;
    option.title = value === DEFAULT ? fallback : value;
    folderSelect.appendChild(option);
  }
  const wanted = select !== undefined ? select : DEFAULT;
  folderSelect.value = [...folderSelect.options].some((o) => o.value === wanted)
    ? wanted
    : DEFAULT;
  updateFolderUi();
}

function resolvedFolder() {
  return folderSelect.value === DEFAULT ? defaultPath(choice.format) : folderSelect.value;
}

function updateFolderUi() {
  folderPath.textContent = resolvedFolder();
}

async function rememberFolder(path) {
  recent = [path, ...recent.filter((p) => !samePath(p, path))].slice(0, MAX_RECENT);
  try {
    await chrome.storage.local.set({ recentFolders: recent });
  } catch {}
}

// Opens the Windows folder window. Chrome closes this popup as soon as that window takes focus;
// the app keeps the choice for a minute and the popup shows it again when it is reopened.
async function browse() {
  browseButton.disabled = true;
  say("Choose a folder in the Windows window…");
  try {
    const path = await pickFolder(resolvedFolder());
    if (path) {
      picked = samePath(path, defaultPath(choice.format)) ? null : path;
      buildFolderOptions(picked || DEFAULT);
      say("");
    } else {
      say("No folder was chosen.");
    }
  } catch (error) {
    say(error.message, "error");
  }
  browseButton.disabled = false;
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

  // Format and quality start from what the app currently has. The folder always starts at the
  // default for the format, unless a folder was just chosen with Browse.
  choice.format = settings && settings.format === "audio" ? "audio" : "video";
  if (settings && ["best", "1080", "720"].includes(settings.quality)) {
    qualitySelect.value = settings.quality;
  }
  picked = settings && settings.picked ? settings.picked : null;
  if (picked && samePath(picked, defaultPath(choice.format))) picked = null;
  buildFolderOptions(picked || DEFAULT);
  setFormat(choice.format);

  formatButtons.video.onclick = () => setFormat("video");
  formatButtons.audio.onclick = () => setFormat("audio");
  folderSelect.onchange = updateFolderUi;
  browseButton.onclick = browse;

  for (const control of [...Object.values(formatButtons), qualitySelect, folderSelect, browseButton]) {
    control.disabled = !running;
  }

  sendButton.disabled = !(running && onSupportedSite);
  sendButton.onclick = async () => {
    const folder = resolvedFolder();
    const options = { format: choice.format };
    if (choice.format === "video") options.quality = qualitySelect.value;
    if (folder) options.folder = folder;

    sendButton.disabled = true;
    try {
      await sendToApp(link, options);
      // Remember folders that are not already one of the standard choices.
      const standard = [defaultPath("video"), defaultPath("audio"), ...((settings && settings.folders) || []).map((f) => f.path)];
      if (folder && !standard.some((p) => samePath(p, folder))) await rememberFolder(folder);
      say("Sent to YTDownloader ✓", "success");
      setTimeout(() => window.close(), 900);
    } catch (error) {
      say(error.message, "error");
      sendButton.disabled = false;
    }
  };
}

init();
