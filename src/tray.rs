//! System tray support.
//!
//! Why this is more than "hide the window": on Windows a hidden window stops receiving
//! redraw events, so egui's `update` would no longer run and neither the tray click nor the
//! browser extension would be handled. So the tray handlers talk to the window directly
//! (Win32 `ShowWindow`), and when a link arrives while the app is in the tray, the window is
//! brought back *minimised* so the download can start, then hidden again when it finishes.

use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(hwnd: *mut c_void, command: i32) -> i32;
        fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
    }

    const SW_HIDE: i32 = 0;
    const SW_SHOWMINNOACTIVE: i32 = 7;
    const SW_RESTORE: i32 = 9;

    pub fn restore(hwnd: isize) {
        // SAFETY: `hwnd` is the handle of our own main window.
        unsafe {
            ShowWindow(hwnd as *mut c_void, SW_RESTORE);
            SetForegroundWindow(hwnd as *mut c_void);
        }
    }

    pub fn show_minimized(hwnd: isize) {
        // SAFETY: `hwnd` is the handle of our own main window.
        unsafe {
            ShowWindow(hwnd as *mut c_void, SW_SHOWMINNOACTIVE);
        }
    }

    pub fn hide(hwnd: isize) {
        // SAFETY: `hwnd` is the handle of our own main window.
        unsafe {
            ShowWindow(hwnd as *mut c_void, SW_HIDE);
        }
    }
}

#[cfg(not(windows))]
mod win {
    pub fn restore(_hwnd: isize) {}
    pub fn show_minimized(_hwnd: isize) {}
    pub fn hide(_hwnd: isize) {}
}

/// Cheap to clone; shared between the UI, the tray handlers and the extension server.
#[derive(Clone)]
pub struct TrayState {
    hwnd: isize,
    hidden: Arc<AtomicBool>,
    woke: Arc<AtomicBool>,
    quitting: Arc<AtomicBool>,
}

impl TrayState {
    /// Hides the window. This must go through Win32 as well: winit keeps its own idea of
    /// whether the window is visible, and since we show it through Win32 (tray click),
    /// `ViewportCommand::Visible(false)` would be ignored as "already hidden".
    pub fn hide(&self) {
        win::hide(self.hwnd);
        self.hidden.store(true, Ordering::SeqCst);
    }

    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    /// Called from the extension server when a link arrives.
    pub fn wake_if_hidden(&self) {
        if self.hidden.swap(false, Ordering::SeqCst) {
            self.woke.store(true, Ordering::SeqCst);
            win::show_minimized(self.hwnd);
        }
    }

    /// True once if the window was brought back (minimised) because of a browser link.
    pub fn take_woke(&self) -> bool {
        self.woke.swap(false, Ordering::SeqCst)
    }

    pub fn open(&self, ctx: &egui::Context) {
        self.hidden.store(false, Ordering::SeqCst);
        win::restore(self.hwnd);
        ctx.request_repaint();
    }

    /// Marks the app as really quitting, so the close button stops hiding it to the tray.
    pub fn begin_quit(&self) {
        self.quitting.store(true, Ordering::SeqCst);
    }

    fn quit(&self, ctx: &egui::Context) {
        self.quitting.store(true, Ordering::SeqCst);
        // Safety net: if the window cannot shut down cleanly, exit anyway after a moment.
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(3));
            std::process::exit(0);
        });
        self.hidden.store(false, Ordering::SeqCst);
        win::restore(self.hwnd);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        ctx.request_repaint();
    }
}

pub struct Tray {
    _icon: TrayIcon,
    pub state: TrayState,
}

/// Creates the tray icon. Returns `None` when there is no Windows window handle or the
/// icon cannot be created (the app then simply behaves like a normal window).
pub fn create(cc: &eframe::CreationContext<'_>) -> Option<Tray> {
    let hwnd = window_handle(cc)?;
    let ctx = cc.egui_ctx.clone();

    let open_item = MenuItem::new("Open YTDownloader", true, None);
    let quit_item = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    menu.append(&open_item).ok()?;
    menu.append(&quit_item).ok()?;

    let icon = Icon::from_rgba(crate::icon::rgba(32), 32, 32).ok()?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("YTDownloader")
        .with_icon(icon)
        .build()
        .ok()?;

    let state = TrayState {
        hwnd,
        hidden: Arc::new(AtomicBool::new(false)),
        woke: Arc::new(AtomicBool::new(false)),
        quitting: Arc::new(AtomicBool::new(false)),
    };

    {
        let state = state.clone();
        let ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                state.open(&ctx);
            }
        }));
    }
    {
        let state = state.clone();
        let open_id = open_item.id().clone();
        let quit_id = quit_item.id().clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if event.id == open_id {
                state.open(&ctx);
            } else if event.id == quit_id {
                state.quit(&ctx);
            }
        }));
    }

    Some(Tray {
        _icon: tray,
        state,
    })
}

fn window_handle(cc: &eframe::CreationContext<'_>) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}
