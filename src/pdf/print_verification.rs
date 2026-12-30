//! Exercise the PDF worker without opening PrintDlg or a printer. A separate
//! opt-in hook can run exactly these same cases on Microsoft Print to PDF.
use super::*;
use crate::{
    job::Job,
    printing::{self, Mode, Settings, Sides},
};
use eframe::egui::Color32;
use std::fs;

fn source() -> Result<Vec<u8>> {
    use lopdf::{Document, Object, Stream, dictionary};
    let mut doc = Document::with_version("1.7");
    let tree = doc.new_object_id();
    let font = doc
        .add_object(dictionary! { "Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica-Bold" });
    let mut pages = Vec::new();
    for (n, rotation) in [0, 90, 180, 270, 0].into_iter().enumerate() {
        // The yellow strip outside CropBox must never be visible. Each corner
        // inside the box has a distinct color to detect flipped crops.
        // Keep folios upright in the portrait slots of the default layouts.
        let label = if matches!(rotation, 90 | 180) {
            "-1 0 0 -1 251 362 Tm"
        } else {
            "1 0 0 1 181 270 Tm"
        };
        let stream = format!(
            "1 1 0 rg 0 0 432 632 re f
            1 0 0 rg 16 316 200 300 re f
            0 1 0 rg 216 316 200 300 re f
            0 0 1 rg 16 16 200 300 re f
            1 0 1 rg 216 16 200 300 re f
            1 g 156 241 120 150 re f
            0 g BT /F1 128 Tf {label} ({}) Tj ET",
            n + 1
        );
        let content = doc.add_object(Stream::new(dictionary! {}, stream.into_bytes()));
        let id = doc.add_object(dictionary! {
            "Type"=>"Page", "Parent"=>tree,
            "MediaBox"=>vec![0.into(),0.into(),432.into(),632.into()],
            "CropBox"=>vec![16.into(),16.into(),416.into(),616.into()],
            "Rotate"=>rotation,
            "Resources"=>dictionary!{"Font"=>dictionary!{"F1"=>font}},
            "Contents"=>content
        });
        pages.push(Object::Reference(id));
    }
    doc.set_object(tree, dictionary! {"Type"=>"Pages","Kids"=>pages,"Count"=>5});
    let root = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>tree});
    doc.trailer.set("Root", root);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes)?;
    Ok(bytes)
}

pub(super) fn verify(engine: &Engine) -> Result<()> {
    let bytes = source()?;
    let mut doc = Document::new(engine.load_pdf_from_byte_slice(&bytes, None)?, None);
    let all = Settings::all(5);
    let previews = std::env::var_os("RDF_VERIFY_PRINT_PREVIEWS_DIR").map(PathBuf::from);
    let printer = std::env::var_os("RDF_VERIFY_PRINT_LAYOUT_DIR").map(PathBuf::from);
    if let Some(path) = &previews {
        fs::create_dir_all(path)?;
        fs::write(path.join("Print-layout.pdf"), &bytes)?;
    }
    let request = |settings, index, job| Request::PrintPreview {
        settings,
        index,
        edge: 720,
        job,
    };
    doc.access.print = false;
    assert!(doc.handle(engine, request(all, 0, Job::default())).is_err());
    let cancelled = Job::default();
    cancelled.cancel();
    let send_cancelled = || Request::PrintLayout {
        owner: 0,
        settings: all,
        job: cancelled.clone(),
    };
    let denied = doc
        .handle(engine, send_cancelled())
        .err()
        .context("print gate")?;
    assert!(denied.to_string().contains("禁止"));
    doc.access.print = true;
    let stopped = doc
        .handle(engine, send_cancelled())
        .err()
        .context("cancel")?;
    assert!(stopped.is::<crate::job::Cancelled>());
    let Event::PrintPreview(_, Err(stopped)) = doc.handle(engine, request(all, 0, cancelled))?
    else {
        anyhow::bail!("cancelled preview rendered")
    };
    assert!(stopped.is::<crate::job::Cancelled>());
    let area = Rect::from_min_max(Pos2::ZERO, pos2(0.3, 0.3));
    let selected = |page| Mode::Region { page, area };
    for (page, expected) in [
        Color32::RED,
        Color32::BLUE,
        Color32::from_rgb(255, 0, 255),
        Color32::GREEN,
    ]
    .into_iter()
    .enumerate()
    {
        for auto_rotate in [false, true] {
            let options = Settings {
                mode: selected(page as i32),
                auto_rotate,
                ..all
            };
            let image = printing::preview(&doc.pdf, &options, 0, 360, &Job::default())?.image;
            assert_eq!(
                image[(image.width() / 2, image.height() / 2)],
                expected,
                "source {page}, rotate {auto_rotate}"
            );
            assert!(
                image
                    .pixels
                    .iter()
                    .all(|c| *c == Color32::WHITE || *c == expected)
            );
        }
    }
    for (name, settings, count) in [
        ("single", Settings { last: 0, ..all }, 1),
        (
            "multiple",
            Settings {
                mode: Mode::Multiple {
                    per_sheet: 4,
                    vertical: false,
                    reverse: false,
                },
                ..all
            },
            2,
        ),
        (
            "booklet",
            Settings {
                mode: Mode::Booklet {
                    right_binding: false,
                    sides: Sides::Both,
                    flip_long_edge: false,
                },
                ..all
            },
            4,
        ),
        (
            "poster",
            Settings {
                last: 0,
                mode: Mode::Poster {
                    scale_percent: 200,
                    overlap_mm: 6.,
                },
                ..all
            },
            4,
        ),
        (
            "selection",
            Settings {
                mode: selected(1),
                ..all
            },
            1,
        ),
    ] {
        for index in 0..count {
            let job = Job::default();
            let Event::PrintPreview(done, image) =
                doc.handle(engine, request(settings, index, job.clone()))?
            else {
                anyhow::bail!("missing preview")
            };
            let image = image?;
            assert_eq!(image.index, index);
            assert_eq!(image.count, count);
            assert_eq!(done.page(), index as i32 + 1);
            assert_eq!(job.page(), done.page());
            assert_eq!(image.image[(0, 0)], Color32::WHITE);
            assert!(image.image.pixels.iter().any(|c| *c != Color32::WHITE));
            assert!(!image.image.pixels.contains(&Color32::YELLOW));
            if let Some(dir) = &previews {
                let path = dir.join(format!("{name}-{}.png", index + 1));
                image::save_buffer(
                    path,
                    image.image.as_raw(),
                    image.image.width() as u32,
                    image.image.height() as u32,
                    image::ColorType::Rgba8,
                )?;
            }
        }
        if let Some(dir) = &printer {
            fs::create_dir_all(dir)?;
            let output = dir.join(format!("{name}.pdf"));
            ensure!(!output.exists(), "列印驗證目錄應為空白");
            printing::verify_layout(&doc.pdf, settings, &output)?;
            assert_eq!(open(engine, output)?.info().pages, count as i32);
        }
    }
    assert!(!doc.info().dirty);
    Ok(())
}
