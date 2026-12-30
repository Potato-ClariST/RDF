//! Searchable A4 printout of the current comment list, in its current order.
use std::collections::BTreeSet;
use std::fmt::Write as _;

use anyhow::{Context, Result, ensure};
use lopdf::{Document, Object, Stream, dictionary, text_string};
use pdfium_render::prelude::PdfMatrix;
use unicode_segmentation::UnicodeSegmentation;

use super::Row;
use crate::placed_text::{Font, paragraph};

const WIDTH: f32 = 595.28;
const HEIGHT: f32 = 841.89;
const LEFT: f32 = 44.;
const RIGHT: f32 = WIDTH - LEFT;
const BOTTOM: f32 = HEIGHT - 72.;
const LEADING: f32 = 18.;
const INK: &str = "0.085 0.16 0.23";
const MUTED: &str = "0.29 0.36 0.43";
const TEAL: &str = "0.015 0.38 0.39";
const RULE: &str = "0.81 0.85 0.87";
const HEADING: &str = "批註摘要";
const EMPTY: &str = "未附文字";

fn normalize(value: &str) -> String {
    value
        .replace("\r\n", "\n")
        .replace(['\r', '\u{2028}', '\u{2029}'], "\n")
        .replace('\t', "    ")
}

// Paragraph editing limits a single text box to 128 lines. A summary can
// span many sheets. Feed it bounded runs, reflowing the final partial line.
fn wrap(font: &Font, value: &str, size: f32, width: f32) -> Result<Vec<String>> {
    let mut output = Vec::new();
    for line in value.split('\n') {
        let mut rest = line.trim_end();
        if rest.is_empty() {
            output.push(String::new());
            continue;
        }
        loop {
            let end = rest
                .grapheme_indices(true)
                .nth(512)
                .map_or(rest.len(), |(i, _)| i);
            let block = &rest[..end];
            if block.trim().is_empty() {
                rest = rest[end..].trim_start();
                continue;
            }
            let mut rows = paragraph::wrap(block, width, |s| Ok(size * font.estimated_width(s)))?;
            if end == rest.len() {
                output.extend(rows);
                break;
            }
            let partial = rows.pop().context("無法排版批註文字")?;
            let used = block.trim_end().len() - partial.len();
            ensure!(used > 0, "批註文字含無法分行的字元");
            output.extend(rows);
            rest = &rest[used..];
        }
    }
    Ok(output)
}

struct Printout<'a> {
    font: &'a Font,
    header: String,
    pages: Vec<String>,
    page: String,
    // All positions are measured down from the top edge, in PDF points.
    y: f32,
}

impl Printout<'_> {
    fn text(&mut self, x: f32, y: f32, size: f32, color: &str, value: &str) -> Result<()> {
        if !value.is_empty() {
            let line =
                self.font
                    .line(value, size, PdfMatrix::new(1., 0., 0., 1., x, HEIGHT - y))?;
            writeln!(self.page, "{color} rg {line}")?;
        }
        Ok(())
    }

    fn right(&mut self, y: f32, size: f32, color: &str, value: &str) -> Result<()> {
        self.text(
            RIGHT - self.font.estimated_width(value) * size,
            y,
            size,
            color,
            value,
        )
    }

    fn rule(&mut self, y: f32) -> Result<()> {
        writeln!(
            self.page,
            "{RULE} rg {LEFT} {} {} 0.65 re f",
            HEIGHT - y,
            RIGHT - LEFT
        )?;
        Ok(())
    }

    fn next_page(&mut self) {
        self.pages
            .push(std::mem::replace(&mut self.page, self.header.clone()));
        self.y = 67.;
    }

    fn begin(&mut self, title: &str, count: &str) -> Result<()> {
        writeln!(self.page, "{TEAL} rg {LEFT} {} 3 14 re f", HEIGHT - 47.)?;
        self.text(LEFT + 11., 45., 13., TEAL, HEADING)?;
        self.right(45., 10., MUTED, count)?;
        self.header = self.page.clone();
        self.y = 67.;
        for line in wrap(self.font, title, 18., RIGHT - LEFT)? {
            if self.y + 28. > BOTTOM {
                self.next_page();
            }
            self.text(LEFT, self.y + 11., 18., INK, &line)?;
            self.y += 25.;
        }
        self.y += 8.;
        Ok(())
    }

    fn entry(&mut self, row: &Row) -> Result<()> {
        let kind = row.kind.trim();
        let reply = if row.reply { "回覆  /  " } else { "" };
        let author = if row.author.trim().is_empty() {
            "未署名"
        } else {
            row.author.trim()
        };
        let byline = normalize(&format!("{reply}{kind}  /  {author}"));
        let body = normalize(&row.body);
        let empty = body.trim().is_empty();
        let x = if row.reply { 153. } else { 136. };
        let label_x = if row.color.is_some() { x + 16. } else { x };
        let mut lines = wrap(self.font, &byline, 10.5, RIGHT - label_x)?;
        let header_lines = lines.len();
        lines.extend(wrap(
            self.font,
            if empty { EMPTY } else { body.trim_end() },
            11.5,
            RIGHT - x,
        )?);
        let source = format!("原頁 {}", i64::from(row.page) + 1);
        let number = row.index.checked_add(1).context("批註編號無效")?;
        let mut offset = 0;
        while offset < lines.len() {
            let continued = offset > 0;
            let repeat = usize::from(continued && header_lines == 1);
            let remaining = lines.len() - offset;
            let capacity = |y: f32| ((BOTTOM - y - 17.) / LEADING).floor() as usize;
            // Avoid orphaning a heading or carrying just one line to the next page.
            if capacity(self.y) < repeat + remaining.min(4) {
                self.next_page();
            }
            let mut take = remaining.min(capacity(self.y) - repeat);
            if take + 1 == remaining && take >= 3 {
                take -= 1;
            }
            // A nearby paragraph boundary is preferable to leaving a short
            // fragment at the top of the following sheet.
            if take < remaining
                && let Some(gap) = (take.saturating_sub(3).max(2)..take)
                    .rev()
                    .find(|&i| lines[offset + i].is_empty() && remaining - i > 2)
            {
                take = gap + 1;
            }
            self.rule(self.y)?;
            let top = self.y + 22.;
            self.text(LEFT, top, 11., TEAL, &source)?;
            let mut id = format!("#{number}");
            if continued {
                id.push_str("  續");
            }
            let id_size = 9.5_f32.min(80. / self.font.estimated_width(&id));
            self.text(LEFT, top + LEADING, id_size, MUTED, &id)?;
            let height = (take + repeat) as f32 * LEADING;
            if row.reply {
                writeln!(
                    self.page,
                    "0.72 0.85 0.85 rg 136 {} 1.6 {} re f",
                    HEIGHT - top - height + 13.,
                    height - 3.
                )?;
            }
            if let Some([r, g, b]) = row.color
                && (repeat > 0 || offset < header_lines)
            {
                let [r, g, b] = [r, g, b].map(|c| f32::from(c) / 255.);
                writeln!(
                    self.page,
                    "{r:.4} {g:.4} {b:.4} rg {MUTED} RG 0.4 w {x} {} 9 9 re B",
                    HEIGHT - top - 0.5
                )?;
            }
            for i in 0..take + repeat {
                let n = if i < repeat { 0 } else { offset + i - repeat };
                let y = top + i as f32 * LEADING;
                if n < header_lines {
                    self.text(label_x, y, 10.5, TEAL, &lines[n])?;
                } else {
                    self.text(x, y, 11.5, if empty { MUTED } else { INK }, &lines[n])?;
                }
            }
            self.y += height + 17.;
            offset += take;
            if offset < lines.len() {
                self.next_page();
            }
        }
        Ok(())
    }

    fn finish(mut self, title: &str) -> Result<Vec<String>> {
        self.pages.push(std::mem::take(&mut self.page));
        let count = self.pages.len();
        let footer = if !title.contains('\n')
            && self.font.estimated_width(title) * 9. <= RIGHT - LEFT - 165.
        {
            format!("RDF    /    {title}")
        } else {
            "RDF".to_owned()
        };
        for i in 0..count {
            self.rule(HEIGHT - 54.)?;
            self.text(LEFT, HEIGHT - 35., 9., MUTED, &footer)?;
            self.right(
                HEIGHT - 35.,
                9.,
                MUTED,
                &format!("第 {} / {count} 頁", i + 1),
            )?;
            self.pages[i].push_str(&self.page);
            self.page.clear();
        }
        Ok(self.pages)
    }
}

pub(super) fn generate(title: &str, rows: &[&Row]) -> Result<Vec<u8>> {
    ensure!(!rows.is_empty(), "沒有可匯出的批註");
    let title = if title.trim().is_empty() {
        "未命名文件".to_owned()
    } else {
        normalize(title.trim())
    };
    let count = format!("共 {} 則批註", rows.len());
    // Give Font::build the alphabet once so its text-box limit never truncates
    // a comment. Use the existing license and glyph-coverage checks unchanged.
    let mut glyphs = BTreeSet::new();
    for s in [
        HEADING,
        EMPTY,
        &title,
        &count,
        "RDF 0123456789/#原頁回覆未署名續第",
    ] {
        glyphs.extend(s.chars());
    }
    for row in rows {
        ensure!(row.page >= 0, "批註原頁無效");
        glyphs.extend(
            row.kind
                .chars()
                .chain(row.author.chars())
                .chain(row.body.chars()),
        );
    }
    glyphs.retain(|ch| !matches!(ch, '\r' | '\n' | '\t' | '\u{2028}' | '\u{2029}'));
    ensure!(
        !glyphs.iter().any(|c| c.is_control()),
        "批註含有不支援的控制字元"
    );
    let alphabet: String = glyphs.into_iter().collect();
    ensure!(alphabet.len() <= 32_768, "批註含太多不同字元，請分批匯出");
    let mut pdf = Document::with_version("1.7");
    let (font, font_id) = Font::build(&mut pdf, &alphabet, false)
        .context("無法建立批註摘要，請安裝允許嵌入並涵蓋全部文字的繁體中文字型")?;
    let mut report = Printout {
        font: &font,
        header: String::new(),
        pages: Vec::new(),
        page: String::new(),
        y: 0.,
    };
    report.begin(&title, &count)?;
    for row in rows {
        report.entry(row)?;
    }

    let root = pdf.new_object_id();
    let mut pages = Vec::new();
    for page in report.finish(&title)? {
        let contents = pdf.add_object(Stream::new(dictionary! {}, page.into_bytes()));
        let page = pdf.add_object(dictionary! {
            "Type"=>"Page", "Parent"=>root, "Contents"=>contents,
            "MediaBox"=>vec![0.into(),0.into(),WIDTH.into(),HEIGHT.into()],
            "Resources"=>dictionary!{"Font"=>dictionary!{"F0"=>font_id}},
        });
        pages.push(Object::Reference(page));
    }
    pdf.objects.insert(
        root,
        dictionary! {"Type"=>"Pages","Count"=>i64::try_from(pages.len())?,"Kids"=>pages}.into(),
    );
    let catalog = pdf
        .add_object(dictionary! {"Type"=>"Catalog","Pages"=>root,"Lang"=>text_string("zh-Hant")});
    let info = pdf.add_object(dictionary! {
        "Title" => text_string(&format!("{title} - {HEADING}")),
        "Creator" => text_string("RDF"),
    });
    pdf.trailer.set("Root", catalog);
    pdf.trailer.set("Info", info);
    pdf.compress();
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(body: &str) -> Row {
        Row {
            page: 4,
            index: 2,
            kind: "文字註解",
            author: "陳文華".into(),
            body: body.into(),
            color: Some([16, 128, 141]),
            reply: true,
            anchor: None,
            writable: true,
        }
    }

    #[test]
    fn refuses_empty_lists_and_missing_glyphs() {
        assert!(generate("empty", &[]).is_err());
        assert!(generate("controls", &[&sample("開首\0結尾")]).is_err());
        let missing = generate("missing", &[&sample("開首\u{10ffff}結尾")]).unwrap_err();
        assert!(missing.to_string().contains("字型"));
    }

    #[test]
    fn searchable_across_pages_and_in_list_order() -> Result<()> {
        let mut first = sample("列表開首\r舊式換行\r\n下一行\n\n第二段");
        first.page = 52;
        let mut long = sample(&format!("{}長文結尾", "海".repeat(11000)));
        long.author = "編輯小組".repeat(40);
        let last = Row {
            page: 0,
            index: 0,
            author: String::new(),
            color: None,
            reply: false,
            ..sample("列表結尾")
        };
        let bytes = generate("繁中校對記錄", &[&first, &long, &last]);
        // Linux runners can lack an embeddable CJK face.
        #[cfg(not(windows))]
        if Font::build(&mut Document::new(), "RDF 繁中批註摘要", false).is_err() {
            assert!(bytes.unwrap_err().to_string().contains("字型"));
            return Ok(());
        }
        let document = Document::load_mem(&bytes?)?;
        let pages = document.get_pages();
        assert!(pages.len() >= 7);
        for &page in pages.values() {
            let media = document
                .get_dictionary(page)?
                .get(b"MediaBox")?
                .as_array()?;
            assert!((media[2].as_float()? - WIDTH).abs() < 0.01);
            assert!((media[3].as_float()? - HEIGHT).abs() < 0.01);
        }
        let text = document.extract_text(&pages.keys().copied().collect::<Vec<_>>())?;
        let compact: String = text.split_whitespace().collect();
        for value in [
            "繁中校對記錄",
            "原頁53",
            "回覆",
            "陳文華",
            "舊式換行",
            "下一行",
            "第二段",
            "未署名",
            "原頁1",
            "續",
        ] {
            assert!(compact.contains(value), "missing {value}");
        }
        assert_eq!(text.matches('海').count(), 11000);
        let mut remaining = compact.as_str();
        for marker in ["列表開首", "長文結尾", "列表結尾"] {
            remaining = remaining.split_once(marker).expect("ordered body text").1;
        }
        Ok(())
    }
}
