#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod annotation_edit;
mod app;
mod appearance;
mod bookmarks;
mod fonts;
mod form_design;
mod job;
#[cfg(any(windows, test))]
mod ocr;
mod page_objects;
mod page_strip;
mod page_text;
mod paper;
mod pdf;
mod pdfium_edit;
mod placed_text;
#[cfg(windows)]
mod printing;
mod protection;
mod redact;
mod review;
#[cfg(windows)]
mod signature;

use std::path::PathBuf;

use eframe::egui;

fn main() -> eframe::Result {
    let mut options = app::Launch::default();
    let mut size = [1280.0, 850.0];
    let mut arguments = std::env::args_os().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--example") => options.example = true,
            Some("--edit") => options.edit = true,
            Some("--continuous") => options.continuous = true,
            Some("--compact") => size = [720.0, 560.0],
            Some("--capture") => options.capture = arguments.next().map(PathBuf::from),
            Some("--theme") => {
                options.theme = arguments
                    .next()
                    .and_then(|value| appearance::parse(value.to_str()?));
            }
            _ => options.files.push(PathBuf::from(argument)),
        }
    }
    // Overlap font I/O and decompression with native window creation.
    let loading = std::thread::Builder::new()
        .name("RDF fonts".into())
        .spawn(fonts::load)
        .ok();
    let window = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(size)
            .with_min_inner_size([620.0, 470.0]),
        renderer: eframe::Renderer::Glow,
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "RDF",
        window,
        Box::new(move |cc| {
            let fonts = loading
                .and_then(|thread| thread.join().ok())
                .unwrap_or_else(fonts::load);
            cc.egui_ctx.set_fonts(fonts);
            Ok(Box::new(app::Reader::new(cc, options)))
        }),
    )
}
