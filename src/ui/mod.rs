//! Layout of the whole window: a fixed header and a scrolling, centred content column.

mod header;
mod history;
mod link_card;
mod options_card;

use crate::app::DownloadApp;
use crate::theme;
use eframe::egui;

const MAX_CONTENT_WIDTH: f32 = 680.0;

pub fn draw(app: &mut DownloadApp, ctx: &egui::Context) {
    egui::TopBottomPanel::top("header")
        .frame(
            egui::Frame::new()
                .fill(theme::BG)
                .inner_margin(egui::Margin::symmetric(26, 16)),
        )
        .show(ctx, |ui| {
            centered_column(ui, |ui| header::show(app, ui));
        });

    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::BG)
                .inner_margin(egui::Margin::symmetric(26, 0)),
        )
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    centered_column(ui, |ui| {
                        ui.add_space(22.0);
                        intro(ui);
                        ui.add_space(20.0);
                        link_card::show(app, ui);
                        ui.add_space(14.0);
                        options_card::show(app, ui);
                        ui.add_space(18.0);
                        history::show(app, ui);
                        ui.add_space(26.0);
                    });
                });
        });

    // A video URL carrying a playlist ID is ambiguous: let the user decide rather than
    // silently downloading more videos than they intended.
    if let Some(url) = app.playlist_prompt_url().map(str::to_owned) {
        let mut open = true;
        let mut selected_mode = None;
        egui::Window::new("Playlist detected")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(360.0);
                ui.label("This link points to a video that belongs to a playlist.");
                ui.add_space(4.0);
                ui.label(egui::RichText::new(url).small().color(theme::TEXT_DIM));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button("Download this video only").clicked() {
                        selected_mode = Some(false);
                    }
                    if ui.button("Download entire playlist").clicked() {
                        selected_mode = Some(true);
                    }
                });
            });
        if let Some(download_playlist) = selected_mode {
            app.choose_playlist_mode(ctx, download_playlist);
        } else if !open {
            app.cancel_playlist_prompt();
        }
    }
}

/// Keeps content at a comfortable width and centres it in wide windows.
fn centered_column(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    let available = ui.available_width();
    let width = available.min(MAX_CONTENT_WIDTH);
    let padding = ((available - width) / 2.0).max(0.0);
    ui.horizontal_top(|ui| {
        let spacing = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(padding);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = spacing;
            ui.set_width(width);
            add_contents(ui);
        });
    });
}

fn intro(ui: &mut egui::Ui) {
    ui.label(
        egui::RichText::new("Save something to watch later")
            .size(26.0)
            .strong()
            .color(theme::TEXT),
    );
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new("Paste a video link, choose a format, and save it to your device.")
            .size(13.0)
            .color(theme::TEXT_MUTED),
    );
}
