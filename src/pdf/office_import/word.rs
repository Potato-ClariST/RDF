use super::{
    Notes,
    model::*,
    package::{Links, Package},
    xml::Node,
};
use anyhow::{Context, Result, ensure};

const STYLE: &str = "Word 文字會依本機字型重新排版。每段採用第一個可見字串的格式。";
const FIELDS: &str = "欄位只保留已儲存的顯示文字，超連結不具互動功能。";

fn val<'a>(props: Option<&'a Node>, name: &str) -> Option<&'a str> {
    props?.child(name)?.attr("val")
}

fn format(para: &Node) -> Text {
    let props = para.child("pPr");
    let kind = val(props, "pStyle").unwrap_or("");
    let mut text = Text {
        align: Align::read(val(props, "jc")),
        ..Default::default()
    };
    match kind {
        "Title" | "Heading1" | "Heading2" | "Heading3" => {
            text.bold = true;
            text.size = match kind {
                "Title" => 26.,
                "Heading1" => 20.,
                "Heading2" => 16.,
                _ => 14.,
            };
            text.before = 7.;
            text.after = 8.;
            text.color = [30, 66, 101];
        }
        _ => {}
    }
    if let Some(spacing) = props.and_then(|n| n.child("spacing")) {
        if let Some(v) = spacing.num("after") {
            text.after = (v / 20.).clamp(0., 72.);
        }
        if let Some(v) = spacing.num("before") {
            text.before = (v / 20.).clamp(0., 72.);
        }
    }
    text
}

fn special(blocks: &mut Vec<Block>, text: &mut Text, item: Block) {
    if !text.value.is_empty() {
        blocks.push(Block::Text(text.clone()));
        text.value.clear();
    }
    blocks.push(item);
}

struct Paragraph<'a> {
    links: &'a Links,
    notes: &'a mut Notes,
    blocks: Vec<Block>,
    text: Text,
    styled: bool,
}

impl Paragraph<'_> {
    fn visit(&mut self, node: &Node) {
        match node.name.as_str() {
            "r" => {
                let props = node.child("rPr");
                if props
                    .and_then(|r| r.child("vanish"))
                    .is_some_and(|e| enabled(e.attr("val")))
                {
                    self.notes.insert("已略過隱藏文字及刪除的修訂。");
                    return;
                }
                if !self.styled && node.child("t").is_some() {
                    if let Some(sz) = props.and_then(|n| n.child("sz")).and_then(|n| n.num("val")) {
                        self.text.size = sz * 0.5;
                    }
                    if let Some(b) = props.and_then(|n| n.child("b")) {
                        self.text.bold = enabled(b.attr("val"));
                    }
                    if let Some(rgb) = val(props, "color").and_then(color) {
                        self.text.color = rgb;
                    }
                    self.styled = true;
                }
            }
            "t" => {
                self.text.value.push_str(&node.text);
                return;
            }
            "tab" => {
                self.text.value.push_str("    ");
                return;
            }
            "br" if node.attr("type") == Some("page") => {
                special(&mut self.blocks, &mut self.text, Block::Break);
                return;
            }
            "br" | "cr" => {
                self.text.value.push('\n');
                return;
            }
            "drawing" => {
                if let Some(pic) = Picture::from_xml(node, self.links, self.notes) {
                    if node.child("anchor").is_some() {
                        self.notes.insert("浮動圖片改為隨段落排列。");
                    }
                    special(&mut self.blocks, &mut self.text, Block::Picture(pic));
                } else {
                    self.notes.insert("已略過無法解析的繪圖或圖表。");
                }
                return;
            }
            "object" | "pict" | "AlternateContent" | "oMath" | "oMathPara"
            | "footnoteReference" | "endnoteReference" => {
                self.notes
                    .insert("已略過舊式圖片、內嵌物件、方程式及註腳。");
                return;
            }
            "del" | "moveFrom" => {
                self.notes.insert("已略過隱藏文字及刪除的修訂。");
                return;
            }
            "instrText" | "fldChar" => {
                self.notes.insert(FIELDS);
                return;
            }
            "hyperlink" | "fldSimple" => {
                self.notes.insert(FIELDS);
            }
            "pPr" | "rPr" | "sdtPr" => return,
            _ => {}
        }
        for child in &node.children {
            self.visit(child);
        }
    }
}

fn paragraph(para: &Node, links: &Links, notes: &mut Notes) -> Vec<Block> {
    let mut parser = Paragraph {
        links,
        notes,
        blocks: Vec::new(),
        text: format(para),
        styled: false,
    };
    if let Some(props) = para.child("pPr") {
        if props
            .child("pageBreakBefore")
            .is_some_and(|e| enabled(e.attr("val")))
        {
            parser.blocks.push(Block::Break);
        }
        if props.child("numPr").is_some() {
            parser.text.value.push_str("- ");
            parser.notes.insert("Word 清單的自動編號改用短橫線。");
        }
    }
    parser.visit(para);
    if !parser.text.value.is_empty() || parser.blocks.is_empty() {
        parser.blocks.push(Block::Text(parser.text));
    }
    parser.blocks
}

fn table(node: &Node, links: &Links, notes: &mut Notes) -> Result<Vec<Block>> {
    let mut grid = Table::default();
    let mut images = Vec::new();
    if let Some(columns) = node.child("tblGrid") {
        grid.widths = columns
            .named("gridCol")
            .map(|c| c.num("w").unwrap_or(1800.) / 20.)
            .collect();
        ensure!(grid.widths.len() <= 128, BIG);
    }
    for tr in node.named("tr") {
        let mut row = Row::default();
        if let Some(props) = tr.child("trPr") {
            row.height = props
                .child("trHeight")
                .and_then(|n| n.num("val"))
                .unwrap_or(0.)
                / 20.;
            grid.header |= grid.rows.is_empty() && props.child("tblHeader").is_some();
        }
        for tc in tr.named("tc") {
            let props = tc.child("tcPr");
            let span = props
                .and_then(|p| p.child("gridSpan"))
                .and_then(|n| n.int("val"))
                .unwrap_or(1);
            ensure!((1..=128).contains(&span), BIG);
            let fill = props
                .and_then(|p| p.child("shd"))
                .and_then(|n| n.attr("fill"))
                .and_then(color);
            let mut cell = Cell {
                span,
                fill,
                ..Default::default()
            };
            if props.is_some_and(|p| p.child("vMerge").is_some()) {
                notes.insert("已保留表格文字，縱向合併儲存格改為分列顯示。");
            }
            if tc.child("tbl").is_some() {
                notes.insert("不匯入巢狀表格。");
            }
            for para in tc.named("p") {
                for item in paragraph(para, links, notes) {
                    match item {
                        Block::Text(t) if cell.text.value.is_empty() => cell.text = t,
                        Block::Text(t) => {
                            cell.text.value.push('\n');
                            cell.text.value.push_str(&t.value);
                        }
                        Block::Picture(_) => images.push(item),
                        Block::Break => row.break_after = true,
                        _ => {}
                    }
                }
            }
            row.cells.push(cell);
        }
        grid.push(row)?;
    }
    let mut output = vec![Block::Table(grid)];
    if !images.is_empty() {
        notes.insert("表格中的圖片會放在表格後方。");
        output.extend(images);
    }
    Ok(output)
}

fn section(props: Option<&Node>, blocks: Vec<Block>, notes: &mut Notes) -> Result<Section> {
    let mut size = A4;
    if let Some(pg) = props.and_then(|p| p.child("pgSz")) {
        size = (
            pg.num("w").unwrap_or(A4.0 * 20.) / 20.,
            pg.num("h").unwrap_or(A4.1 * 20.) / 20.,
        );
        if pg.attr("orient") == Some("landscape") && size.0 < size.1 {
            size = (size.1, size.0);
        }
    }
    let mut section = Section::blank(size, 54.)?;
    if let Some(margins) = props.and_then(|n| n.child("pgMar")) {
        let side = |k| margins.num(k).map(|m| m / 20.).unwrap_or(54.).max(0.);
        let x = side("left");
        let y = side("top");
        let body = Bounds::new(
            x,
            y,
            size.0 - x - side("right"),
            size.1 - y - side("bottom"),
        );
        ensure!(
            body.w >= 60. && body.h >= 60.,
            "頁面邊界未留下足夠的排版空間"
        );
        section.body = body;
    }
    if let Some(props) = props {
        if props.child("headerReference").is_some() || props.child("footerReference").is_some() {
            notes.insert("不匯入頁首、頁尾及自動頁碼。");
        }
        if props
            .child("cols")
            .and_then(|n| n.int("num"))
            .is_some_and(|n| n > 1)
        {
            notes.insert("多欄文章改為單欄。");
        }
        if val(Some(props), "type") == Some("continuous") {
            notes.insert("連續分節改為另起一頁。");
        }
    }
    section.blocks = blocks;
    Ok(section)
}

pub(super) fn read(pkg: &Package, notes: &mut Notes) -> Result<Vec<Section>> {
    notes.insert(STYLE);
    let root = pkg.xml(pkg.kind.part())?;
    let body = root.child("body").context("找不到 Word 正文")?;
    let links = pkg.links(pkg.kind.part(), notes)?;
    let mut output = Vec::new();
    let mut blocks = Vec::new();
    for item in &body.children {
        pkg.job.check()?;
        match item.name.as_str() {
            "p" => {
                blocks.extend(paragraph(item, &links, notes));
                if let Some(props) = item.child("pPr").and_then(|p| p.child("sectPr")) {
                    output.push(section(Some(props), std::mem::take(&mut blocks), notes)?);
                }
            }
            "tbl" => blocks.extend(table(item, &links, notes)?),
            "sectPr" => {}
            "sdt" => {
                if let Some(content) = item.child("sdtContent") {
                    for p in content.named("p") {
                        blocks.extend(paragraph(p, &links, notes));
                    }
                }
                notes.insert("內容控制項只保留已顯示的段落。");
            }
            _ => {
                notes.insert("已略過不支援的 Word 區塊。");
            }
        }
        ensure!(output.len() <= MAX_PAGES && blocks.len() <= 50_000, BIG);
    }
    if !blocks.is_empty() {
        output.push(section(body.child("sectPr"), blocks, notes)?);
    }
    Ok(output)
}
