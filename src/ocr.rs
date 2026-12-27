//! Local recognition and a non-painting, Unicode-mapped PDF text layer.
use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt::Write;

use crate::placed_text;
use anyhow::{Context, Result, ensure};
use eframe::egui::{Pos2, Rect, pos2};
use lopdf::{Document, Object, ObjectId, dictionary};
use pdfium_render::prelude::PdfPage;

use crate::pdf::document_point;

#[cfg(any(test, windows))]
mod amounts;
#[cfg(any(test, windows))]
mod fragments;
mod table;

pub struct Word {
    pub text: String,
    pub bounds: Rect,
    pub line: usize,
    // Clockwise quarter turns applied to the raster before recognition.
    pub turns: u8,
    // Residual clockwise skew around the image center, in radians.
    pub tilt: f32,
}

impl Word {
    // Invert the raster rotation in normalized screen coordinates.
    fn page_point(&self, p: Pos2) -> Pos2 {
        match self.turns {
            1 => pos2(p.y, 1.0 - p.x),
            2 => pos2(1.0 - p.x, 1.0 - p.y),
            3 => pos2(1.0 - p.y, p.x),
            _ => p,
        }
    }
}

// A CID identifies both the Unicode character and its measured advance.
// Identical letters need different widths in a narrow and a wide word.
// All map to the same invisible glyph, with separate PDF width entries.
#[derive(Default)]
struct SearchFont {
    cids: BTreeMap<(char, i32), u16>,
    map: Vec<(char, u16)>,
    widths: Vec<Object>,
}

impl SearchFont {
    fn write(&mut self, out: &mut String, text: &str, width: f32) -> Result<()> {
        let advance = (width / text.chars().count() as f32).round().max(1.0) as i32;
        for ch in text.chars() {
            let cid = match self.cids.entry((ch, advance)) {
                Entry::Occupied(entry) => *entry.get(),
                Entry::Vacant(entry) => {
                    let cid = u16::try_from(self.map.len() + 1).context("單頁字元種類過多")?;
                    self.map.push((ch, cid));
                    self.widths.push(advance.into());
                    *entry.insert(cid)
                }
            };
            write!(out, "{cid:04X}")?;
        }
        Ok(())
    }

    fn embed(self, pdf: &mut Document) -> Result<ObjectId> {
        ensure!(!self.map.is_empty(), "本頁沒有可辨識的文字");
        let mut ids = vec![0, 0];
        for _ in &self.map {
            ids.extend_from_slice(&1u16.to_be_bytes());
        }
        let descriptor = dictionary! {
            "Type" => "FontDescriptor", "FontName" => "RDFSearch", "Flags" => 4,
            "FontBBox" => vec![0.into(), (-200).into(), 1000.into(), 800.into()],
            "ItalicAngle" => 0, "Ascent" => 800, "Descent" => -200,
            "CapHeight" => 800, "StemV" => 80,
        };
        placed_text::embed(
            pdf,
            &self.map,
            descriptor,
            include_bytes!("search.ttf").to_vec(),
            ids,
            self.widths,
        )
    }
}

pub fn insert(
    pdf: &mut Document,
    id: ObjectId,
    page: &PdfPage<'_>,
    words: &mut [Word],
) -> Result<()> {
    let mut font = SearchFont::default();
    let to_pdf = |p: Pos2| -> Result<Pos2> {
        let (x, y) = document_point(page, p)?;
        Ok(pos2(x.value, y.value))
    };
    let center = to_pdf(pos2(0.5, 0.5))?;
    let mut stream = String::new();
    table::arrange(words);
    for line in words.chunk_by(|a, b| a.line == b.line) {
        let word = &line[0];
        let mut rect = word.bounds;
        let mut unit = f32::INFINITY;
        for item in line {
            ensure!(
                item.bounds.is_positive() && !item.text.is_empty(),
                "辨識結果範圍無效"
            );
            let gap = item.bounds.left() - rect.right();
            if gap > 0.0 {
                unit = unit.min(gap);
            }
            unit = unit.min(item.bounds.width() / item.text.chars().count() as f32);
            rect = rect.union(item.bounds);
        }
        // PDFium expands loose bounds to include the glyph outline. Our
        // invisible glyph is one em wide. Use the narrowest measured cell
        // as the base so no outline overflows its assigned advance.
        // Windows reports boxes on the deskewed raster. Transform the
        // baseline and its normal in physical PDF units (positive y up).
        // Even a zero-angle round trip via the center can lose low bits.
        // Keep the exact page coordinates for ordinary and quarter-turn scans.
        let rotation =
            (word.tilt != 0.0).then(|| eframe::egui::emath::Rot2::from_angle(-word.tilt));
        let project = |point| -> Result<Pos2> {
            let p = to_pdf(word.page_point(point))?;
            Ok(rotation.map_or(p, |rotate| center + rotate * (p - center)))
        };
        let bottom = project(rect.left_bottom())?;
        let advance = (project(rect.right_bottom())? - bottom) * (unit / rect.width());
        let up = project(rect.left_top())? - bottom;
        let origin = bottom + up * 0.2;
        write!(
            stream,
            "{:.5} {:.5} {:.5} {:.5} {:.5} {:.5} Tm <",
            advance.x, advance.y, up.x, up.y, origin.x, origin.y
        )?;
        // Widths are thousandths of the horizontal text-matrix unit.
        // Fit each word and separator independently, keeping characters
        // within their recognized word on proportional-font scans.
        let units = 1000.0 / unit;
        let mut previous = None;
        for item in line {
            if let Some(right) = previous {
                font.write(&mut stream, " ", (item.bounds.left() - right) * units)?;
            }
            font.write(&mut stream, &item.text, item.bounds.width() * units)?;
            previous = Some(item.bounds.right());
        }
        stream.push_str("> Tj\n");
    }
    let font_id = font.embed(pdf)?;
    let name = placed_text::attach_font(pdf, id, font_id)?;
    let stream = format!("q\nBT\n/{name} 1 Tf\n3 Tr\n{stream}ET\nQ\n");
    // Prepend an isolated stream to avoid inheriting the scan's image transform.
    let overlay = placed_text::add_stream(pdf, dictionary! {}, stream.into_bytes())?;
    let mut contents = vec![Object::Reference(overlay)];
    contents.extend(placed_text::streams(pdf, id)?);
    pdf.get_dictionary_mut(id)?.set("Contents", contents);
    Ok(())
}

#[cfg(windows)]
pub mod windows_ocr {
    use super::*;
    use crate::job::Job;
    use pdfium_render::prelude::{
        PdfBitmap, PdfBitmapFormat, PdfPageRenderRotation, PdfRenderConfig,
    };
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
    use windows::core::HSTRING;

    #[derive(Clone, Copy, Debug, PartialEq, Default)]
    pub enum LanguageChoice {
        #[default]
        TraditionalChinese,
        English,
    }

    impl LanguageChoice {
        fn tag(self) -> &'static str {
            match self {
                Self::TraditionalChinese => "zh-TW",
                Self::English => "en-US",
            }
        }
    }

    #[derive(Clone, Copy)]
    pub struct Languages {
        pub traditional_chinese: bool,
        pub english: bool,
    }

    impl Runtime {
        pub fn available_languages(&self) -> Result<Languages> {
            let supports = |choice: LanguageChoice| {
                let language = Language::CreateLanguage(&HSTRING::from(choice.tag()))?;
                OcrEngine::IsLanguageSupported(&language)
            };
            Ok(Languages {
                traditional_chinese: supports(LanguageChoice::TraditionalChinese)?,
                english: supports(LanguageChoice::English)?,
            })
        }
    }

    impl Languages {
        pub fn pick(self, preferred: LanguageChoice) -> Option<LanguageChoice> {
            match (self.traditional_chinese, self.english) {
                (true, true) => Some(preferred),
                (true, false) => Some(LanguageChoice::TraditionalChinese),
                (false, true) => Some(LanguageChoice::English),
                (false, false) => None,
            }
        }
    }

    #[test]
    fn pack_selection_uses_only_supported_languages() {
        use LanguageChoice::{English, TraditionalChinese};
        for (traditional_chinese, english, preferred, expected) in [
            (true, true, English, Some(English)),
            (true, true, TraditionalChinese, Some(TraditionalChinese)),
            (false, true, TraditionalChinese, Some(English)),
            (true, false, English, Some(TraditionalChinese)),
            (false, false, TraditionalChinese, None),
        ] {
            assert_eq!(
                Languages {
                    traditional_chinese,
                    english
                }
                .pick(preferred),
                expected
            );
        }
    }

    #[derive(Clone, Copy, PartialEq, Default)]
    pub enum Direction {
        #[default]
        Auto,
        Upright,
        Right,
        Inverted,
        Left,
    }

    impl Direction {
        pub const OPTIONS: [Self; 5] = [
            Self::Auto,
            Self::Upright,
            Self::Left,
            Self::Right,
            Self::Inverted,
        ];

        pub fn label(self) -> &'static str {
            match self {
                Self::Auto => "自動判斷",
                Self::Upright => "照原方向",
                Self::Right => "右轉 90°",
                Self::Inverted => "轉 180°",
                Self::Left => "左轉 90°",
            }
        }

        fn turns(self) -> u8 {
            match self {
                Self::Right => 1,
                Self::Inverted => 2,
                Self::Left => 3,
                Self::Auto | Self::Upright => 0,
            }
        }
    }

    // Windows OCR has no word confidence scores. Prefer coherent words
    // over a scattering of isolated symbols. Manual orientation always wins.
    fn score(words: &[Word]) -> usize {
        words
            .iter()
            .map(|word| {
                let count = word.text.chars().filter(|c| c.is_alphanumeric()).count();
                if count < 2 { 0 } else { count }
            })
            .sum()
    }

    pub struct Recognizer<'a> {
        engine: OcrEngine,
        choice: LanguageChoice,
        runtime: &'a Runtime,
    }

    // Windows class factories can be reused between language queries and
    // recognition. Keep this apartment alive for the whole worker lifetime.
    // An apartment guard must never move to another thread.
    pub struct Runtime(std::marker::PhantomData<std::rc::Rc<()>>);

    impl Runtime {
        pub fn init() -> windows::core::Result<Self> {
            // SAFETY: this worker keeps the guard until all recognizers drop.
            unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
            Ok(Self(std::marker::PhantomData))
        }
    }

    impl Drop for Runtime {
        fn drop(&mut self) {
            // SAFETY: paired with the successful initialization on this worker.
            unsafe { RoUninitialize() };
        }
    }

    impl Runtime {
        pub fn recognizer(&self, choice: LanguageChoice) -> Result<Recognizer<'_>> {
            let tag = choice.tag();
            let language = Language::CreateLanguage(&HSTRING::from(tag))?;
            let engine = OcrEngine::TryCreateFromLanguage(&language)
                .with_context(|| format!("請在 Windows 語言設定中安裝 {tag} 的光學字元辨識功能"))?;
            Ok(Recognizer {
                engine,
                choice,
                runtime: self,
            })
        }
    }

    impl Recognizer<'_> {
        pub fn recognize(
            &self,
            page: &PdfPage<'_>,
            direction: Direction,
            job: &Job,
        ) -> Result<Vec<Word>> {
            let limit = OcrEngine::MaxImageDimension()?.min(3600) as f32;
            let scale = match self.choice {
                LanguageChoice::English => 3.0,
                LanguageChoice::TraditionalChinese => 1.6,
            };
            let mut image = Self::raster(page, scale, limit, job)?;
            if image
                .as_raw()
                .iter()
                .all(|value| *value == image.as_raw()[0])
            {
                return Ok(Vec::new());
            }
            let mut words = self.orient(page, &image, direction, job)?;
            if self.choice == LanguageChoice::English {
                return Ok(words);
            }

            // A fixed large raster also loses Chinese text on large headings.
            // Use the measured glyph height in the winning orientation to
            // retry small print once. Re-render the PDF, never the thumbnail.
            let turns = words.first().map_or(direction.turns(), |w| w.turns);
            let height = if turns % 2 == 0 {
                image.height()
            } else {
                image.width()
            };
            let small = words
                .iter()
                .filter(|w| w.bounds.height() * (height as f32) < 19.0)
                .count();
            if (words.is_empty() || small * 2 > words.len())
                && image.width().max(image.height()) < limit as u32
            {
                let detail = Self::raster(page, 2.75, limit, job)?;
                let retry = if words.is_empty() {
                    self.orient(page, &detail, direction, job)?
                } else {
                    self.read_turn(&detail, turns, job)?
                };
                if score(&retry) >= score(&words) && !retry.is_empty() {
                    words = retry;
                    image = detail;
                }
            }
            // A missing secondary language must never disable Chinese OCR.
            if amounts::fragmented(&words)
                && let Ok(english) = self.runtime.recognizer(LanguageChoice::English)
                && let Ok(numbers) = english.read_turn(&image, words[0].turns, job)
            {
                amounts::reconcile(&mut words, numbers);
            }
            // Reread only when a tilted line has been broken into glyph
            // parts. A smaller raster can restore large, dense characters.
            // An optional pass must not discard the original recognition.
            if fragments::needs_retry(&words)
                && let Ok(overview) = Self::raster(page, 1.35, limit, job)
                && let Ok(retry) = self.read_turn(&overview, words[0].turns, job)
            {
                fragments::reconcile(&mut words, &retry);
            }
            job.check()?;
            Ok(words)
        }

        fn raster(
            page: &PdfPage<'_>,
            scale: f32,
            limit: f32,
            job: &Job,
        ) -> Result<image::GrayImage> {
            let size = eframe::egui::vec2(page.width().value, page.height().value);
            ensure!(
                size.is_finite() && size.min_elem() > 0.0,
                "無法讀取掃描頁尺寸"
            );
            let pixels = size * scale.min(limit / size.max_elem());
            // Gray8 is the recognition engine's input format. Render directly
            // into that buffer. Four-byte alignment avoids per-row padding
            // when PDFium writes to a packed, single-channel image.
            let width = (pixels.x.round().max(1.0) as u32)
                .next_multiple_of(4)
                .min(limit as u32 & !3);
            let height = pixels.y.round().max(1.0) as u32;
            ensure!(width > 0 && height > 0, "無效的掃描頁尺寸");
            job.check()?;
            let mut image = image::GrayImage::from_pixel(width, height, image::Luma([255]));
            {
                let mut bitmap = PdfBitmap::from_bytes(
                    width as i32,
                    height as i32,
                    PdfBitmapFormat::Gray,
                    image.as_mut(),
                )?;
                page.render_into_bitmap_with_config(
                    &mut bitmap,
                    &PdfRenderConfig::new()
                        .set_target_size(width as i32, height as i32)
                        .set_format(PdfBitmapFormat::Gray)
                        .use_grayscale_rendering(true)
                        .set_reverse_byte_order(false)
                        .clear_before_rendering(false)
                        .render_annotations(false)
                        .render_form_data(false),
                )?;
            }
            Ok(image)
        }

        fn read_turn(&self, image: &image::GrayImage, turns: u8, job: &Job) -> Result<Vec<Word>> {
            job.check()?;
            let result = match turns {
                1 => self.read(&image::imageops::rotate90(image), turns),
                2 => self.read(&image::imageops::rotate180(image), turns),
                3 => self.read(&image::imageops::rotate270(image), turns),
                _ => self.read(image, 0),
            };
            job.check()?;
            result
        }

        fn orient(
            &self,
            page: &PdfPage<'_>,
            image: &image::GrayImage,
            direction: Direction,
            job: &Job,
        ) -> Result<Vec<Word>> {
            let read = |turns| self.read_turn(image, turns, job);
            let Direction::Auto = direction else {
                return read(direction.turns());
            };
            // The bitmap can already contain an upside-down page with no
            // /Rotate entry. Windows sometimes returns many spurious words
            // for it, so always compare the opposite reading direction.
            let mut best = read(0)?;
            let mut best_score = score(&best);
            let sideways = matches!(
                page.rotation()?,
                PdfPageRenderRotation::Degrees90 | PdfPageRenderRotation::Degrees270
            );
            for turns in [2, 3, 1] {
                if turns == 3 && !sideways && best_score >= 16 {
                    break;
                }
                let candidate = read(turns)?;
                let quality = score(&candidate);
                if quality > best_score {
                    best = candidate;
                    best_score = quality;
                }
            }
            Ok(best)
        }

        fn read(&self, image: &image::GrayImage, turns: u8) -> Result<Vec<Word>> {
            let (width, height) = image.dimensions();
            let buffer = DataWriter::new()?;
            buffer.WriteBytes(image.as_raw())?;
            let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
                &buffer.DetachBuffer()?,
                BitmapPixelFormat::Gray8,
                width as i32,
                height as i32,
            )?;
            let result = self.engine.RecognizeAsync(&bitmap)?.get()?;
            let tilt = result
                .TextAngle()
                .and_then(|angle| angle.Value())
                .unwrap_or_default() as f32;
            let tilt = if tilt.is_finite() {
                tilt.to_radians()
            } else {
                0.0
            };
            let mut words: Vec<Word> = Vec::new();
            for line in result.Lines()? {
                let start = words.len();
                for item in line.Words()? {
                    let text = item.Text()?.to_string().trim().to_owned();
                    let b = item.BoundingRect()?;
                    if text.is_empty() || b.Width <= 0.0 || b.Height <= 0.0 {
                        continue;
                    }
                    let bounds = Rect::from_min_max(
                        pos2(b.X / width as f32, b.Y / height as f32),
                        pos2(
                            (b.X + b.Width) / width as f32,
                            (b.Y + b.Height) / height as f32,
                        ),
                    );
                    // Keep adjacent Han characters on the same baseline in
                    // one run. Readers otherwise infer spaces between them.
                    if words.len() > start {
                        let previous = words.last_mut().unwrap();
                        let gap = bounds.left() - previous.bounds.right();
                        let cell = previous.bounds.width() / previous.text.chars().count() as f32;
                        if !text.is_ascii()
                            && !previous.text.is_ascii()
                            && gap.abs() < cell * 0.75
                            && (bounds.center().y - previous.bounds.center().y).abs()
                                < previous.bounds.height() * 0.55
                        {
                            previous.bounds = previous.bounds.union(bounds);
                            previous.text.push_str(&text);
                            continue;
                        }
                    }
                    words.push(Word {
                        text,
                        bounds,
                        line: start,
                        turns,
                        tilt,
                    });
                }
            }
            Ok(words)
        }
    }
}
