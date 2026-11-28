// Shared by the popup and the background service worker.
// Talks to the YTDownloader desktop app on this computer only (127.0.0.1).
const APP_URL = "http://127.0.0.1:47653";

function isYouTubeUrl(value) {
  try {
    const url = new URL(value);
    const host = url.hostname.toLowerCase();
    return (
      url.protocol === "https:" &&
      (host === "youtu.be" || host === "youtube.com" || host.endsWith(".youtube.com"))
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

// Resolves when the app accepted the link, throws an Error with a readable message otherwise.
async function sendToApp(link) {
  let response;
  try {
    response = await fetch(`${APP_URL}/download`, {
      method: "POST",
      headers: { "Content-Type": "text/plain", "X-YTDownloader": "1" },
      body: link,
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
