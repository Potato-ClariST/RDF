//! A clean-room page reconstruction. Source PDF objects, resources, original
//! fonts and image encodings have no route into the writer. The only inputs
//! are sanitized RGB pixels, fixed display primitives and tested text runs.
use super::{Mark, blacken, pixel_rect, raster, render, validate};
use crate::job::Job;
use anyhow::{Context, Result, ensure};
use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};
use image::RgbImage;
use pdfium_render::prelude::*;

mod collect;
mod writer;

const LIMIT: usize = 192 * 1024 * 1024;
const TOO_BIG: &str = "遮蔽副本超過 192 MiB。請先分割文件。";
const INVALID: &str = "未能確認每頁的畫面及文字範圍。未寫入副本，請改選整份文件轉成圖片。";
const EMPTY: &str = "找不到可安全保留的文字或圖形。未寫入副本，請改選整份文件轉成圖片。";
const UNIT: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.));

#[derive(Default, Debug)]
pub(crate) struct Summary {
    pub pages: usize,
    pub reconstructed: usize,
    pub characters: usize,
    pub drawings: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Face {
    Standard(&'static str),
    Local(bool),
}

struct Text {
    value: String,
    face: Face,
    color: [u8; 3],
    size: f32,
    matrix: PdfMatrix,
    glyphs: Vec<Rect>,
}

enum Paint {
    Text(Text),
    Drawing(String),
}

struct Item {
    pixels: Rect,
    paint: Paint,
}

fn dimensions(image: &RgbImage) -> Vec2 {
    vec2(image.width() as f32, image.height() as f32)
}

fn ink(image: &RgbImage, area: Rect) -> bool {
    (area.min.y as u32..area.max.y as u32).any(|y| {
        (area.min.x as u32..area.max.x as u32)
            .any(|x| image.get_pixel(x, y).0.iter().any(|v| *v < 240))
    })
}

fn matches_pixels(item: &Item, source: &RgbImage, proof: &RgbImage) -> bool {
    let area = item.pixels;
    let stride = source.width() as usize * 3;
    let x = area.min.x as usize * 3..area.max.x as usize * 3;
    let same = (area.min.y as usize..area.max.y as usize).all(|y| {
        let offset = y * stride;
        let region = offset + x.start..offset + x.end;
        source.as_raw()[region.clone()] == proof.as_raw()[region]
    });
    same && match &item.paint {
        Paint::Text(run) => run.glyphs.iter().all(|&rect| ink(proof, rect)),
        Paint::Drawing(_) => ink(proof, area),
    }
}

fn reconstruct(
    engine: &Pdfium,
    page: &PdfPage<'_>,
    size: Vec2,
    marks: &[Rect],
    photo: &mut RgbImage,
    job: &Job,
) -> Result<Vec<Item>> {
    let mut items = collect::visible(page, size, dimensions(photo), marks, job)?;
    if items.is_empty() {
        return Ok(items);
    }
    // The temporary proof document lives only in memory. A failed local font
    // subset must not cause any of its character map to appear in the output.
    let mut trial = writer::trial(size, &items);
    if trial.is_err() {
        items.retain(|item| {
            !matches!(
                &item.paint,
                Paint::Text(Text {
                    face: Face::Local(_),
                    ..
                })
            )
        });
        if items.is_empty() {
            return Ok(items);
        }
        trial = writer::trial(size, &items);
    }
    job.check()?;
    let trial = trial?;
    let doc = engine.load_pdf_from_byte_slice(&trial, None)?;
    let (_, proof) = render(&doc.pages().get(0)?)?;
    ensure!(photo.dimensions() == proof.dimensions(), INVALID);
    let stride = photo.width() as usize * 3;
    let mut kept = Vec::new();
    for item in items {
        job.check()?;
        if !matches_pixels(&item, photo, &proof) {
            continue;
        }
        // The rectangles are disjoint, and the proof on white matched the
        // sanitized source exactly. Remove the matching raster area so there
        // is only one representation of the retained content.
        let r = item.pixels;
        for y in r.min.y as usize..r.max.y as usize {
            let a = y * stride + r.min.x as usize * 3;
            let b = y * stride + r.max.x as usize * 3;
            photo.as_mut()[a..b].fill(255);
        }
        kept.push(item);
    }
    Ok(kept)
}

struct Expected {
    runs: Vec<(String, Rect)>,
    drawings: usize,
    raster: bool,
}

fn verify_content(
    page: &PdfPage<'_>,
    expected: &Expected,
    marks: &[Rect],
    pixels: Vec2,
    job: &Job,
) -> Result<()> {
    let mut runs = expected.runs.iter();
    let (mut paths, mut images) = (0, 0);
    let text = page.text()?;
    ensure!(page.annotations().is_empty(), INVALID);
    for object in page.objects().iter() {
        job.check()?;
        if let Some(line) = object.as_text_object() {
            ensure!(
                line.render_mode() == PdfPageTextRenderMode::FilledUnstroked,
                INVALID
            );
            let actual = text.for_object(line);
            let (wanted, _) = runs.next().context(INVALID)?;
            // PDFium can synthesize a separator before the next run, in
            // particular across a fresh redaction gap. Match all printable
            // characters and internal spaces exactly.
            let read = actual.trim_matches([' ', '\r', '\n']);
            ensure!(read == wanted, INVALID);
        } else if object.as_path_object().is_some() {
            paths += 1;
        } else if object.as_image_object().is_some() {
            images += 1;
        } else {
            anyhow::bail!(INVALID);
        }
    }
    ensure!(
        runs.next().is_none()
            && paths == expected.drawings
            && images == usize::from(expected.raster),
        INVALID
    );
    let mut count = 0usize;
    let mut region = Rect::NOTHING;
    for ch in text.chars().iter() {
        if count.is_multiple_of(256) {
            job.check()?;
        }
        let c = ch.unicode_char().context(INVALID)?;
        if c.is_whitespace() {
            continue;
        }
        count += 1;
        let rect = crate::pdf::viewport_bounds(page, ch.tight_bounds()?)?;
        ensure!(
            rect.is_finite() && rect.is_positive() && UNIT.contains_rect(rect),
            INVALID
        );
        let area = pixel_rect(rect, pixels, 0.);
        ensure!(!marks.iter().any(|mark| mark.intersects(area)), INVALID);
        // PDFium may arrange the extracted characters in a different reading
        // order. Every glyph must nevertheless lie wholly inside one of the
        // disjoint, pixel-verified text regions cleared from the background.
        if !region.contains_rect(area) {
            region = expected
                .runs
                .iter()
                .find(|(_, r)| r.contains_rect(area))
                .map(|(_, r)| *r)
                .context(INVALID)?;
        }
    }
    let wanted = expected
        .runs
        .iter()
        .flat_map(|(s, _)| s.chars())
        .filter(|c| !c.is_whitespace())
        .count();
    ensure!(count == wanted, INVALID);
    Ok(())
}

fn proof(
    engine: &Pdfium,
    data: &[u8],
    source: &PdfDocument<'_>,
    marks: &[Vec<Rect>],
    expected: &[Expected],
    job: &Job,
) -> Result<()> {
    let clean = engine
        .load_pdf_from_byte_slice(data, None)
        .context(INVALID)?;
    ensure!(clean.pages().len() == source.pages().len(), INVALID);
    for (index, mask) in marks.iter().enumerate() {
        job.check()?;
        let original = source.pages().get(index as i32)?;
        let (size, mut pixels) = render(&original)?;
        for &bounds in mask {
            job.check()?;
            blacken(&mut pixels, bounds);
        }
        job.check()?;
        let page = clean.pages().get(index as i32)?;
        let (actual, view) = render(&page)?;
        ensure!(
            (actual - size).abs().max_elem() < 0.001 && view == pixels,
            INVALID
        );
        let dimensions = dimensions(&pixels);
        let blocked = mask
            .iter()
            .map(|&m| pixel_rect(m, dimensions, 1.))
            .collect::<Vec<_>>();
        verify_content(&page, &expected[index], &blocked, dimensions, job)
            .with_context(|| format!("核對第 {} 頁文字與圖形", index + 1))?;
    }
    Ok(())
}

pub(crate) fn export(
    engine: &Pdfium,
    source: &PdfDocument<'_>,
    marks: &[Mark],
    job: &Job,
) -> Result<(Vec<u8>, Summary)> {
    job.check()?;
    validate(source, marks)?;
    ensure!(
        source.signatures().is_empty()
            && matches!(
                source.permissions().security_handler_revision(),
                Ok(PdfSecurityHandlerRevision::Unprotected)
            ),
        "受保護或已簽署的文件不能執行遮蔽"
    );
    let pages = source.pages();
    ensure!(
        pages.len() <= 256 && marks.len() <= 2048,
        "保留文字與圖形時最多處理 256 頁及 2048 處標記"
    );
    let mut masks = vec![Vec::<Rect>::new(); pages.len() as usize];
    for mark in marks {
        let page = &mut masks[mark.page as usize];
        // Repeated drags over the same area need only be painted once.
        if !page.iter().any(|r| r.contains_rect(mark.bounds)) {
            page.retain(|r| !mark.bounds.contains_rect(*r));
            page.push(mark.bounds);
        }
    }
    let mut summary = Summary {
        pages: masks.len(),
        ..Summary::default()
    };
    let mut pdf = writer::Clean::new();
    let mut expected = Vec::new();
    for (index, mask) in masks.iter().enumerate() {
        job.start_page(index as i32)?;
        let page = pages.get(index as i32)?;
        let (size, mut photo) = render(&page)?;
        let pixels = dimensions(&photo);
        let mut blocked = Vec::new();
        for &bounds in mask {
            job.check()?;
            blacken(&mut photo, bounds);
            blocked.push(pixel_rect(bounds, pixels, 1.));
        }
        let items = reconstruct(engine, &page, size, &blocked, &mut photo, job)?;
        job.check()?;
        let mut content = Expected {
            runs: Vec::new(),
            drawings: 0,
            raster: !photo.as_raw().iter().all(|v| *v == 255),
        };
        summary.reconstructed += usize::from(!items.is_empty());
        for item in &items {
            match &item.paint {
                Paint::Text(run) => {
                    summary.characters += run.glyphs.len();
                    content.runs.push((run.value.clone(), item.pixels));
                }
                Paint::Drawing(_) => {
                    summary.drawings += 1;
                    content.drawings += 1;
                }
            }
        }
        ensure!(
            summary.characters <= 2_000_000 && summary.drawings <= 100_000,
            "可保留內容過多，請先分割文件"
        );
        pdf.page(size, content.raster.then_some(photo), &items)?;
        expected.push(content);
    }
    ensure!(summary.reconstructed > 0, EMPTY);
    job.check()?;
    let data = pdf.finish()?;
    proof(engine, &data, source, &masks, &expected, job)?;
    job.check()?;
    Ok((data, summary))
}
