use super::{
    Notes,
    model::*,
    package::{Links, Package},
    xml::Node,
};
use anyhow::{Context, Result, ensure};

const STATIC: &str = "投影片採用靜態版面，母片、主題效果、動畫、轉場、影片及講者備忘稿不匯入。";
const INHERITED: &str = "繼承母片的預留位置採用標題或內文區域。";
const SHAPES: &str = "只保留簡單矩形底色。複雜圖案、旋轉、陰影及漸層會略過。";

fn fill(node: &Node) -> Option<Color> {
    node.child("solidFill")?
        .child("srgbClr")?
        .attr("val")
        .and_then(color)
}

fn paragraph(n: &Node, default: f32, notes: &mut Notes) -> Text {
    let props = n.child("pPr");
    let mut text = Text {
        size: default,
        after: 3.,
        align: Align::read(props.and_then(|p| p.attr("algn"))),
        ..Default::default()
    };
    if props.is_some_and(|p| p.child("buChar").is_some() || p.child("buAutoNum").is_some()) {
        text.value.push_str("- ");
    }
    let mut styled = false;
    for child in &n.children {
        match child.name.as_str() {
            "r" | "fld" => {
                if child.name == "fld" {
                    notes.insert("投影片欄位只使用已顯示的文字。");
                }
                if !styled && let Some(fmt) = child.child("rPr").or_else(|| props?.child("defRPr"))
                {
                    text.size = fmt.num("sz").map(|v| v / 100.).unwrap_or(default);
                    text.bold = fmt.attr("b").is_some_and(|v| enabled(Some(v)));
                    if let Some(rgb) = fill(fmt) {
                        text.color = rgb;
                    }
                    styled = true;
                }
                if let Some(t) = child.child("t") {
                    text.value.push_str(&t.text);
                }
            }
            "br" => text.value.push('\n'),
            _ => {}
        }
    }
    text
}

fn table(n: &Node, notes: &mut Notes) -> Result<Table> {
    let mut table = Table::default();
    if let Some(grid) = n.child("tblGrid") {
        table.widths = grid
            .named("gridCol")
            .map(|n| n.num("w").unwrap_or(EMU * 50.) / EMU)
            .collect();
        ensure!(table.widths.len() <= 128, BIG);
    }
    for tr in n.named("tr") {
        let mut row = Row {
            height: tr.num("h").unwrap_or(0.) / EMU,
            ..Default::default()
        };
        for tc in tr.named("tc") {
            if tc.attr("hMerge").is_some_and(|v| enabled(Some(v))) {
                continue;
            }
            if tc.attr("vMerge").is_some() {
                notes.insert("縱向合併儲存格改為分列顯示。");
            }
            let span = tc.int("gridSpan").unwrap_or(1);
            ensure!((1..=128).contains(&span), BIG);
            let mut cell = Cell {
                span,
                fill: tc.child("tcPr").and_then(fill),
                ..Default::default()
            };
            if let Some(body) = tc.child("txBody") {
                for (index, p) in body.named("p").enumerate() {
                    let text = paragraph(p, 12., notes);
                    if index == 0 {
                        cell.text = text;
                    } else {
                        cell.text.value.push('\n');
                        cell.text.value.push_str(&text.value);
                    }
                }
            }
            row.cells.push(cell);
        }
        table.push(row)?;
    }
    Ok(table)
}

fn extent(n: &Node) -> Option<Bounds> {
    let tr = n.child("xfrm").or_else(|| n.child("spPr")?.child("xfrm"))?;
    let offset = tr.child("off")?;
    let extent = tr.child("ext")?;
    Some(Bounds::new(
        offset.num("x")? / EMU,
        offset.num("y")? / EMU,
        extent.num("cx")? / EMU,
        extent.num("cy")? / EMU,
    ))
}

fn shape(node: &Node, links: &Links, section: &mut Section, notes: &mut Notes) -> Result<()> {
    if node
        .find("cNvPr")
        .and_then(|n| n.attr("hidden"))
        .is_some_and(|v| enabled(Some(v)))
    {
        notes.insert("已略過隱藏的投影片或物件。");
        return Ok(());
    }
    let kind = node.find("ph").and_then(|p| p.attr("type"));
    let title = matches!(kind, Some("title" | "ctrTitle"));
    let (w, h) = section.size;
    let rect = extent(node).unwrap_or_else(|| {
        notes.insert(INHERITED);
        if title {
            Bounds::new(w * 0.06, h * 0.05, w * 0.88, h * 0.17)
        } else {
            Bounds::new(w * 0.06, h * 0.25, w * 0.88, h * 0.67)
        }
    });
    if rect.x < 0.
        || rect.y < 0.
        || rect.w <= 0.
        || rect.h <= 0.
        || rect.x + rect.w > w + 1.
        || rect.y + rect.h > h + 1.
    {
        notes.insert("已略過超出投影片或無法顯示的物件。");
        return Ok(());
    }
    let mut frame = Frame {
        bounds: rect,
        fill: None,
        blocks: Vec::new(),
    };
    match node.name.as_str() {
        "pic" => {
            if let Some(mut pic) = Picture::from_xml(node, links, notes) {
                pic.width = rect.w;
                pic.height = rect.h;
                frame.blocks.push(Block::Picture(pic));
            }
        }
        "graphicFrame" => {
            if let Some(grid) = node.find("tbl") {
                frame.blocks.push(Block::Table(table(grid, notes)?));
            } else {
                notes.insert("不匯入圖表、內嵌物件及 SmartArt。");
            }
        }
        "sp" => {
            frame.fill = node.child("spPr").and_then(fill);
            if node
                .find("prstGeom")
                .is_some_and(|n| n.attr("prst") != Some("rect"))
                || node.find("xfrm").is_some_and(|n| n.attr("rot").is_some())
                || node.find("gradFill").is_some()
            {
                notes.insert(SHAPES);
            }
            if let Some(body) = node.child("txBody") {
                for p in body.named("p") {
                    let mut text = paragraph(p, if title { 32. } else { 18. }, notes);
                    if title {
                        text.bold = true;
                    }
                    frame.blocks.push(Block::Text(text));
                }
            }
        }
        _ => {
            notes.insert(SHAPES);
        }
    }
    if frame.fill.is_some() || !frame.blocks.is_empty() {
        section.frames.push(frame);
    }
    Ok(())
}

fn slide(
    pkg: &Package,
    name: &str,
    size: (f32, f32),
    notes: &mut Notes,
) -> Result<Option<Section>> {
    let root = pkg.xml(name)?;
    if !enabled(root.attr("show")) {
        notes.insert("已略過隱藏的投影片或物件。");
        return Ok(None);
    }
    let common = root.child("cSld").context("找不到投影片內容")?;
    let nodes = common.child("spTree").context("找不到投影片物件")?;
    let links = pkg.links(name, notes)?;
    let mut section = Section::blank(size, 0.)?;
    section.background = common
        .child("bg")
        .and_then(|n| n.child("bgPr"))
        .and_then(fill);
    for node in &nodes.children {
        pkg.job.check()?;
        match node.name.as_str() {
            "sp" | "pic" | "graphicFrame" => shape(node, &links, &mut section, notes)?,
            "nvGrpSpPr" | "grpSpPr" | "extLst" => {}
            "grpSp" => {
                notes.insert("群組物件不匯入。請先在原始簡報取消群組。");
            }
            _ => {
                notes.insert(SHAPES);
            }
        }
        ensure!(section.frames.len() <= 2000, BIG);
    }
    Ok(Some(section))
}

pub(super) fn read(pkg: &Package, notes: &mut Notes) -> Result<Vec<Section>> {
    notes.insert(STATIC);
    notes.insert("文字按第一個字串的格式重新換行，必要時會縮小以配合文字框。");
    let root = pkg.xml(pkg.kind.part())?;
    let order = root.child("sldIdLst").context("找不到簡報頁序")?;
    let links = pkg.links(pkg.kind.part(), notes)?;
    let size = root
        .child("sldSz")
        .and_then(|n| Some((n.num("cx")? / EMU, n.num("cy")? / EMU)))
        .unwrap_or((720., 540.));
    let mut slides = Vec::new();
    for node in order.named("sldId") {
        pkg.job.check()?;
        let name = node
            .attr("r:id")
            .and_then(|id| links.target(id, "slide"))
            .context("找不到對應投影片")?;
        if let Some(section) = slide(pkg, name, size, notes)? {
            slides.push(section);
        }
        ensure!(slides.len() <= MAX_PAGES, BIG);
    }
    Ok(slides)
}
