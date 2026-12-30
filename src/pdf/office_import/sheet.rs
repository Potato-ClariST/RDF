use super::{Notes, model::*, package::Package, xml::Node};
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, HashSet};

const HIDDEN: &str = "已略過隱藏工作表、隱藏列或欄。";
const FORMULAS: &str = "公式採用已儲存的結果，沒有結果時顯示公式文字。未重新計算。";
const FORMAT: &str = "自訂格式、日期及貨幣可能顯示為原始儲存值。";
const GRID: &str = "每張工作表獨立分頁。欄寬與列高依內容調整，跨欄合併及列印範圍不套用。";

fn column(reference: &str) -> Option<usize> {
    let mut n = 0usize;
    for byte in reference.bytes().take_while(u8::is_ascii_alphabetic) {
        n = n
            .checked_mul(26)?
            .checked_add(usize::from(byte.to_ascii_uppercase() - b'A' + 1))?;
    }
    n.checked_sub(1)
}

#[derive(Clone, Default)]
struct Style {
    font: Text,
    fill: Option<Color>,
    custom: bool,
}

fn styles(pkg: &Package) -> Result<Vec<Style>> {
    if pkg.bytes("xl/styles.xml").is_none() {
        return Ok(Vec::new());
    }
    let root = pkg.xml("xl/styles.xml")?;
    let mut fonts = Vec::new();
    if let Some(list) = root.child("fonts") {
        for font in list.named("font") {
            fonts.push(Text {
                bold: font.child("b").is_some_and(|n| enabled(n.attr("val"))),
                color: font
                    .child("color")
                    .and_then(|n| n.attr("rgb"))
                    .and_then(color)
                    .unwrap_or([26, 34, 43]),
                size: font.child("sz").and_then(|n| n.num("val")).unwrap_or(11.),
                ..Default::default()
            });
        }
    }
    let mut fills = Vec::new();
    if let Some(list) = root.child("fills") {
        for fill in list.named("fill") {
            fills.push(
                fill.find("fgColor")
                    .and_then(|n| n.attr("rgb"))
                    .and_then(color),
            );
        }
    }
    let mut styles = Vec::new();
    if let Some(list) = root.child("cellXfs") {
        for item in list.named("xf") {
            let mut font = fonts
                .get(item.int("fontId").unwrap_or_default())
                .cloned()
                .unwrap_or_default();
            font.align = Align::read(item.child("alignment").and_then(|n| n.attr("horizontal")));
            styles.push(Style {
                font,
                fill: item
                    .int("fillId")
                    .and_then(|i| fills.get(i))
                    .copied()
                    .flatten(),
                custom: item.int("numFmtId").is_some_and(|i| i > 1),
            });
        }
    }
    Ok(styles)
}

fn strings(pkg: &Package) -> Result<Vec<String>> {
    if pkg.bytes("xl/sharedStrings.xml").is_none() {
        return Ok(Vec::new());
    }
    let root = pkg.xml("xl/sharedStrings.xml")?;
    let mut values = Vec::new();
    for si in root.named("si") {
        let mut text = String::new();
        for item in &si.children {
            if matches!(item.name.as_str(), "t" | "r") {
                item.collect_text("t", &mut text);
            }
        }
        values.push(text);
    }
    Ok(values)
}

fn value(node: &Node, shared: &[String], notes: &mut Notes) -> Result<String> {
    let v = node.child("v").map(|n| n.text.as_str()).unwrap_or_default();
    if let Some(formula) = node.child("f") {
        notes.insert(FORMULAS);
        if v.is_empty() {
            ensure!(
                !formula.text.is_empty(),
                "工作表有未儲存結果的共用公式，無法確認內容"
            );
            return Ok(format!("={}", formula.text));
        }
    }
    match node.attr("t") {
        Some("s") => Ok(shared
            .get(v.parse::<usize>().context("無效的共用字串索引")?)
            .context("找不到工作表共用字串")?
            .clone()),
        Some("inlineStr") => {
            let mut s = String::new();
            if let Some(is) = node.child("is") {
                is.collect_text("t", &mut s);
            }
            Ok(s)
        }
        Some("b") => Ok(if v == "1" { "TRUE" } else { "FALSE" }.into()),
        _ => Ok(v.into()),
    }
}

fn append_pictures(
    sheet: &Node,
    part: &str,
    pkg: &Package,
    notes: &mut Notes,
    section: &mut Section,
) -> Result<()> {
    let links = pkg.links(part, notes)?;
    for node in sheet.named("drawing") {
        let Some(name) = node.attr("id").and_then(|id| links.target(id, "drawing")) else {
            continue;
        };
        let drawing = pkg.xml(name)?;
        let media = pkg.links(name, notes)?;
        for anchor in &drawing.children {
            if let Some(pic) = Picture::from_xml(anchor, &media, notes) {
                notes.insert("工作表圖片按原次序放在資料表下方，避免遮蓋儲存格。");
                section.blocks.push(Block::Picture(pic));
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct Budget {
    text_bytes: usize,
    cells: usize,
}

impl Budget {
    fn reserve_grid(&mut self, columns: usize, rows: usize) -> Result<()> {
        let slots = columns.checked_mul(rows).context(BIG)?;
        self.cells = self.cells.checked_add(slots).context(BIG)?;
        ensure!(self.cells <= 50_000 && rows <= 10_000, BIG);
        Ok(())
    }
}

fn sheet(
    pkg: &Package,
    part: &str,
    title: &str,
    shared: &[String],
    styles: &[Style],
    notes: &mut Notes,
    budget: &mut Budget,
) -> Result<Section> {
    let root = pkg.xml(part)?;
    ensure!(root.name == "worksheet", "不支援這種工作表");
    let mut size = if root.child("pageSetup").and_then(|p| p.attr("paperSize")) == Some("1") {
        (612., 792.)
    } else {
        A4
    };
    if root.child("pageSetup").and_then(|p| p.attr("orientation")) == Some("landscape") {
        size = (size.1, size.0);
    }
    let mut section = Section::blank(size, 35.)?;
    let mut widths = [68_f32; 128];
    let mut hidden = [false; 128];
    if let Some(cols) = root.child("cols") {
        for c in cols.named("col") {
            let start = c.int("min").unwrap_or(1).saturating_sub(1);
            let stop = c.int("max").unwrap_or(1).min(128);
            for i in start..stop {
                hidden[i] = c.attr("hidden").is_some_and(|s| enabled(Some(s)));
                widths[i] = (c.num("width").unwrap_or(12.) * 5.8).clamp(24., 320.);
                if hidden[i] {
                    notes.insert(HIDDEN);
                }
            }
        }
    }
    let breaks: HashSet<_> = root
        .child("rowBreaks")
        .into_iter()
        .flat_map(|b| b.named("brk"))
        .filter_map(|b| b.int("id"))
        .collect();
    let mut rows = Vec::new();
    let mut last_col = 0;
    let mut count = 0;
    if let Some(data) = root.child("sheetData") {
        for (i, row) in data.named("row").enumerate() {
            pkg.job.check()?;
            if row.attr("hidden").is_some_and(|v| enabled(Some(v))) {
                notes.insert(HIDDEN);
                continue;
            }
            let mut cells = BTreeMap::new();
            for (offset, node) in row.named("c").enumerate() {
                if node.child("v").is_none()
                    && node.child("is").is_none()
                    && node.child("f").is_none()
                {
                    continue;
                }
                let col = match node.attr("r") {
                    Some(refname) => column(refname).context("工作表含有無效的儲存格位置")?,
                    None => offset,
                };
                ensure!(col < 128, "工作表資料欄位超過 128 欄");
                if hidden[col] {
                    continue;
                }
                let input = value(node, shared, notes)?;
                budget.text_bytes = budget.text_bytes.checked_add(input.len()).context(BIG)?;
                count += 1;
                ensure!(budget.text_bytes <= 4 * 1024 * 1024 && count <= 50_000, BIG);
                last_col = last_col.max(col + 1);
                let style = node
                    .int("s")
                    .and_then(|i| styles.get(i))
                    .cloned()
                    .unwrap_or_default();
                if style.custom {
                    notes.insert(FORMAT);
                }
                let mut text = style.font;
                if text.align == Align::Left && matches!(node.attr("t"), None | Some("n")) {
                    text.align = Align::Right;
                }
                text.value = input;
                cells.insert(
                    col,
                    Cell {
                        text,
                        fill: style.fill,
                        span: 1,
                    },
                );
            }
            if !cells.is_empty() {
                rows.push((
                    cells,
                    row.num("ht").unwrap_or(0.).clamp(0., 300.),
                    breaks.contains(&row.int("r").unwrap_or(i + 1)),
                ));
            }
        }
    }
    let cols: Vec<_> = (0..last_col).filter(|&i| !hidden[i]).collect();
    // Charge empty cells in sparse grids before expanding rows into layouts.
    budget.reserve_grid(cols.len(), rows.len())?;
    let mut groups = Vec::new();
    let mut start = 0;
    while start < cols.len() {
        let mut stop = start;
        let mut used = 0.;
        while stop < cols.len() {
            let next = widths[cols[stop]];
            if stop > start && used + next > section.body.w * 1.2 {
                break;
            }
            used += next;
            stop += 1;
        }
        groups.push(start..stop);
        start = stop;
    }
    if groups.len() > 1 {
        notes.insert("較寬的工作表已分成多組欄位，各組從新頁開始。");
    }
    for (i, range) in groups.iter().enumerate() {
        if i > 0 {
            section.blocks.push(Block::Break);
        }
        let heading = if groups.len() == 1 {
            title.into()
        } else {
            format!("{title}  ({}/{})", i + 1, groups.len())
        };
        section.blocks.push(Block::Text(Text {
            value: heading,
            size: 15.,
            bold: true,
            color: [29, 66, 98],
            after: 10.,
            ..Default::default()
        }));
        let group = &cols[range.clone()];
        let mut grid = Table {
            widths: group.iter().map(|&c| widths[c]).collect(),
            ..Default::default()
        };
        for (cells, height, break_after) in &rows {
            let row = Row {
                cells: group
                    .iter()
                    .map(|c| cells.get(c).cloned().unwrap_or_default())
                    .collect(),
                height: *height,
                break_after: *break_after,
            };
            if grid.rows.is_empty() {
                grid.header = row.cells.iter().any(|c| c.text.bold);
            }
            grid.push(row)?;
        }
        section.blocks.push(Block::Table(grid));
    }
    append_pictures(&root, part, pkg, notes, &mut section)?;
    Ok(section)
}

pub(super) fn read(pkg: &Package, notes: &mut Notes) -> Result<Vec<Section>> {
    notes.insert(GRID);
    let root = pkg.xml(pkg.kind.part())?;
    let index = root.child("sheets").context("找不到活頁簿工作表")?;
    let links = pkg.links(pkg.kind.part(), notes)?;
    let shared = strings(pkg)?;
    let styles = styles(pkg)?;
    let mut sections = Vec::new();
    let mut budget = Budget::default();
    for item in index.named("sheet") {
        pkg.job.check()?;
        if matches!(item.attr("state"), Some("hidden" | "veryHidden")) {
            notes.insert(HIDDEN);
            continue;
        }
        let Some(part) = item.attr("id").and_then(|s| links.target(s, "worksheet")) else {
            notes.insert("已略過非資料工作表。");
            continue;
        };
        let title = item.attr("name").unwrap_or("Sheet");
        ensure!(title.len() <= 512, BIG);
        let section = sheet(pkg, part, title, &shared, &styles, notes, &mut budget)?;
        if !section.blocks.is_empty() {
            sections.push(section);
        }
        ensure!(sections.len() <= MAX_PAGES, BIG);
    }
    Ok(sections)
}

#[test]
fn sparse_workbook_limits_apply_across_sheets() {
    let mut budget = Budget::default();
    assert!(budget.reserve_grid(100, 300).is_ok());
    assert!(budget.reserve_grid(50, 400).is_ok());
    assert!(budget.reserve_grid(1, 1).is_err());
    assert!(Budget::default().reserve_grid(1, 10_001).is_err());
}
