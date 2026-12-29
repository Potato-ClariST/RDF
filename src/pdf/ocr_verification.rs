//! Windows OCR regression suite. Generated bilingual input and independent
//! checks live in scripts/verify_windows_ocr.py.
use super::*;
use crate::job::Job;
use crate::ocr::windows_ocr::{Direction, LanguageChoice};
use crate::page_text::Selection;

const EN: &str = "Project Archive";
const ZH: &str = "繁體中文文件";

/// Run with ordinary Windows tests, including on hosts without the bilingual
/// fixtures. Opening the dialog twice used to invalidate the language factory.
pub(super) fn verify_installed(engine: &Engine) -> Result<()> {
    let mut sample = Document::new(example(engine)?, None);
    let mut installed = None;
    for _ in 0..2 {
        let Event::OcrLanguages(supported) = sample.handle(engine, Request::OcrLanguages)? else {
            anyhow::bail!("unexpected response to OCR language query");
        };
        installed = supported.and_then(|packs| packs.pick(LanguageChoice::English));
    }
    let Some(language) = installed else {
        // Windows Server may lack the OCR component or have no installed pack.
        eprintln!("No supported OCR pack for the Windows sample scan");
        return Ok(());
    };
    if language != LanguageChoice::English {
        // The bundled sample is English. Still check lifetime on zh-TW hosts.
        engine.ocr()?.recognizer(language)?;
        return Ok(());
    }

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("sample.png");
    sample.handle(
        engine,
        Request::ExportImage {
            page: 0,
            path: path.clone(),
        },
    )?;
    let mut scan = Document::new(image_document(engine, &[path])?, None);
    assert!(text_layer(&scan.pdf, 0)?.image_only());
    let key = Render {
        page: 0,
        width: 640,
    };
    let original = draw(&scan.pdf, key)?;
    let result = scan.handle(
        engine,
        Request::Ocr {
            first: 0,
            last: 0,
            language,
            direction: Direction::Upright,
            job: Job::default(),
        },
    )?;
    assert!(matches!(result, Event::Recognized(_, 0, 1, 0)));
    let saved = dir.path().join("searchable.pdf");
    scan.save(&saved)?;
    let reopened = open(engine, saved)?;
    assert_eq!(draw(&reopened.pdf, key)?, original);
    assert_eq!(search(&reopened.pdf, "practical guide").len(), 1);
    eprintln!("Windows OCR found the heading on the reopened sample scan");
    Ok(())
}

pub(super) fn verify(engine: &Engine, root: PathBuf) -> Result<()> {
    let languages = engine.ocr()?.available_languages()?;
    ensure!(
        languages.traditional_chinese && languages.english,
        "install both en-US and zh-TW Windows OCR"
    );
    for name in [
        "Orders",
        "Skew",
        "AnglesEn",
        "AnglesZh",
        "CutScans",
        "BigScan",
        "SmallScan",
        "BakedEn",
        "BakedZh",
    ] {
        let turns = name.starts_with("Angles") || name.starts_with("Baked");
        let mut doc = open(engine, root.join(format!("{name}.pdf")))?;
        let count = if turns { 4 } else { 2 };
        let mut originals = Vec::new();
        for page in 0..count {
            assert!(text_layer(&doc.pdf, page)?.image_only());
            originals.push(draw(&doc.pdf, Render { page, width: 900 })?);
        }
        assert!(doc.search_index.search(&doc.pdf, EN).is_empty());
        assert!(doc.search_index.search(&doc.pdf, ZH).is_empty());
        let languages = [LanguageChoice::English, LanguageChoice::TraditionalChinese];
        for first in 0..if turns { 1 } else { 2 } {
            let language = if turns {
                languages[usize::from(name.ends_with("Zh"))]
            } else {
                languages[first as usize]
            };
            let last = if turns { 3 } else { first };
            // Reopening and cancelling the picker must not destroy the
            // Windows runtime before creating the next recognizer.
            for _ in 0..2 {
                let Event::OcrLanguages(Some(available)) =
                    doc.handle(engine, Request::OcrLanguages)?
                else {
                    anyhow::bail!("missing language information");
                };
                assert_eq!(available.pick(language), Some(language));
            }
            let event = doc
                .handle(
                    engine,
                    Request::Ocr {
                        first,
                        last,
                        language,
                        direction: Direction::Auto,
                        job: Job::default(),
                    },
                )
                .with_context(|| format!("recognize {name} pages {first} through {last}"))?;
            assert!(
                matches!(event, Event::Recognized(_, _, changed, _) if changed == (last-first+1) as usize)
            );
        }
        let out = root.join(format!("{name}-saved.pdf"));
        doc.save(&out)?;
        while doc.search_index.prepare_next(&doc.pdf) {}
        let mut reopened = open(engine, out)?;
        for (index, before) in originals.iter().enumerate() {
            let page = index as i32;
            let zh = if turns {
                name.ends_with("Zh")
            } else {
                page == 1
            };
            let phrase = if zh { ZH } else { EN };
            let key = Render { page, width: 900 };
            let turn = if turns { index } else { 0 };
            let point = |x: f32| {
                let (x, y) = if name == "CutScans" {
                    ((600.0 * x - 15.0) / 575.0, (800.0 * 0.19 - 15.0) / 770.0)
                } else if name == "Skew" {
                    // Matches the rotation of a 600 x 800 point scan around
                    // its center in the synthetic Windows test document.
                    let radians = if zh { 4.0_f32 } else { -4.0_f32 }.to_radians();
                    let p = eframe::egui::emath::Rot2::from_angle(radians)
                        * eframe::egui::vec2(600.0 * (x - 0.5), 800.0 * (0.19 - 0.5));
                    (p.x / 600.0 + 0.5, p.y / 800.0 + 0.5)
                } else if name == "Orders" {
                    (x, if zh { 0.09 } else { 0.095 })
                } else {
                    (x, 0.19)
                };
                match turn {
                    1 => pos2(1.0 - y, x),
                    2 => pos2(1.0 - x, 1.0 - y),
                    3 => pos2(y, 1.0 - x),
                    _ => pos2(x, y),
                }
            };
            for current in [&mut doc, &mut reopened] {
                assert!(
                    &draw(&current.pdf, key)? == before,
                    "paint changed on {name}/{page}"
                );
                let layer = text_layer(&current.pdf, page)?;
                assert!(!layer.image_only());
                assert!(layer.runs.is_empty());
                let full = visible_text(&current.pdf.pages().get(page)?)?;
                assert!(
                    full.contains(phrase) && full.contains("2486"),
                    "{name}/{page} {full:?}"
                );
                assert!(
                    current
                        .search_index
                        .search(&current.pdf, phrase)
                        .iter()
                        .any(|m| m.page == page)
                );
                if name == "Orders" {
                    let rows = if zh {
                        [
                            "品名 數量 金額",
                            "包裝用紙 24 32.50",
                            "透明文件夾 48 98.00",
                            "檔案夾 12 54.00",
                            "應付總額 184.50",
                        ]
                    } else {
                        [
                            "Description Quantity Total",
                            "Packing paper 24 32.50",
                            "Document sleeves 48 98.00",
                            "Archive folders 12 54.00",
                            "Total amount due 184.50",
                        ]
                    };
                    for row in rows {
                        assert!(full.lines().any(|v| v == row), "{name}/{page}: {full:?}");
                        let found = layer.matches(row);
                        assert_eq!(found.len(), 1, "{name}/{page} missing row {row}");
                        let Selection { anchor, end } = found[0];
                        assert_eq!(
                            layer.copied_text(Selection {
                                anchor: end,
                                end: anchor
                            }),
                            row
                        );
                    }
                    for value in ["32.50", "98.00", "54.00", "184.50"] {
                        let hits = layer.matches(value);
                        assert_eq!(hits.len(), 1, "{name}/{page} missing {value}: {full:?}");
                        assert_eq!(layer.copied_text(hits[0]), value);
                    }
                }
                let hits = layer.matches(phrase);
                assert_eq!(hits.len(), 1, "{name}/{page} {full:?}");
                assert_eq!(layer.copied_text(hits[0]), phrase);
                if name == "Skew" {
                    let mut shapes = layer.highlight_shapes(hits[0]);
                    assert!(matches!(
                        shapes.next(),
                        Some(crate::page_text::TextHighlight::Tilted(_))
                    ));
                    assert!(shapes.next().is_none(), "stripe in {name}/{page}");
                }
                if name != "Orders" {
                    // A nearest-glyph hit can snap across a gap. Require the
                    // actual final glyph to reach the ink of the last letter.
                    let edge = point(if zh { 0.428 } else { 0.497 });
                    let last = layer.glyphs[hits[0].end].bounds.unwrap();
                    assert!(
                        last.contains(edge),
                        "{name}/{page} short highlight {last:?}"
                    );
                }
                if name == "Orders" && !zh {
                    // The left edge of the printed P is at x=0.095. The
                    // uncorrected Windows box started near x=0.107.
                    let first = layer.glyphs[hits[0].anchor].bounds.unwrap();
                    assert!(first.contains(point(0.100)), "heading start {first:.4?}");
                }
                let pick = |x| {
                    layer
                        .nearest(point(x), layer.size, 5.0)
                        .unwrap_or_else(|| panic!("{name}/{page} missing hit at {x}"))
                };
                let selection = Selection {
                    anchor: pick(match (name, zh) {
                        ("Orders", false) => 0.104,
                        ("Orders", true) => 0.124,
                        _ => 0.09,
                    }),
                    end: pick(match (name, zh) {
                        ("Orders", true) => 0.362,
                        ("Orders", false) => 0.394,
                        (_, true) => 0.433,
                        (_, false) => 0.492,
                    }),
                };
                assert_eq!(
                    layer.copied_text(selection),
                    phrase,
                    "{name}/{page} {full:?}"
                );
                assert!(layer.highlights(hits[0]).all(|r| {
                    r.intersects(Rect::from_two_pos(point(0.08), point(0.505)).expand(0.02))
                }));
            }
            if name == "Orders" {
                let copy_all = |doc: &Document<'_>| -> Result<String> {
                    let layer = text_layer(&doc.pdf, page)?;
                    Ok(layer.copied_text(Selection {
                        anchor: 0,
                        end: layer.glyphs.len() - 1,
                    }))
                };
                let expected = copy_all(&reopened)?;
                for angle in [90, 180, 270] {
                    reopened.edit(engine, page, Edit::Rotate)?;
                    assert_eq!(copy_all(&reopened)?, expected, "turn {angle}/{page}");
                }
                for _ in 0..3 {
                    reopened.restore(engine, true)?;
                }
                assert_eq!(copy_all(&reopened)?, expected);
            }
            // Keep the OCR-only PDF above pristine for the pixel comparison.
            // The separate copy exercises a real edit after opening that PDF.
            let heading = text_layer(&reopened.pdf, page)?.matches(phrase)[0];
            reopened.edit(
                engine,
                page,
                Edit::Review(
                    Review::Text(crate::review::Markup::Underline, heading),
                    crate::review::BLUE,
                ),
            )?;
            eprintln!("OCR {name}/{page} verified {phrase}");
        }
        reopened.save(&root.join(format!("{name}-underlined.pdf")))?;
    }
    Ok(())
}
