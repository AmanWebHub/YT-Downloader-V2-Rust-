importScripts("app.js");

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.create({
    id: "ytdownloader-send",
    title: "Download with YTDownloader",
    contexts: ["page", "link"],
  });
});

async function flashBadge(text, color) {
  await chrome.action.setBadgeBackgroundColor({ color });
  await chrome.action.setBadgeText({ text });
  setTimeout(() => chrome.action.setBadgeText({ text: "" }), 2500);
}

chrome.contextMenus.onClicked.addListener(async (info) => {
  const link = info.linkUrl || info.pageUrl;
  if (!isSupportedUrl(link)) {
    await flashBadge("!", "#d93025");
    return;
  }
  try {
    await sendToApp(link);
    await flashBadge("OK", "#1e8e3e");
  } catch {
    await flashBadge("!", "#d93025");
  }
});
