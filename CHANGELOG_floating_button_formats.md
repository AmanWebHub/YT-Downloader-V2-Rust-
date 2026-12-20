# Floating button: choose MP4 or MP3

The floating on-video button now shows two buttons, **MP4** and **MP3**, in the same top-right spot.
Each click sends an explicit format, exactly like the right-click menu's two options, instead of using
whatever format the Windows app last had selected.

- Works on YouTube (page link, same as before) and on other sites (media link and title, same as before).
- Quality, folder and playlist choices stay in the toolbar popup; the right-click menu is unchanged.
- An older content script that sends no format still downloads video.

Files changed: `extension/content.js`, `extension/background.js`, `CHANGELOG_floating_button_formats.md` (new)
