#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod annotation_edit;
mod app;
mod appearance;
mod bookmarks;
mod fonts;
mod form_design;
#[cfg(windows)]
mod guard;
mod job;
mod marks;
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

fn settings_dir() -> Option<PathBuf> {
    std::env::var_os("RDF_SETTINGS_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute() && dir.is_dir())
}

fn profile_dir(capture: bool) -> Option<PathBuf> {
    if let Some(dir) = settings_dir() {
        return Some(dir);
    }
    if capture {
        return None;
    }
    #[cfg(windows)]
    if let Some(dir) = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        return Some(dir.join("RDF"));
    }
    eframe::storage_dir("RDF")
}

fn main() -> eframe::Result {
    let mut options = app::Launch::default();
    let mut size = [1280.0, 850.0];
    let mut arguments = std::env::args_os().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--example") => options.example = true,
            Some("--edit") => options.edit = true,
            Some(flag @ ("--continuous" | "--single-page")) => {
                options.single_page = flag == "--single-page";
                options.force_view = true;
            }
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
        // Give a portable workspace (including release verification) its own
        // tool colours and theme without touching the user's normal profile.
        persistence_path: settings_dir().map(|dir| dir.join("rdf-settings.ron")),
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
