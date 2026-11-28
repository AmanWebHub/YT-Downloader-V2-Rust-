//! Colours, global egui style and the small reusable widgets (cards, labels, progress bar).

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};

pub const BG: Color32 = Color32::from_rgb(15, 19, 27);
pub const CARD: Color32 = Color32::from_rgb(25, 31, 43);
pub const CARD_BORDER: Color32 = Color32::from_rgb(39, 47, 62);
pub const INPUT_BG: Color32 = Color32::from_rgb(18, 23, 33);
pub const TRACK: Color32 = Color32::from_rgb(39, 47, 62);
pub const BUTTON: Color32 = Color32::from_rgb(46, 56, 73);

pub const ACCENT: Color32 = Color32::from_rgb(235, 69, 82);
pub const ACCENT_TEXT: Color32 = Color32::from_rgb(238, 83, 94);

pub const TEXT: Color32 = Color32::from_rgb(245, 247, 252);
pub const TEXT_SOFT: Color32 = Color32::from_rgb(217, 224, 235);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(154, 164, 182);
pub const TEXT_DIM: Color32 = Color32::from_rgb(128, 140, 160);
pub const LABEL: Color32 = Color32::from_rgb(144, 156, 176);

pub const GOOD: Color32 = Color32::from_rgb(112, 220, 174);
pub const WARN: Color32 = Color32::from_rgb(245, 189, 87);
pub const BAD: Color32 = Color32::from_rgb(255, 120, 120);

pub fn apply(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = BG;
    style.visuals.extreme_bg_color = INPUT_BG; // text field background
    style.visuals.selection.bg_fill = ACCENT;

    let radius = CornerRadius::same(8);
    let widgets = &mut style.visuals.widgets;
    for state in [
        &mut widgets.noninteractive,
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        state.corner_radius = radius;
    }
    let idle = Color32::from_rgb(35, 43, 58);
    let hover = Color32::from_rgb(47, 57, 75);
    let pressed = Color32::from_rgb(52, 65, 85);
    widgets.inactive.bg_fill = idle;
    widgets.inactive.weak_bg_fill = idle;
    widgets.hovered.bg_fill = hover;
    widgets.hovered.weak_bg_fill = hover;
    widgets.active.bg_fill = pressed;
    widgets.active.weak_bg_fill = pressed;

    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(14.0, 8.0);

    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(14.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));

    ctx.set_style(style);
}

pub fn card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, CARD_BORDER))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            // Every card fills the column, so they all line up.
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
}

pub fn section_title(ui: &mut egui::Ui, label: &str, description: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(10.0).strong().color(ACCENT_TEXT));
        ui.add_space(4.0);
        ui.label(
            RichText::new(description)
                .size(10.0)
                .color(Color32::from_rgb(129, 143, 164)),
        );
    });
}

pub fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(10.0).strong().color(LABEL));
}

/// A slim progress bar. `None` shows a sliding segment (progress unknown yet).
pub fn progress_bar(ui: &mut egui::Ui, fraction: Option<f32>) {
    let size = egui::vec2(ui.available_width(), 8.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let radius = CornerRadius::same(4);
    ui.painter().rect_filled(rect, radius, TRACK);

    match fraction {
        Some(value) => {
            let mut filled = rect;
            filled.set_width(rect.width() * value.clamp(0.0, 1.0));
            ui.painter().rect_filled(filled, radius, ACCENT);
        }
        None => {
            let time = ui.input(|input| input.time) as f32;
            let phase = 0.5 - 0.5 * (time * 2.0).cos();
            let segment = rect.width() * 0.3;
            let left = rect.left() + (rect.width() - segment) * phase;
            let moving = egui::Rect::from_min_size(
                egui::pos2(left, rect.top()),
                egui::vec2(segment, rect.height()),
            );
            ui.painter().rect_filled(moving, radius, ACCENT);
        }
    }
}
