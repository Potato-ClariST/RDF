//! Portable side-by-side snapshots. Include rendered pages, static labels
//! and local bookmarks only. Do not copy links, actions or source PDF objects.
use super::*;
use crate::placed_text::{Font, add_stream};
use image::codecs::jpeg::JpegEncoder;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use pdfium_render::prelude::PdfMatrix;
use std::{collections::BTreeSet, fmt::Write};

const W: i32 = 842;
const H: i32 = 595;
const MAX_REPORT: usize = 96 * 1024 * 1024;
const LIMIT: &str = "比較報告超過 96 MiB，請改用較短的文件";
const OLD: &str = "0.83 0.16 0.12";
const NEW: &str = "0.0 0.45 0.39";
const INK: &str = "0.09 0.17 0.26";
const MUTED: &str = "0.25 0.32 0.42";

struct Label {
    text: String,
    x: f32,
    y: f32,
    width: f32,
    size: f32,
    color: &'static str,
}

struct Sheet {
    row: Option<usize>,
    bookmark: String,
    labels: Vec<Label>,
}

impl Sheet {
    fn new(row: Option<usize>) -> Self {
        Self {
            row,
            bookmark: String::new(),
            labels: Vec::new(),
        }
    }
    fn label(
        &mut self,
        text: impl Into<String>,
        x: f32,
        y: f32,
        width: f32,
        size: f32,
        color: &'static str,
    ) {
        self.labels.push(Label {
            text: text.into(),
            x,
            y,
            width,
            size,
            color,
        });
    }
}

fn english_label(row: &Row) -> String {
    let mut words = Vec::new();
    if row.link.id.old.is_none() {
        words.push("Added");
    }
    if row.link.id.new.is_none() {
        words.push("Removed");
    }
    if row.link.moved {
        words.push("Moved");
    }
    if row.diff.text {
        words.push("Text");
    }
    if row.diff.geometry {
        words.push("Geometry");
    }
    if row.diff.image && !row.diff.text && !row.diff.geometry {
        words.push("Visual");
    }
    if words.is_empty() {
        words.push("Same");
    }
    words.join(" + ")
}

fn sheets(doc: &Comparison, verified: &HashSet<PairId>, zh: bool) -> Vec<Sheet> {
    let tr = |cn: &'static str, en: &'static str| if zh { cn } else { en };
    let id = |path: &Path| {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect::<String>()
    };
    let mut summary = Sheet::new(None);
    summary.bookmark = tr("比較摘要", "Summary").into();
    summary.label("RDF   /   COMPARE", 42., 550., 380., 12., NEW);
    summary.label(
        tr("文件比較報告", "Document comparison"),
        42.,
        492.,
        760.,
        30.,
        INK,
    );
    let stats = doc.stats(verified);
    for side in 0..2 {
        let base = 406. - side as f32 * 55.;
        let label = if side == 0 {
            tr("原始文件", "Original")
        } else {
            tr("新版本", "Revised")
        };
        summary.label(
            format!("{label}  /  {} {}", doc.pages(side), tr("頁", "pages")),
            42.,
            base,
            160.,
            14.,
            MUTED,
        );
        summary.label(id(doc.path(side)), 215., base, 580., 16., INK);
    }
    let counts = [
        (tr("新增", "Added"), stats.inserted),
        (tr("刪除", "Removed"), stats.removed),
        (tr("修改", "Edited"), stats.changed),
        (tr("移動", "Moved"), stats.moved),
        (tr("相同", "Same"), stats.equal),
        (tr("待覆核", "Review"), stats.pending),
    ];
    for (i, (label, count)) in counts.into_iter().enumerate() {
        let x = 42. + i as f32 * 128.;
        summary.label(label, x, 254., 114., 13., MUTED);
        summary.label(count.to_string(), x, 210., 114., 25., INK);
    }
    summary.label(tr("僅列出差異及需覆核的頁面。移動與修改可重疊。重複頁或手動配對請核對頁碼。",
        "Only differences and review items follow. A moved page can also be edited. Check uncertain matches."),42.,129.,760.,12.,MUTED);
    summary.label(tr("依文字及 896 像素寬的頁面影像比對，掃描頁只比畫面。極細微差異及隱藏資料可能未列出。",
        "Compares text and images up to 896 px wide. Scans are visual only. Fine or hidden changes may be missed."),42.,104.,760.,12.,MUTED);
    summary.label(tr("左側紅框標示原始文件，右側綠框標示新版本。文字摘錄以方括號標出變動範圍。",
        "Red marks the original. Green marks the revision. Brackets surround the changed text span."),42.,79.,760.,12.,MUTED);
    if !zh {
        summary.label(
            "Labels use the available report font. Page images preserve the original scripts.",
            42.,
            54.,
            760.,
            11.,
            MUTED,
        );
    }
    let mut result = vec![summary];
    for (i, row) in doc
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.interesting())
    {
        let mut detail = Sheet::new(Some(i));
        let state = if verified.contains(&row.link.id) {
            tr("已覆核", "Checked")
        } else if row.link.confidence.uncertain() {
            tr("待覆核", "Review needed")
        } else {
            tr("自動比對", "Automatic")
        };
        let confidence = if zh {
            row.link.confidence.label()
        } else {
            match row.link.confidence {
                Confidence::Exact => "Exact",
                Confidence::Likely => "Likely",
                Confidence::Review => "Uncertain",
                Confidence::Unpaired => "Unpaired",
                Confidence::Manual => "Manual",
                Confidence::Repeated => "Repeated",
            }
        };
        let title = if zh { row.label() } else { english_label(row) };
        let source = |n: Option<usize>| n.map_or_else(|| "–".into(), |p| (p + 1).to_string());
        let id = row.link.id;
        let review = if row.link.confidence.uncertain() || verified.contains(&id) {
            format!("  {state}")
        } else {
            String::new()
        };
        detail.bookmark = format!(
            "{:02}  {title}  {} → {}{review}",
            result.len(),
            source(id.old),
            source(id.new),
        );
        detail.label(
            format!("{:02}  /  {title}", result.len()),
            32.,
            555.,
            454.,
            19.,
            INK,
        );
        detail.label(
            format!("{confidence}    /    {state}"),
            510.,
            555.,
            300.,
            13.,
            MUTED,
        );
        for (side, page) in [row.link.id.old, row.link.id.new].into_iter().enumerate() {
            let x = 32. + side as f32 * 398.;
            let label = if side == 0 {
                tr("原始文件", "Original")
            } else {
                tr("新版本", "Revised")
            };
            let num = page
                .map(|n| (n + 1).to_string())
                .unwrap_or_else(|| tr("無此頁", "No page").into());
            detail.label(
                format!("{label}   /   {num}"),
                x,
                524.,
                378.,
                14.,
                if side == 0 { OLD } else { NEW },
            );
            if row.diff.text {
                detail.label(row.diff.excerpt[side].clone(), x, 38., 378., 11., INK);
            }
        }
        result.push(detail);
    }
    if !zh {
        for label in result.iter_mut().flat_map(|sheet| &mut sheet.labels) {
            label.text = label
                .text
                .chars()
                .map(|c| {
                    if c.is_ascii() && !c.is_control() {
                        c
                    } else {
                        '?'
                    }
                })
                .collect();
        }
    }
    result
}

fn font(pdf: &mut Document, pages: &[Sheet]) -> Result<(Font, ObjectId)> {
    let mut letters = BTreeSet::from([' ', '.']);
    for label in pages.iter().flat_map(|sheet| &sheet.labels) {
        letters.extend(label.text.chars());
    }
    Font::build(pdf, &letters.into_iter().collect::<String>(), false)
}

fn text(commands: &mut String, font: &Font, label: &Label) -> Result<()> {
    let width = font.estimated_width(&label.text);
    let size = (label.width / width.max(1.)).min(label.size).max(8.);
    let mut visible = label.text.clone();
    if width * size > label.width {
        let mut used = font.estimated_width("...");
        visible = label
            .text
            .chars()
            .take_while(|c| {
                used += font.estimated_width(c.encode_utf8(&mut [0; 4]));
                used * size <= label.width
            })
            .collect();
        visible.push_str("...");
    }
    let line = font.line(
        &visible,
        size,
        PdfMatrix::new(1., 0., 0., 1., label.x, label.y),
    )?;
    writeln!(commands, "{} rg {line}", label.color)?;
    Ok(())
}

fn image(pdf: &mut Document, page: &ColorImage, total: &mut usize) -> Result<ObjectId> {
    let mut rgb = Vec::with_capacity(page.pixels.len() * 3);
    for pixel in &page.pixels {
        rgb.extend_from_slice(&pixel.to_array()[..3]);
    }
    let mut data = Vec::new();
    JpegEncoder::new_with_quality(&mut data, 84).encode(
        &rgb,
        page.width() as u32,
        page.height() as u32,
        image::ExtendedColorType::Rgb8,
    )?;
    *total += data.len();
    ensure!(*total < MAX_REPORT, LIMIT);
    let dict = dictionary! {
        "Type"=>"XObject","Subtype"=>"Image","Filter"=>"DCTDecode","Width"=>page.width() as i64,
        "Height"=>page.height() as i64,"ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8,
    };
    Ok(pdf.add_object(Stream::new(dict, data)))
}

fn picture(commands: &mut String, side: usize, page: &ColorImage, row: &Row) -> Result<()> {
    let (pw, ph) = (page.width() as f32, page.height() as f32);
    let k = (366. / pw).min(427. / ph);
    let (w, h) = (pw * k, ph * k);
    let x = 32. + side as f32 * 398. + (378. - w) * 0.5;
    let y = 68. + (440. - h) * 0.5;
    writeln!(
        commands,
        "q {w:.3} 0 0 {h:.3} {x:.3} {y:.3} cm /P{side} Do Q"
    )?;
    let color = if side == 0 { OLD } else { NEW };
    if row.link.id.old.is_none() || row.link.id.new.is_none() || row.diff.geometry {
        writeln!(
            commands,
            "{color} RG 1.8 w {x:.3} {y:.3} {w:.3} {h:.3} re S"
        )?;
    }
    for area in &row.diff.areas[side] {
        let (left, bottom) = (x + w * area.min.x - 1., y + h * (1. - area.max.y) - 1.);
        let (width, height) = (area.width() * w + 2., area.height() * h + 2.);
        // A white keyline keeps even a single changed digit legible against dark ink.
        let bounds = format!("{left:.3} {bottom:.3} {width:.3} {height:.3} re S");
        writeln!(
            commands,
            "1 1 1 RG 3.6 w {bounds} {color} RG 1.8 w {bounds}"
        )?;
    }
    Ok(())
}

pub(super) fn create(
    engine: &Engine,
    doc: &Comparison,
    source: &[PdfDocument<'_>; 2],
    verified: &HashSet<PairId>,
    job: &Job,
) -> Result<Vec<u8>> {
    job.check()?;
    let mut pdf = Document::with_version("1.7");
    let tree = pdf.new_object_id();
    let mut pages = sheets(doc, verified, true);
    let (font, font_id) = match font(&mut pdf, &pages) {
        Ok(result) => result,
        Err(_) => {
            pages = sheets(doc, verified, false);
            font(&mut pdf, &pages)?
        }
    };
    let mut total = 0;
    let mut kids = Vec::new();
    for (index, sheet) in pages.iter().enumerate() {
        job.start_page(index as i32)?;
        let mut commands = String::new();
        let mut objects = Dictionary::new();
        if let Some(i) = sheet.row {
            commands.push_str("0.94 0.95 0.97 rg 32 68 378 440 re f 430 68 378 440 re f\n");
            let row = &doc.rows[i];
            for (side, page) in images(source, row.link.id, 632, job)?
                .into_iter()
                .enumerate()
            {
                if let Some(page) = page {
                    job.check()?;
                    objects.set(format!("P{side}"), image(&mut pdf, &page, &mut total)?);
                    picture(&mut commands, side, &page, row)?;
                }
            }
        } else {
            commands.push_str("0.94 0.96 0.98 rg 28 184 786 98 re f\n");
        }
        for label in &sheet.labels {
            text(&mut commands, &font, label)?;
        }
        let contents = add_stream(&mut pdf, Dictionary::new(), commands.into_bytes())?;
        let id = pdf.add_object(dictionary! {
            "Type"=>"Page","Parent"=>tree,"MediaBox"=>vec![0.into(),0.into(),W.into(),H.into()],
            "Resources"=>dictionary!{"Font"=>dictionary!{"F0"=>font_id},"XObject"=>objects},
            "Contents"=>contents,
        });
        kids.push(Object::Reference(id));
    }
    pdf.objects.insert(
        tree,
        dictionary! {"Type"=>"Pages","Count"=>kids.len() as i64,"Kids"=>kids}.into(),
    );
    let root = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>tree});
    pdf.trailer.set("Root", root);
    let titles = pages
        .iter()
        .map(|sheet| sheet.bookmark.as_str())
        .collect::<Vec<_>>();
    crate::bookmarks::index_pages(&mut pdf, &titles)?;
    pdf.catalog_mut()?
        .set("PageMode", Object::Name(b"UseOutlines".to_vec()));
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    drop(pdf);
    ensure!(bytes.len() <= MAX_REPORT, LIMIT);
    job.check()?;
    let proof = engine
        .load_pdf_from_byte_slice(&bytes, None)
        .context("無法重新開啟比較報告")?;
    ensure!(proof.pages().len() as usize == pages.len(), "報告頁數不符");
    let mut bookmarks = proof.bookmarks().iter();
    for page in proof.pages().as_range() {
        job.check()?;
        let bookmark = bookmarks.next().context("缺少比較報告書籤")?;
        ensure!(
            bookmark.title().as_deref() == Some(titles[page as usize])
                && bookmark.destination().and_then(|d| d.page_index().ok()) == Some(page),
            "比較報告書籤與頁碼不符"
        );
        ensure!(
            !visible_text(&proof.pages().get(page)?)?.trim().is_empty(),
            "無法讀回報告內容"
        );
        draw(&proof, Render { page, width: 192 })?;
    }
    ensure!(bookmarks.next().is_none(), "比較報告書籤數量不符");
    drop(proof);
    Ok(bytes)
}
