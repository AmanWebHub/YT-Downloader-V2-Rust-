//! Optional `--screenshot <path>` mode: render a few frames, save a PNG, close.

use eframe::egui;
use std::path::PathBuf;
use std::time::Duration;

pub struct ScreenshotMode {
    path: PathBuf,
    frames: u32,
    requested: bool,
}

impl ScreenshotMode {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            frames: 0,
            requested: false,
        }
    }

    pub fn tick(&mut self, ctx: &egui::Context) {
        self.frames += 1;
        if self.frames >= 120 && !self.requested {
            self.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        ctx.request_repaint_after(Duration::from_millis(16));
        self.finish(ctx);
    }

    fn finish(&self, ctx: &egui::Context) {
        let path = &self.path;
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            if let Err(error) = std::fs::create_dir_all(parent) {
                eprintln!("Could not create screenshot folder: {error}");
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }
        let image = ctx.input(|input| {
            input.raw.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let size = image.size;
            let pixels: Vec<u8> = image
                .pixels
                .iter()
                .flat_map(|pixel| pixel.to_array())
                .collect();
            let saved = image::RgbaImage::from_raw(size[0] as u32, size[1] as u32, pixels)
                .ok_or_else(|| "Screenshot pixel data had an unexpected size".to_owned())
                .and_then(|buffer| buffer.save(path).map_err(|error| error.to_string()));
            if let Err(error) = saved {
                eprintln!("Could not save screenshot: {error}");
            } else {
                println!("Saved screenshot to {}", path.display());
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
