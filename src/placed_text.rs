//! Place editable text and preserve Unicode extraction in other readers.
pub mod paragraph;

use std::collections::BTreeMap;
use std::fmt::Write;

use anyhow::{Context, Result, ensure};
use eframe::egui::pos2;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use pdfium_render::prelude::*;
use subsetter::{GlyphRemapper, subset};
use ttf_parser::{Face, Permissions};

use crate::pdf::{PagePosition, document_point};

/// Used by visible embedded text and invisible search layers.
fn unicode_map(codes: &[(char, u16)]) -> Result<String> {
    let mut map = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /RDFUnicode def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    for chunk in codes.chunks(100) {
        writeln!(map, "{} beginbfchar", chunk.len())?;
        for (ch, code) in chunk {
            write!(map, "<{code:04X}> <")?;
            for unit in ch.encode_utf16(&mut [0; 2]) {
                write!(map, "{unit:04X}")?;
            }
            map.push_str(">\n");
        }
        map.push_str("endbfchar\n");
    }
    map.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    Ok(map)
}

#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub size: f32,
    pub bold: bool,
    pub color: [u8; 3],
}

impl Default for Style {
    fn default() -> Self {
        Self {
            size: 14.0,
            bold: false,
            color: [0, 0, 0],
        }
    }
}

pub(crate) struct Font {
    name: String,
    codes: BTreeMap<char, u16>,
    advances: Vec<f32>,
}

fn local_faces(bold: bool) -> &'static [&'static str] {
    if bold {
        &[
            "C:/Windows/Fonts/msjhbd.ttc",
            "C:/Windows/Fonts/msyhbd.ttc",
            "C:/Windows/Fonts/meiryob.ttc",
            "C:/Windows/Fonts/arialbd.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        ]
    } else {
        &[
            "C:/Windows/Fonts/msjh.ttc",
            "C:/Windows/Fonts/msyh.ttc",
            "C:/Windows/Fonts/mingliu.ttc",
            "C:/Windows/Fonts/meiryo.ttc",
            "C:/Windows/Fonts/arial.ttf",
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
            "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ]
    }
}

// Resources may be inherited or shared with pages that are not being edited.
fn page_resources(pdf: &Document, mut id: ObjectId) -> Result<Dictionary> {
    for _ in 0..128 {
        let node = pdf.get_dictionary(id)?;
        if node.has(b"Resources") {
            return Ok(node.get_deref(b"Resources", pdf)?.as_dict()?.clone());
        }
        if !node.has(b"Parent") {
            return Ok(Dictionary::new());
        }
        id = node.get(b"Parent")?.as_reference()?;
    }
    anyhow::bail!("PDF 頁面階層異常")
}

impl Font {
    fn load(pdf: &mut Document, page: ObjectId, text: &str, bold: bool) -> Result<Self> {
        let (mut font, id) = Self::build(pdf, text, bold)?;
        font.name = attach_font(pdf, page, id)?;
        Ok(font)
    }

    pub(crate) fn build(pdf: &mut Document, text: &str, bold: bool) -> Result<(Self, ObjectId)> {
        ensure!(!text.trim().is_empty(), "請輸入文字");
        ensure!(
            text.len() <= 32_768 && text.lines().count() <= 128,
            "請分段加入較長的文字"
        );
        ensure!(
            text.lines().all(|line| !line.chars().any(char::is_control)),
            "文字含有不支援的控制字元"
        );
        if text.is_ascii() {
            let face = if bold { "Helvetica-Bold" } else { "Helvetica" };
            let id = pdf.add_object(dictionary! {
                "Type"=>"Font", "Subtype"=>"Type1", "BaseFont"=>face, "Encoding"=>"WinAnsiEncoding",
            });
            return Ok((
                Self {
                    name: "F0".into(),
                    codes: BTreeMap::new(),
                    advances: Vec::new(),
                },
                id,
            ));
        }
        let mut codes = BTreeMap::new();
        for ch in text.lines().flat_map(str::chars) {
            let cid = u16::try_from(codes.len() + 1)?;
            codes.entry(ch).or_insert(cid);
        }
        for path in local_faces(bold) {
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            let Ok(face) = Face::parse(&bytes, 0) else {
                continue;
            };
            if !matches!(
                face.permissions(),
                Some(Permissions::Installable | Permissions::Editable)
            ) || !face.is_subsetting_allowed()
                || !face.is_outline_embedding_allowed()
                || face.tables().glyf.is_none()
            {
                continue;
            }
            let Some(glyphs) = codes
                .keys()
                .map(|&ch| face.glyph_index(ch))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let em = |v: i32| (v as f64 * 1000.0 / f64::from(face.units_per_em())).round() as i64;
            let mut remap = GlyphRemapper::new();
            let mut ids = vec![0u8; (codes.len() + 1) * 2];
            let mut widths = vec![Object::Integer(0); codes.len()];
            let mut advances = vec![0.; codes.len() + 1];
            for (&cid, glyph) in codes.values().zip(glyphs) {
                let idx = usize::from(cid);
                let advance = face.glyph_hor_advance(glyph).context("無法取得字寬")?;
                let width = em(i32::from(advance));
                advances[idx] = width as f32 / 1000.;
                widths[idx - 1] = Object::Integer(width);
                ids[idx * 2..idx * 2 + 2].copy_from_slice(&remap.remap(glyph.0).to_be_bytes());
            }
            let font = subset(&bytes, 0, &remap).context("無法嵌入本機字型")?;
            let ps_name = face
                .names()
                .into_iter()
                .filter(|n| n.name_id == ttf_parser::name_id::POST_SCRIPT_NAME)
                .find_map(|n| n.to_string())
                .context("找不到字型名稱")?;
            // Different subsets can map the same CIDs to entirely different
            // characters. Give each one its own PDF subset name.
            let mut tag = [0u8; 6];
            getrandom::fill(&mut tag).map_err(|_| anyhow::anyhow!("無法建立字型識別碼"))?;
            let tag: String = tag.iter().map(|n| char::from(b'A' + n % 26)).collect();
            let base = format!("{tag}+{ps_name}");
            let bounds = face.global_bounding_box();
            let bbox = [bounds.x_min, bounds.y_min, bounds.x_max, bounds.y_max]
                .into_iter()
                .map(|n| Object::Integer(em(i32::from(n))))
                .collect::<Vec<_>>();
            let descriptor = dictionary! {
                "Type"=>"FontDescriptor", "FontName"=>base.as_str(), "Flags"=>4, "FontBBox"=>bbox,
                "ItalicAngle"=>0, "Ascent"=>em(i32::from(face.ascender())),
                "Descent"=>em(i32::from(face.descender())),
                "CapHeight"=>em(i32::from(face.capital_height().unwrap_or(face.ascender()))),
                "StemV"=> if bold {130} else {80},
            };
            let map: Vec<_> = codes.iter().map(|(&ch, &cid)| (ch, cid)).collect();
            let id = embed(pdf, &map, descriptor, font, ids, widths)?;
            return Ok((
                Self {
                    name: "F0".into(),
                    codes,
                    advances,
                },
                id,
            ));
        }
        anyhow::bail!("無法嵌入所需字型。請檢查特殊符號、關閉粗體或安裝繁體中文字型。")
    }

    pub(crate) fn estimated_width(&self, text: &str) -> f32 {
        if self.codes.is_empty() {
            // Standard Helvetica (WinAnsi) advance widths, in thousandths
            // of an em. Font::build only uses this face for ASCII widgets.
            const WIDTHS: [u16; 95] = [
                278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278,
                556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
                1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778,
                667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
                333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
                556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
            ];
            text.bytes()
                .map(|b| f32::from(WIDTHS[usize::from(b.clamp(32, 126) - 32)]))
                .sum::<f32>()
                * 0.001
        } else {
            text.chars()
                .map(|c| self.advances[usize::from(self.codes[&c])])
                .sum()
        }
    }

    pub(crate) fn line(&self, value: &str, size: f32, matrix: PdfMatrix) -> Result<String> {
        let mut output = format!(
            "BT {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} Tm /{} {:.5} Tf 0 Tr <",
            matrix.a(),
            matrix.b(),
            matrix.c(),
            matrix.d(),
            matrix.e(),
            matrix.f(),
            self.name,
            size
        );
        for ch in value.chars() {
            if self.codes.is_empty() {
                write!(output, "{:02X}", ch as u8)?;
            } else {
                write!(output, "{:04X}", self.codes[&ch])?;
            }
        }
        output.push_str("> Tj ET");
        Ok(output)
    }
}

// Compress only streams we create. Leave the input PDF's streams untouched.
pub fn add_stream(pdf: &mut Document, dict: Dictionary, data: Vec<u8>) -> Result<ObjectId> {
    let mut stream = Stream::new(dict, data);
    stream.compress()?;
    Ok(pdf.add_object(stream))
}

pub fn embed(
    pdf: &mut Document,
    codes: &[(char, u16)],
    mut descriptor: Dictionary,
    font: Vec<u8>,
    ids: Vec<u8>,
    widths: Vec<Object>,
) -> Result<ObjectId> {
    let base = descriptor.get(b"FontName")?.clone();
    let file = add_stream(pdf, dictionary! {"Length1"=>font.len() as i64}, font)?;
    descriptor.set("FontFile2", file);
    let desc = pdf.add_object(descriptor);
    let unicode = add_stream(pdf, dictionary! {}, unicode_map(codes)?.into_bytes())?;
    let gids = add_stream(pdf, dictionary! {}, ids)?;
    let mut cid = dictionary! {
        "Type"=>"Font","Subtype"=>"CIDFontType2","BaseFont"=>base.clone(),
        "CIDSystemInfo"=>dictionary!{
            "Registry"=>Object::string_literal("Adobe"),
            "Ordering"=>Object::string_literal("Identity"),"Supplement"=>0,
        },
        "FontDescriptor"=>desc,"CIDToGIDMap"=>gids,"DW"=>1000,
    };
    if !widths.is_empty() {
        cid.set("W", vec![1.into(), Object::Array(widths)]);
    }
    let cid = pdf.add_object(cid);
    Ok(pdf.add_object(dictionary! {
        "Type"=>"Font","Subtype"=>"Type0","BaseFont"=>base,"Encoding"=>"Identity-H",
        "DescendantFonts"=>vec![Object::Reference(cid)],"ToUnicode"=>unicode,
    }))
}

pub fn attach_font(pdf: &mut Document, page: ObjectId, id: ObjectId) -> Result<String> {
    let mut resources = page_resources(pdf, page)?;
    let mut fonts = if resources.has(b"Font") {
        resources.get_deref(b"Font", pdf)?.as_dict()?.clone()
    } else {
        Dictionary::new()
    };
    let mut name = format!("RDFText{}", id.0);
    while fonts.has(name.as_bytes()) {
        name.push('_');
    }
    fonts.set(name.as_bytes(), id);
    resources.set("Font", fonts);
    pdf.get_dictionary_mut(page)?.set("Resources", resources);
    Ok(name)
}

pub fn streams(pdf: &Document, id: ObjectId) -> Result<Vec<Object>> {
    let node = pdf.get_dictionary(id)?;
    let mut contents = Vec::new();
    if let Ok(object) = node.get(b"Contents") {
        match pdf.dereference(object)?.1 {
            Object::Array(items) => contents.extend(items.iter().cloned()),
            Object::Stream(_) => contents.push(object.clone()),
            Object::Null => {}
            _ => anyhow::bail!("無法辨識原始頁面內容"),
        }
    }
    Ok(contents)
}

pub fn insert(
    bytes: &[u8],
    page: &PdfPage<'_>,
    index: i32,
    position: PagePosition,
    text: &str,
    style: Style,
) -> Result<Vec<u8>> {
    ensure!(
        (6.0..=72.0).contains(&style.size),
        "請選擇 6 到 72 點的字級"
    );
    let mut pdf = Document::load_mem(bytes)?;
    let id = pdf
        .page_iter()
        .nth(index as usize)
        .context("找不到目標頁面")?;
    let font = Font::load(&mut pdf, id, text, style.bold)?;
    let [r, g, b] = style.color.map(|n| f32::from(n) / 255.0);
    let mut contents = streams(&pdf, id)?;
    // Isolate new text from an existing CTM, text state or clipping path.
    let prefix = pdf.add_object(Stream::new(dictionary! {}, b"q\n".to_vec()));
    contents.insert(0, Object::Reference(prefix));
    let mut out = format!("\nQ\nq\n{r:.6} {g:.6} {b:.6} rg\n");
    let origin = document_point(page, pos2(0., 0.))?;
    let x_axis = document_point(page, pos2(1., 0.))?;
    let y_axis = document_point(page, pos2(0., 1.))?;
    let right =
        eframe::egui::vec2((x_axis.0 - origin.0).value, (x_axis.1 - origin.1).value).normalized();
    let up =
        eframe::egui::vec2((origin.0 - y_axis.0).value, (origin.1 - y_axis.1).value).normalized();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let y = position.y + i as f32 * style.size * 1.35 / page.height().value;
        ensure!(y <= 1.0, "文字超出頁面，請調整字級或放置位置");
        let (x, y) = document_point(page, pos2(position.x, y))?;
        let matrix = PdfMatrix::new(right.x, right.y, up.x, up.y, x.value, y.value);
        writeln!(out, "{}", font.line(line, style.size, matrix)?)?;
    }
    out.push_str("Q\n");
    let text = add_stream(&mut pdf, dictionary! {}, out.into_bytes())?;
    contents.push(Object::Reference(text));
    pdf.get_dictionary_mut(id)?.set("Contents", contents);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}

/// Keep the original painted position and extraction order. PDFium appends
/// a fresh stream for a newly inserted object even at an existing index.
/// Mark just the target on an isolated working copy and substitute its
/// regenerated text block, leaving adjacent objects and their fonts intact.
const X: i64 = 31891;
const Y: i64 = 30912;

pub fn retype(
    pdf: &mut PdfDocument<'_>,
    index: i32,
    object: usize,
    original: &str,
    text: &str,
) -> Result<Vec<u8>> {
    ensure!(
        text.lines().count() == 1 && !text.contains(['\r', '\n']),
        "請逐行編輯原文"
    );
    let (size, matrix, bold) = {
        let mut page = pdf.pages().get(index)?;
        let mut item = page.objects().get(object)?;
        let run = item
            .as_text_object_mut()
            .context("此物件不是可編輯的文字")?;
        ensure!(
            run.render_mode() == PdfPageTextRenderMode::FilledUnstroked,
            "此文字使用特殊繪製方式，無法更換字型"
        );
        ensure!(
            page.text()?.for_object(run) == original,
            "原文已變更，請重新選取"
        );
        let style = (
            run.unscaled_font_size().value,
            run.matrix()?,
            run.font().name().to_ascii_lowercase().contains("bold"),
        );
        run.reset_matrix(PdfMatrix::new(1.0, 0.0, 0.0, 1.0, X as f32, Y as f32))?;
        drop(item);
        page.regenerate_content()?;
        style
    };
    let mut doc = Document::load_mem(&pdf.save_to_bytes()?)?;
    let id = doc
        .page_iter()
        .nth(index as usize)
        .context("找不到目標頁面")?;
    let font = Font::load(&mut doc, id, text, bold)?;
    let encoded = font.line(text, size, matrix)?;
    replace_block(doc, id, |_| Ok(encoded.clone().into_bytes()))
}

fn replace_block(
    mut doc: Document,
    id: ObjectId,
    encode: impl Fn(lopdf::content::Content) -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    let marker = format!(" {X} {Y} Tm");
    let mut target = None;
    let mut contents = streams(&doc, id)?;
    for (i, entry) in contents.iter().enumerate() {
        let data = doc
            .dereference(entry)?
            .1
            .as_stream()?
            .get_plain_content_with_limit(128 * 1024 * 1024)?;
        let mut positions = data
            .windows(marker.len())
            .enumerate()
            .filter(|(_, w)| *w == marker.as_bytes());
        let Some((at, _)) = positions.next() else {
            continue;
        };
        ensure!(
            positions.next().is_none() && target.is_none(),
            "無法唯一識別原始文字"
        );
        let start = data[..at]
            .windows(3)
            .rposition(|s| s == b"BT ")
            .context("找不到文字起點")?;
        let end = at
            + data[at..]
                .windows(3)
                .position(|s| s == b" ET")
                .context("找不到文字終點")?
            + 3;
        let block = lopdf::content::Content::decode(&data[start..end])?;
        let ops = &block.operations;
        let allowed = ops.iter().all(|o| {
            matches!(
                o.operator.as_str(),
                "BT" | "Tm" | "Tf" | "Tr" | "TJ" | "Tj" | "ET"
            )
        });
        ensure!(
            allowed
                && ops.iter().filter(|o| o.operator == "Tm").count() == 1
                && ops
                    .iter()
                    .filter(|o| matches!(o.operator.as_str(), "TJ" | "Tj"))
                    .count()
                    == 1,
            "原始文字排版較複雜，無法更換字型"
        );
        let mut data = data;
        data.splice(start..end, encode(block)?);
        target = Some((i, data));
    }
    let (i, data) = target.context("無法定位原始文字")?;
    let mut output = Stream::new(dictionary! {}, data);
    output.compress()?;
    contents[i] = Object::Reference(doc.add_object(output));
    doc.get_dictionary_mut(id)?.set("Contents", contents);
    doc.prune_objects();
    let mut out = Vec::new();
    doc.save_to(&mut out)?;
    Ok(out)
}

// PDFium appends a synthetic space to the preceding text object when
// two independent objects share a line. Moving one away removes it.
// Accept a single trailing separator only. Preserve internal whitespace.
pub fn same_run(a: &str, b: &str) -> bool {
    a == b || a.strip_suffix(' ') == Some(b) || b.strip_suffix(' ') == Some(a)
}

#[cfg(test)]
#[test]
fn only_an_inferred_separator_may_change() {
    assert!(same_run("Account holder ", "Account holder"));
    assert!(same_run("收件人", "收件人 "));
    assert!(!same_run("Account  holder", "Account holder"));
    assert!(!same_run(" 38", "38"));
    assert!(!same_run("A ", "B "));
    assert!(!same_run("123  ", "123"));
}

/// A replacement must not reorder runs or substitute a previous subset's
/// glyph mapping on another line.
pub fn verify_neighbors(
    before: &PdfPage<'_>,
    after: &PdfPage<'_>,
    changed: Option<usize>,
) -> Result<()> {
    let Some(index) = changed else {
        return verify_range(
            before,
            after,
            before.objects().len(),
            0,
            after.objects().len().saturating_sub(before.objects().len()),
        );
    };
    verify_range(before, after, index, 1, 1)
}

fn verify_range(
    before: &PdfPage<'_>,
    after: &PdfPage<'_>,
    start: usize,
    old: usize,
    new: usize,
) -> Result<()> {
    let original = before.text()?;
    let result = after.text()?;
    let msg = "無法保留原有的文字與順序，文件未更改";
    ensure!(
        before.objects().len() + new == after.objects().len() + old,
        msg
    );
    for (index, item) in before.objects().iter().enumerate() {
        if (start..start + old).contains(&index) {
            continue;
        }
        let dest = if index < start {
            index
        } else {
            index - old + new
        };
        let other = after.objects().get(dest)?;
        ensure!(item.object_type() == other.object_type(), msg);
        if let Some(line) = item.as_text_object() {
            let other = other.as_text_object().context(msg)?;
            ensure!(
                same_run(&original.for_object(line), &result.for_object(other)),
                msg
            );
        }
    }
    Ok(())
}

pub fn verify(page: &PdfPage<'_>, value: &str, existing: Option<usize>) -> Result<()> {
    let lines = value
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>();
    ensure!(!lines.is_empty(), "請輸入文字");
    let start = match existing {
        Some(index) => index,
        None => page
            .objects()
            .len()
            .checked_sub(lines.len())
            .context("無法確認新增文字")?,
    };
    let viewport = crate::pdf::document_rect(
        page,
        eframe::egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
    )?;
    let text = page.text()?;
    for (offset, line) in lines.iter().enumerate() {
        let item = page.objects().get(start + offset)?;
        let run = item.as_text_object().context("無法確認修改後的文字")?;
        ensure!(
            same_run(&text.for_object(run), line),
            if existing.is_some() {
                "原字型無法顯示替換文字，請選擇「改用本機字型」"
            } else {
                "無法讀回完整文字，文件未更改"
            }
        );
        let bounds = item.bounds()?.to_rect();
        ensure!(
            bounds.left() >= viewport.left()
                && bounds.right() <= viewport.right()
                && bounds.top() <= viewport.top()
                && bounds.bottom() >= viewport.bottom(),
            "文字超出頁面，請縮小字級、換行或調整放置位置"
        );
    }
    Ok(())
}
