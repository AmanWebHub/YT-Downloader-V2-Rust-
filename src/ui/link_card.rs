use crate::app::DownloadApp;
use crate::local_server;
use crate::theme;
use eframe::egui;

pub fn show(app: &mut DownloadApp, ui: &mut egui::Ui) {
    theme::card(ui, |ui| {
        theme::section_title(ui, "VIDEO LINK", "Add a link to begin");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 112.0).max(120.0);
            let response = ui.add_sized(
                [width, 44.0],
                egui::TextEdit::singleline(&mut app.url)
                    .hint_text("https://www.youtube.com/watch?v=...")
                    .desired_width(width),
            );
            // Pressing Enter in the link box starts the download.
            if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                app.start_download(ui.ctx());
            }

            let paste = egui::Button::new(egui::RichText::new("Paste").strong()).fill(theme::BUTTON);
            if ui.add_sized([88.0, 44.0], paste).clicked() {
                if let Ok(mut clipboard) = arboard::Clipboard::new() {
                    if let Ok(text) = clipboard.get_text() {
                        app.url = text;
                    }
                }
            }
        });
        ui.label(
            egui::RichText::new("Supports individual videos and full playlists. Video links that also contain a playlist can offer a choice.")
                .size(11.0)
                .color(theme::TEXT_DIM),
        );
        let (text, color) = if app.extension_listening {
            (
                format!("Browser extension ready on 127.0.0.1:{}", local_server::PORT),
                theme::TEXT_DIM,
            )
        } else {
            (
                "Browser extension unavailable. Is another YTDownloader already running?"
                    .to_owned(),
                theme::WARN,
            )
        };
        ui.label(egui::RichText::new(text).size(11.0).color(color));
    });
}
