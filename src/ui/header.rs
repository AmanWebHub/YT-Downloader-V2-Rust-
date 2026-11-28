use crate::app::DownloadApp;
use crate::theme;
use eframe::egui;

pub fn show(app: &DownloadApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("◉").size(23.0).color(theme::ACCENT));
        ui.label(
            egui::RichText::new("YTDownloader")
                .size(19.0)
                .strong()
                .color(egui::Color32::WHITE),
        );
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("VIDEO DOWNLOADER")
                .size(10.0)
                .color(theme::TEXT_DIM),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (text, color) = if app.downloading {
                ("DOWNLOADING", theme::WARN)
            } else {
                ("READY", theme::GOOD)
            };
            ui.label(egui::RichText::new(text).size(10.0).strong().color(color));
            ui.label(egui::RichText::new("●").color(color));
        });
    });
}
