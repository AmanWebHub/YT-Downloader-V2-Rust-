use crate::app::{DownloadApp, Tone};
use crate::downloader::{CookieBrowser, DownloadFormat, Quality};
use crate::theme;
use eframe::egui;

pub fn show(app: &mut DownloadApp, ui: &mut egui::Ui) {
    theme::card(ui, |ui| {
        theme::section_title(ui, "DOWNLOAD OPTIONS", "Choose how to save it");
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            theme::field_label(ui, "FORMAT");
            egui::ComboBox::from_id_salt("download-format")
                .selected_text(app.format.label())
                .width(150.0)
                .show_ui(ui, |ui| {
                    for format in [DownloadFormat::Video, DownloadFormat::Audio] {
                        ui.selectable_value(&mut app.format, format, format.label());
                    }
                });

            if app.format == DownloadFormat::Video {
                ui.add_space(16.0);
                theme::field_label(ui, "QUALITY");
                egui::ComboBox::from_id_salt("download-quality")
                    .selected_text(app.quality.label())
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for quality in Quality::ALL {
                            ui.selectable_value(&mut app.quality, quality, quality.label());
                        }
                    });
            }
        });

        ui.horizontal(|ui| {
            theme::field_label(ui, "COOKIES");
            egui::ComboBox::from_id_salt("download-cookies")
                .selected_text(app.cookies.label())
                .width(150.0)
                .show_ui(ui, |ui| {
                    for browser in CookieBrowser::ALL {
                        ui.selectable_value(&mut app.cookies, browser, browser.label());
                    }
                });
        });
        if app.cookies == CookieBrowser::File {
            ui.add_sized(
                [ui.available_width(), 36.0],
                egui::TextEdit::singleline(&mut app.cookies_file)
                    .hint_text(r"C:\path\to\cookies.txt"),
            );
        }
        ui.label(
            egui::RichText::new(
                "Only needed when YouTube asks you to confirm you're not a bot. Newer Chrome/Edge often can't be read; Firefox or an exported cookies.txt works.",
            )
            .size(11.0)
            .color(theme::TEXT_DIM),
        );

        ui.add_space(4.0);
        ui.checkbox(
            &mut app.playlist,
            "Enable full playlists for video links that also contain a playlist",
        );

        ui.checkbox(
            &mut app.auto_start_from_browser,
            "Start automatically when a link arrives from the browser extension",
        );
        if app.tray_available() {
            ui.checkbox(
                &mut app.keep_in_tray,
                "Keep running in the system tray when the window is closed",
            );
        }

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            theme::field_label(ui, "SAVE TO");
            if app.folder_is_custom
                && ui
                    .small_button("Use the default folder")
                    .on_hover_text("Videos go to Downloads\\Video, audio to Downloads\\Music")
                    .clicked()
            {
                app.use_default_folder();
            }
        });
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 104.0).max(120.0);
            let response = ui.add_sized(
                [width, 36.0],
                egui::TextEdit::singleline(&mut app.output_folder),
            );
            if response.changed() {
                app.folder_is_custom = true;
            }
            let label = if app.browsing { "Choosing…" } else { "Browse…" };
            let browse = egui::Button::new(egui::RichText::new(label).strong())
                .fill(theme::BUTTON)
                .min_size(egui::vec2(96.0, 36.0));
            if ui.add_enabled(!app.browsing, browse).clicked() {
                app.browse_for_folder(ui.ctx());
            }
        });
        if !app.folder_is_custom {
            ui.label(
                egui::RichText::new(
                    "Videos are saved in Downloads\\Video and audio in Downloads\\Music unless you pick another folder.",
                )
                .size(11.0)
                .color(theme::TEXT_DIM),
            );
        }

        ui.add_space(10.0);
        let label = if app.downloading {
            "Downloading…"
        } else {
            "↓   Download"
        };
        let button = egui::Button::new(egui::RichText::new(label).size(15.0).strong())
            .fill(theme::ACCENT)
            .min_size(egui::vec2(ui.available_width(), 46.0));
        if ui.add_enabled(!app.downloading, button).clicked() {
            app.start_download(ui.ctx());
        }

        if app.downloading {
            ui.add_space(6.0);
            theme::progress_bar(ui, app.progress);
        }
        ui.add_space(4.0);
        let color = match app.tone {
            Tone::Info => theme::TEXT_MUTED,
            Tone::Success => theme::GOOD,
            Tone::Error => theme::BAD,
        };
        ui.label(egui::RichText::new(&app.status).size(12.0).color(color));
        if app.last_completed_folder.is_some() {
            ui.add_space(6.0);
            if ui.button("Open Download Folder").clicked() {
                app.open_last_completed_folder();
            }
        }
    });
}
