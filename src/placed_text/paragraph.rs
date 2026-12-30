//! Reflow adjacent PDF text runs with a shared style and alignment.
//! Keep the original graphics state and position in the content stream.
use super::*;
use crate::page_text::TextRun;
use eframe::egui::{Rect, vec2};
use lopdf::{StringFormat, content::Content};
use unicode_segmentation::UnicodeSegmentation;

const MAX_LINES: usize = 128;
const FALLBACK: &str = "原字型無法排印這段文字，請選擇「改用本機字型」";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Alignment {
    #[default]
    Left,
    Center,
    Right,
}

impl Alignment {
    pub const ALL: [(Self, &'static str); 3] = [
        (Self::Left, "靠左"),
        (Self::Center, "置中"),
        (Self::Right, "靠右"),
    ];

    fn offset(self) -> f32 {
        match self {
            Self::Left => 0.,
            Self::Center => 0.5,
            Self::Right => 1.,
        }
    }
}

pub struct Line {
    matrix: PdfMatrix,
    pub size: f32,
    pub font: String,
    color: [u8; 4],
    extent: f32,
    center: f32,
}

impl Line {
    pub fn read(item: &PdfPageObject<'_>) -> Option<Self> {
        let text = item.as_text_object()?;
        if text.render_mode() != PdfPageTextRenderMode::FilledUnstroked
            || item.get_clip_path().is_some_and(|p| !p.is_empty())
        {
            return None;
        }
        Self::from_unclipped(text, text.bounds().ok()?.to_rect())
    }

    // The reader already has object bounds and has checked clipping while
    // finding movable items. Reuse these results on ordinary text pages.
    pub(crate) fn from_unclipped(text: &PdfPageTextObject<'_>, bounds: PdfRect) -> Option<Self> {
        let matrix = text.matrix().ok()?;
        let size = text.unscaled_font_size().value;
        let color = text.fill_color().ok()?;
        let axis = vec2(matrix.a(), matrix.b());
        let normal = vec2(matrix.c(), matrix.d());
        if !size.is_finite()
            || size <= 0.
            || !axis.is_finite()
            || !normal.is_finite()
            || axis.length() < 0.0001
            || normal.length() < 0.0001
            || axis.normalized().dot(normal.normalized()).abs() > 0.02
        {
            return None;
        }
        let extent = vec2(bounds.width().value, bounds.height().value).dot(axis.normalized().abs());
        Some(Self {
            matrix,
            size,
            center: vec2(
                (bounds.left().value + bounds.right().value) * 0.5,
                (bounds.bottom().value + bounds.top().value) * 0.5,
            )
            .dot(axis.normalized()),
            font: text.font().name(),
            extent,
            color: [color.red(), color.green(), color.blue(), color.alpha()],
        })
    }

    pub(crate) fn same_style_and_position(&self, other: &Self) -> bool {
        let (a, b) = (&self.matrix, &other.matrix);
        self.color == other.color
            && self.font == other.font
            && (a.e() - b.e()).abs() < 0.05
            && (a.f() - b.f()).abs() < 0.05
            && (vec2(a.a(), a.b()) * self.size - vec2(b.a(), b.b()) * other.size).length() < 0.05
            && (vec2(a.c(), a.d()) * self.size - vec2(b.c(), b.d()) * other.size).length() < 0.05
    }

    fn advance_scale(&self) -> f32 {
        self.matrix.a().hypot(self.matrix.b())
    }

    pub fn height(&self) -> f32 {
        self.size * self.matrix.c().hypot(self.matrix.d())
    }

    fn axis(&self) -> eframe::egui::Vec2 {
        vec2(self.matrix.a(), self.matrix.b()).normalized()
    }

    // Use the baseline for ordinary left alignment. The other modes use
    // the actual glyph edges so punctuation and font bearings are included.
    fn anchor(&self, alignment: Alignment) -> f32 {
        let origin = vec2(self.matrix.e(), self.matrix.f()).dot(self.axis());
        match alignment {
            Alignment::Left => origin,
            Alignment::Center => self.center,
            Alignment::Right => self.center + self.extent * 0.5,
        }
    }

    fn next_leading(&self, next: &Self, alignment: Alignment) -> Option<f32> {
        let (a, b) = (&self.matrix, &next.matrix);
        let advance = vec2(a.a(), a.b()) * self.size;
        let down = -vec2(a.c(), a.d()) * self.size;
        let offset = vec2(b.e() - a.e(), b.f() - a.f());
        let leading = offset.dot(down) / down.length_sq();
        (self.color == next.color
            && self.font == next.font
            && (advance - vec2(b.a(), b.b()) * next.size).length() < 0.05
            && (down + vec2(b.c(), b.d()) * next.size).length() < 0.05
            && (1.0..=2.2).contains(&leading)
            && (next.anchor(alignment) - self.anchor(alignment)).abs()
                <= self.height().mul_add(0.12, 0.25))
        .then_some(leading)
    }

    fn position(&self, row: usize, leading: f32) -> PdfMatrix {
        let dy = row as f32 * self.size * leading;
        let m = &self.matrix;
        PdfMatrix::new(
            m.a(),
            m.b(),
            m.c(),
            m.d(),
            m.e() - dy * m.c(),
            m.f() - dy * m.d(),
        )
    }
}

pub struct Group {
    pub start: usize,
    pub originals: Vec<String>,
    pub width: f32,
    pub leading: f32,
    pub font: String,
    pub height: f32,
    pub alignment: Alignment,
}

impl Group {
    pub fn at(runs: &[TextRun], object: usize) -> Option<Self> {
        let index = runs.iter().position(|r| r.object == object)?;
        let line = runs[index].layout.as_ref()?;
        let span = |alignment| {
            let step = |i: usize| {
                let first = runs.get(i)?;
                let second = runs.get(i + 1)?;
                if first.object.checked_add(1)? != second.object {
                    return None;
                }
                first
                    .layout
                    .as_ref()?
                    .next_leading(second.layout.as_ref()?, alignment)
            };
            let leading = step(index)
                .or_else(|| index.checked_sub(1).and_then(step))
                .unwrap_or(1.35);
            let compatible = |i| step(i).is_some_and(|v| (v - leading).abs() < 0.1);
            let mut start = index;
            let mut end = index + 1;
            while start > 0 && end - start < MAX_LINES && compatible(start - 1) {
                start -= 1;
            }
            while end - start < MAX_LINES && compatible(end - 1) {
                end += 1;
            }
            (start, end, leading, alignment)
        };
        // Prefer the original baseline behaviour for single lines and ties.
        let mut best = span(Alignment::Left);
        for alignment in [Alignment::Center, Alignment::Right] {
            let candidate = span(alignment);
            if candidate.1 - candidate.0 > best.1 - best.0 {
                best = candidate;
            }
        }
        let (start, end, leading, alignment) = best;
        let mut width = line.height() * 3.;
        let mut originals = Vec::new();
        for run in &runs[start..end] {
            width = width.max(run.layout.as_ref()?.extent);
            originals.push(run.text.clone());
        }
        Some(Self {
            start: runs[start].object,
            originals,
            leading,
            width: (width + 2.).ceil().clamp(12., 14400.),
            font: line.font.clone(),
            alignment,
            height: line.height(),
        })
    }
}

#[derive(Clone)]
pub struct Change {
    pub start: usize,
    pub originals: Vec<String>,
    pub text: String,
    pub width: f32,
    pub leading: f32,
    pub local_font: bool,
    pub source: Alignment,
    pub alignment: Alignment,
}

pub struct Layout {
    pub bytes: Vec<u8>,
    pub lines: String,
}

fn ideographic(ch: char) -> bool {
    matches!(ch as u32, 0x2e80..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff
        | 0xff01..=0xff60 | 0x20000..=0x323af)
}

pub fn join_lines(lines: &[String]) -> String {
    let mut text = String::new();
    for line in lines {
        let line = line.trim();
        if let (Some(a), Some(b)) = (text.chars().next_back(), line.chars().next())
            && !(ideographic(a) || ideographic(b) || a == '-')
        {
            text.push(' ');
        }
        text.push_str(line);
    }
    text
}

// A line may end inside a long token only when there is no natural break.
// Preserve grapheme clusters, CJK closing punctuation and explicit empty rows.
fn soft_break(a: &str, b: &str) -> bool {
    let (Some(prev), Some(next)) = (a.chars().next_back(), b.chars().next()) else {
        return false;
    };
    (prev.is_whitespace()
        || next.is_whitespace()
        || ideographic(prev)
        || ideographic(next)
        || prev == '-')
        && !"([「『〈《（【〔“‘".contains(prev)
        && !",.?!:;)]、。，：；？！）》〉】〕」』”’".contains(next)
}

pub(crate) fn wrap(
    text: &str,
    max: f32,
    mut measure: impl FnMut(&str) -> Result<f32>,
) -> Result<Vec<String>> {
    let mut rows = Vec::new();
    for source in text.lines() {
        let line = source.trim_end();
        if line.is_empty() {
            rows.push(String::new());
        }
        let mut boundaries: Vec<usize> = line.grapheme_indices(true).map(|(i, _)| i).collect();
        boundaries.push(line.len());
        let last = boundaries.len() - 1;
        let mut begin = 0;
        while begin < last {
            ensure!(
                rows.len() < MAX_LINES,
                "段落超過 128 行，請加大欄寬或分段編輯"
            );
            // Grow a prefix exponentially before binary search. Repeated
            // measurement of the full tail is costly for narrow columns.
            let at = |i| &line[boundaries[begin]..boundaries[i]];
            let mut fits = |i| -> Result<bool> {
                let prefix = at(i).trim_end();
                Ok(prefix.is_empty() || measure(prefix)? <= max + 0.01)
            };
            let mut lo = begin;
            let mut hi = begin + 1;
            while fits(hi)? {
                lo = hi;
                if hi == last {
                    break;
                }
                hi = (begin + 2 * (hi - begin)).min(last);
            }
            while lo + 1 < hi {
                let mid = (lo + hi) / 2;
                if fits(mid)? {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            ensure!(lo > begin, "欄寬放不下一個字，請增加欄寬");
            let mut end = lo;
            if end < last {
                while end > begin && !soft_break(at(end), &line[boundaries[end]..]) {
                    end -= 1;
                }
                if end == begin || at(end).trim().is_empty() {
                    end = lo;
                }
            }
            if !at(end).trim().is_empty() {
                rows.push(at(end).trim_end().to_owned());
            }
            begin = end;
            while begin < last
                && line[boundaries[begin]..boundaries[begin + 1]]
                    .trim()
                    .is_empty()
            {
                begin += 1;
            }
        }
    }
    ensure!(
        rows.len() <= MAX_LINES && rows.iter().any(|s| !s.is_empty()),
        "請輸入 1 到 128 行文字"
    );
    Ok(rows)
}

impl Change {
    fn validate(&self, page: &PdfPage<'_>) -> Result<Line> {
        ensure!(
            !self.text.trim().is_empty()
                && self.text.len() <= 32768
                && self.text.lines().count() <= MAX_LINES
                && self.text.lines().all(|l| !l.chars().any(char::is_control)),
            "請輸入最多 128 行的純文字，不要使用控制字元"
        );
        ensure!(
            (1.0..=14400.).contains(&self.width) && (1.0..=3.).contains(&self.leading),
            "請檢查欄寬和行距"
        );
        ensure!(
            (1..=MAX_LINES).contains(&self.originals.len())
                && self.start.saturating_add(self.originals.len()) <= page.objects().len(),
            "請重新選取段落"
        );
        let text = page.text()?;
        let mut lines = Vec::<Line>::new();
        for (i, expected) in self.originals.iter().enumerate() {
            let item = page.objects().get(self.start + i)?;
            let run = item.as_text_object().context("無法修改這個段落")?;
            ensure!(text.for_object(run) == *expected, "原文已變更，請重新選取");
            let line = Line::read(&item).context("此文字使用特殊排版，請逐行修改")?;
            if let Some(previous) = lines.last() {
                ensure!(
                    previous.next_leading(&line, self.source).is_some(),
                    "字型或位置不一致，請逐行修改"
                );
            }
            lines.push(line);
        }
        Ok(lines.remove(0))
    }

    pub fn apply(&self, engine: &Pdfium, pdf: &mut PdfDocument<'_>, index: i32) -> Result<Layout> {
        let line = self.validate(&pdf.pages().get(index)?)?;
        let bold = line.font.to_ascii_lowercase().contains("bold");
        let width = self.width / line.advance_scale();
        let mut rows = Vec::new();
        {
            let mut page = pdf.pages().get(index)?;
            page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
            for offset in (1..self.originals.len()).rev() {
                drop(
                    page.objects_mut()
                        .remove_object_at_index(self.start + offset)?,
                );
            }
            let mut item = page.objects().get(self.start)?;
            let run = item.as_text_object_mut().context("請重新選取文字")?;
            if !self.local_font {
                run.reset_matrix(PdfMatrix::new(1., 0., 0., 1., 0., 0.))?;
                rows = wrap(&self.text, width, |s| {
                    run.set_text(s).context(FALLBACK)?;
                    Ok(run.bounds()?.to_rect().width().value)
                })?;
                run.set_text(rows.concat()).context(FALLBACK)?;
            }
            run.reset_matrix(PdfMatrix::new(1., 0., 0., 1., X as f32, Y as f32))?;
            drop(item);
            page.regenerate_content()?;
        }
        let mut doc = Document::load_mem(&pdf.save_to_bytes()?)?;
        let id = doc
            .page_iter()
            .nth(index as usize)
            .context("找不到目標頁面")?;
        let font = if self.local_font {
            let font = Font::load(&mut doc, id, &self.text, bold)?;
            rows = if font.codes.is_empty() {
                let face = if bold {
                    pdf.fonts_mut().helvetica_bold()
                } else {
                    pdf.fonts_mut().helvetica()
                };
                let mut sample = PdfPageTextObject::new(pdf, "M", face, PdfPoints::new(line.size))?;
                wrap(&self.text, width, |s| {
                    sample.set_text(s)?;
                    Ok(sample.bounds()?.to_rect().width().value)
                })?
            } else {
                wrap(&self.text, width, |s| {
                    Ok(line.size
                        * s.chars()
                            .map(|ch| font.advances[usize::from(font.codes[&ch])])
                            .sum::<f32>())
                })?
            };
            Some(font)
        } else {
            None
        };
        let bytes = replace_block(doc, id, |block| {
            if let Some(font) = font.as_ref() {
                let mut data = String::new();
                for (i, value) in rows.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
                    writeln!(
                        data,
                        "{}",
                        font.line(value, line.size, line.position(i, self.leading))?
                    )?;
                }
                Ok(data.into_bytes())
            } else {
                original_font(block, &rows, &line, self.leading)
            }
        })?;
        Ok(Layout {
            bytes: self.align(engine, index, &line, &rows, bytes)?,
            lines: rows.join("\n"),
        })
    }

    // Preserve the source anchor even after closing and reopening a centred
    // or right-aligned paragraph. The first line fixes the column's origin.
    fn delta(&self, original: &Line, row: &Line, index: usize) -> eframe::egui::Vec2 {
        let baseline = original.position(index, self.leading);
        let origin = vec2(baseline.e(), baseline.f());
        let shift = original.anchor(self.source) - original.anchor(Alignment::Left)
            + (self.alignment.offset() - self.source.offset()) * self.width;
        let ink = row.anchor(self.alignment) - row.anchor(Alignment::Left);
        origin + original.axis() * (shift - ink) - vec2(row.matrix.e(), row.matrix.f())
    }

    fn align(
        &self,
        engine: &Pdfium,
        index: i32,
        line: &Line,
        rows: &[String],
        bytes: Vec<u8>,
    ) -> Result<Vec<u8>> {
        if self.source == Alignment::Left && self.alignment == Alignment::Left {
            return Ok(bytes);
        }
        // Shape the final encoded font before taking measurements. An estimate
        // based on character counts shifts CJK punctuation and proportional text.
        let working = engine.load_pdf_from_byte_slice(&bytes, None)?;
        {
            let mut page = working.pages().get(index)?;
            page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
            for (offset, (i, _)) in rows
                .iter()
                .enumerate()
                .filter(|(_, s)| !s.is_empty())
                .enumerate()
            {
                let mut item = page.objects().get(self.start + offset)?;
                let current = Line::read(&item).context("無法測量新行的實際字寬")?;
                let delta = self.delta(line, &current, i);
                let m = current.matrix;
                ensure!(delta.is_finite(), "段落位置無效");
                let run = item.as_text_object_mut().context("請重新選取段落")?;
                run.reset_matrix(PdfMatrix::new(
                    m.a(),
                    m.b(),
                    m.c(),
                    m.d(),
                    m.e() + delta.x,
                    m.f() + delta.y,
                ))?;
            }
            page.regenerate_content()?;
        }
        Ok(working.save_to_bytes()?)
    }

    // Include the whole chosen column, including the empty space to
    // either side of a short line. A tight crop hides alignment changes.
    pub fn preview_span(&self, item: &PdfPageObject<'_>) -> Result<PdfRect> {
        let line = Line::read(item).context("無法取得排版寬度")?;
        let origin = vec2(line.matrix.e(), line.matrix.f());
        let offset = line.anchor(self.alignment)
            - line.anchor(Alignment::Left)
            - self.width * self.alignment.offset();
        let first = origin + line.axis() * offset;
        let last = first + line.axis() * self.width;
        Ok(PdfRect::new(
            PdfPoints::new(first.y.min(last.y)),
            PdfPoints::new(first.x.min(last.x)),
            PdfPoints::new(first.y.max(last.y)),
            PdfPoints::new(first.x.max(last.x)),
        ))
    }

    pub fn verify(&self, before: &PdfPage<'_>, after: &PdfPage<'_>, rows: &str) -> Result<()> {
        let n = rows.lines().filter(|s| !s.is_empty()).count();
        super::verify(after, rows, Some(self.start))?;
        verify_range(before, after, self.start, self.originals.len(), n)?;
        check_space(before, after, self.start, self.originals.len(), n)?;
        let original = self.validate(before)?;
        for (actual, (i, _)) in rows
            .lines()
            .enumerate()
            .filter(|(_, s)| !s.is_empty())
            .enumerate()
        {
            let object = after.objects().get(self.start + actual)?;
            let new = Line::read(&object).context("無法讀取新段落")?;
            let delta = self.delta(&original, &new, i);
            ensure!(
                delta.length() < 0.08
                    && new.color == original.color
                    && (new.height() - original.height()).abs() < 0.05
                    && (self.local_font || new.font == original.font),
                "無法保留原文的格式或位置，文件未更改"
            );
        }
        Ok(())
    }
}

// Ask PDFium to encode the complete run first. A simple font uses one byte
// per character, Identity CID fonts use two. A mixed mapping must round-trip
// each split row correctly, otherwise verification rejects the entire edit.
fn original_font(
    mut block: Content,
    rows: &[String],
    line: &Line,
    leading: f32,
) -> Result<Vec<u8>> {
    let chars: usize = rows.iter().map(|s| s.chars().count()).sum();
    let show = block
        .operations
        .iter()
        .position(|o| matches!(o.operator.as_str(), "TJ" | "Tj"))
        .context(FALLBACK)?;
    let matrix = block
        .operations
        .iter()
        .position(|o| o.operator == "Tm")
        .context(FALLBACK)?;
    // PDFium can emit either a literal Tj or a single-string TJ array.
    // A positioned array also carries kerning, so never silently drop it.
    let encoded = block.operations[show].operands.first().context(FALLBACK)?;
    let text = match encoded {
        Object::Array(items) if items.len() == 1 => items[0].as_str()?,
        Object::String(data, _) => data,
        _ => anyhow::bail!(FALLBACK),
    }
    .to_owned();
    block.operations[show].operator = "Tj".into();
    let stride = text.len().checked_div(chars).context(FALLBACK)?;
    ensure!(
        matches!(stride, 1 | 2) && stride * chars == text.len(),
        FALLBACK
    );
    let mut bytes = Vec::new();
    let mut start = 0;
    for (i, row) in rows.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
        let m = line.position(i, leading);
        block.operations[matrix].operands = [m.a(), m.b(), m.c(), m.d(), m.e(), m.f()]
            .map(Object::Real)
            .into();
        let end = start + row.chars().count() * stride;
        block.operations[show].operands = vec![Object::String(
            text[start..end].to_vec(),
            StringFormat::Hexadecimal,
        )];
        bytes.extend(block.encode()?);
        bytes.push(b'\n');
        start = end;
    }
    Ok(bytes)
}

// Reject newly covered text, foreground images and form controls. A PDF may
// already contain a full-page background, or text over an existing image.
pub(crate) fn check_space(
    before: &PdfPage<'_>,
    after: &PdfPage<'_>,
    start: usize,
    old: usize,
    new: usize,
) -> Result<()> {
    let rect = |p: PdfRect| {
        Rect::from_min_max(
            pos2(p.left().value, p.bottom().value),
            pos2(p.right().value, p.top().value),
        )
    };
    let boxes = |page: &PdfPage<'_>, count| -> Result<Vec<Rect>> {
        (start..start + count)
            .map(|i| Ok(rect(page.objects().get(i)?.bounds()?.to_rect())))
            .collect()
    };
    let was = boxes(before, old)?;
    let now = boxes(after, new)?;
    let conflict = |obstacle: Rect| {
        if !obstacle.is_positive() {
            return false;
        }
        now.iter().any(|b| {
            let overlap = obstacle.intersect(*b);
            overlap.width() > 0.5
                && overlap.height() > 0.5
                && !was.iter().any(|old| old.expand(0.6).contains_rect(overlap))
        })
    };
    for (i, item) in before.objects().iter().enumerate() {
        if (start..start + old).contains(&i) {
            continue;
        }
        if item.as_text_object().is_some()
            || item.as_image_object().is_some()
            || item.as_x_object_form_object().is_some()
        {
            let bounds = rect(item.bounds()?.to_rect());
            if item.as_text_object().is_none()
                && i < start
                && was.iter().all(|r| bounds.contains_rect(*r))
            {
                continue;
            }
            ensure!(
                !conflict(bounds),
                "文字會蓋住旁邊的內容，請調整欄寬、行距或一併編輯相鄰行"
            );
        }
    }
    for a in before.annotations().iter() {
        if matches!(
            a.annotation_type(),
            PdfPageAnnotationType::Widget | PdfPageAnnotationType::Link
        ) && !a.is_hidden()
            && !a.is_printable_but_not_viewable()
        {
            ensure!(
                !conflict(rect(a.bounds()?)),
                "文字會蓋住表單或連結，請調整欄寬或行距"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_wrap_respects_words_graphemes_punctuation_and_manual_breaks() -> Result<()> {
        let measure = |s: &str| Ok(s.graphemes(true).count() as f32);
        assert_eq!(
            wrap("Quickly edit text\n\nnext", 10., measure)?,
            ["Quickly", "edit text", "", "next"]
        );
        assert_eq!(
            wrap("繁體中文，測試。", 4., measure)?,
            ["繁體中", "文，測", "試。"]
        );
        assert_eq!(wrap("A\u{301}bcde", 2., measure)?, ["A\u{301}b", "cd", "e"]);
        assert!(wrap("Too narrow", 0.1, measure).is_err());
        assert!(wrap(&"a".repeat(130), 1., measure).is_err());
        assert_eq!(
            join_lines(&["Hello".into(), "from the".into(), "office".into()]),
            "Hello from the office"
        );
        assert_eq!(join_lines(&["文件".into(), "測試".into()]), "文件測試");
        Ok(())
    }
}
