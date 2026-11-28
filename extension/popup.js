const dot = document.getElementById("dot");
const statusText = document.getElementById("status");
const pageText = document.getElementById("page");
const sendButton = document.getElementById("send");
const message = document.getElementById("message");

function say(text, kind = "") {
  message.textContent = text;
  message.className = kind;
}

async function init() {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  const link = tab && tab.url ? tab.url : "";
  const onSupportedSite = isSupportedUrl(link);
  pageText.textContent = onSupportedSite ? (tab.title || link) : "Open a video page on a supported site (YouTube, Facebook, Instagram, TikTok, X, Vimeo and more).";

  const running = await isAppRunning();
  dot.className = "dot " + (running ? "ok" : "bad");
  statusText.textContent = running ? "YTDownloader is running" : "YTDownloader isn't running";
  if (!running) say("Open the YTDownloader app, then reopen this popup.", "error");

  sendButton.disabled = !(running && onSupportedSite);
  sendButton.onclick = async () => {
    sendButton.disabled = true;
    try {
      await sendToApp(link);
      say("Sent to YTDownloader ✓", "success");
      setTimeout(() => window.close(), 900);
    } catch (error) {
      say(error.message, "error");
      sendButton.disabled = false;
    }
  };
}

init();
