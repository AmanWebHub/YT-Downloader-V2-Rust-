use crate::app::{DownloadApp, RecordState};
use crate::theme;
use eframe::egui;

pub fn show(app: &DownloadApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("DOWNLOADS")
                .size(11.0)
                .strong()
                .color(egui::Color32::from_rgb(185, 194, 209)),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(format!("{} items", app.records.len()))
                    .size(10.0)
                    .color(egui::Color32::from_rgb(124, 137, 158)),
            );
        });
    });
    ui.add_space(2.0);

    theme::card(ui, |ui| {
        if app.records.is_empty() {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("↓")
                        .size(20.0)
                        .color(egui::Color32::from_rgb(115, 129, 152)),
                );
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("Your downloads will appear here")
                            .size(12.0)
                            .strong()
                            .color(egui::Color32::from_rgb(202, 210, 223)),
                    );
                    ui.label(
                        egui::RichText::new("Nothing downloaded yet")
                            .size(10.0)
                            .color(egui::Color32::from_rgb(125, 139, 160)),
                    );
                });
            });
            return;
        }

        for record in app.records.iter().take(4) {
            let dot = match record.state {
                RecordState::Running => theme::WARN,
                RecordState::Done => theme::GOOD,
                RecordState::Failed => theme::BAD,
            };
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("●").color(dot));
                ui.vertical(|ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&record.title)
                                .size(12.0)
                                .color(theme::TEXT_SOFT),
                        )
                        .truncate(),
                    );
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&record.detail)
                                .size(11.0)
                                .color(theme::TEXT_DIM),
                        )
                        .truncate(),
                    );
                });
            });
        }
    });

    ui.add_space(12.0);
    ui.label(
        egui::RichText::new("Downloads are handled locally by yt-dlp.")
            .size(10.0)
            .color(egui::Color32::from_rgb(113, 127, 149)),
    );
}
