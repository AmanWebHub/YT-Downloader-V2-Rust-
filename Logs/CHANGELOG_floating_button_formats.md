# Floating button: one "Download ▾" button with an MP4 / MP3 dropdown

Clicking the floating on-video button opens a small menu with **MP4** and **MP3**, like the two options
in the right-click menu. The chosen format is sent explicitly, so it no longer depends on the format last
selected in the Windows app.

- Menu closes after choosing, on an outside click, on Escape, or when the button goes away.
- While the menu is open the button stays visible (including on YouTube when its controls auto-hide).
- Works on YouTube (page link) and on other sites (media link + page title).
- Quality, folder and playlist choices stay in the toolbar popup; the right-click menu is unchanged.
- An older content script that sends no format still downloads video.

Files changed: `extension/content.js`, `extension/background.js`, `extension/README.txt`
