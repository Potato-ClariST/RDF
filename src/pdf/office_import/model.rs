use super::{Notes, package::Links, xml::Node};
use anyhow::{Result, ensure};
pub(super) const EMU: f32 = 12_700.;
pub(super) const A4: (f32, f32) = (595.28, 841.89);
pub(super) const MAX_PAGES: usize = 500;
pub(super) const BIG: &str = "Office 版面超過 500 頁、100 萬字、50,000 個儲存格或 256 張圖片的上限";
pub(super) type Color = [u8; 3];

pub(super) fn color(value: &str) -> Option<Color> {
    let value = value.strip_prefix('#').unwrap_or(value);
    if !value.is_ascii() || !matches!(value.len(), 6 | 8) {
        return None;
    }
    let value = &value[value.len() - 6..];
    let channel = |index| u8::from_str_radix(&value[index..index + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

pub(super) fn enabled(value: Option<&str>) -> bool {
    !matches!(value, Some("0" | "false" | "off" | "no"))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Align {
    #[default]
    Left,
    Center,
    Right,
}
impl Align {
    pub fn read(value: Option<&str>) -> Self {
        match value {
            Some("center" | "ctr") => Self::Center,
            Some("right" | "r" | "end") => Self::Right,
            _ => Self::Left,
        }
    }
}

#[derive(Clone)]
pub(super) struct Text {
    pub value: String,
    pub size: f32,
    pub bold: bool,
    pub color: Color,
    pub align: Align,
    pub before: f32,
    pub after: f32,
}

impl Default for Text {
    fn default() -> Self {
        Self {
            value: String::new(),
            size: 11.,
            bold: false,
            color: [27, 31, 38],
            align: Align::Left,
            before: 0.,
            after: 5.,
        }
    }
}

impl Text {
    pub fn clean(&mut self) {
        self.value = self
            .value
            .chars()
            .map(|c| {
                if (c.is_control() && c != '\n') || matches!(c, '\u{00a0}' | '\u{202f}') {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        self.size = self.size.clamp(5., 96.);
    }
}

#[derive(Clone, Default)]
pub(super) struct Cell {
    pub text: Text,
    pub fill: Option<Color>,
    pub span: usize,
}

#[derive(Default)]
pub(super) struct Row {
    pub cells: Vec<Cell>,
    pub height: f32,
    pub break_after: bool,
}

#[derive(Default)]
pub(super) struct Table {
    pub widths: Vec<f32>,
    pub rows: Vec<Row>,
    pub header: bool,
}

impl Table {
    pub fn push(&mut self, row: Row) -> Result<()> {
        let cols = row.cells.iter().map(|cell| cell.span.max(1)).sum::<usize>();
        ensure!(cols <= 128 && self.rows.len() < 10_000, BIG);
        self.rows.push(row);
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct Picture {
    pub key: String,
    pub width: f32,
    pub height: f32,
    pub crop: [u32; 4],
}

impl Picture {
    pub fn from_xml(node: &Node, links: &Links, notes: &mut Notes) -> Option<Self> {
        let blip = node.find("blip")?;
        let Some(key) = blip.attr("embed").and_then(|id| links.target(id, "image")) else {
            notes.insert("略過外部或無法解析的圖片，不會讀取外部來源。");
            return None;
        };
        let ext = node.find("extent").or_else(|| node.find("ext"));
        let width = ext.and_then(|n| n.num("cx")).unwrap_or(0.) / EMU;
        let height = ext.and_then(|n| n.num("cy")).unwrap_or(0.) / EMU;
        let mut crop = [0; 4];
        if let Some(rect) = node.find("srcRect") {
            for (i, key) in ["l", "t", "r", "b"].into_iter().enumerate() {
                if let Some(value) = rect.attr(key) {
                    let Some(fraction) = value.parse::<u32>().ok().filter(|v| *v < 100_000) else {
                        notes.insert("已略過含有特殊裁切的圖片。");
                        return None;
                    };
                    crop[i] = fraction;
                }
            }
        }
        Some(Self {
            key: key.into(),
            width,
            height,
            crop,
        })
    }
}

pub(super) enum Block {
    Text(Text),
    Table(Table),
    Picture(Picture),
    Break,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Bounds {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Bounds {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn inset(self, padding: f32) -> Self {
        Self::new(
            self.x + padding,
            self.y + padding,
            (self.w - 2. * padding).max(1.),
            (self.h - 2. * padding).max(1.),
        )
    }
}

pub(super) struct Frame {
    pub bounds: Bounds,
    pub fill: Option<Color>,
    pub blocks: Vec<Block>,
}

pub(super) struct Section {
    pub size: (f32, f32),
    pub body: Bounds,
    pub background: Option<Color>,
    pub blocks: Vec<Block>,
    pub frames: Vec<Frame>,
}
impl Section {
    pub fn blank(size: (f32, f32), margin: f32) -> Result<Self> {
        ensure!(
            (72.0..=3600.).contains(&size.0) && (72.0..=3600.).contains(&size.1),
            "Office 頁面尺寸不支援"
        );
        let body = Bounds::new(0., 0., size.0, size.1).inset(margin);
        Ok(Self {
            size,
            body,
            background: None,
            blocks: Vec::new(),
            frames: Vec::new(),
        })
    }
}

pub(super) fn validate(sections: &mut [Section]) -> Result<String> {
    use std::collections::BTreeSet;
    ensure!(!sections.is_empty(), "找不到可匯入的頁面");
    ensure!(sections.len() <= MAX_PAGES, BIG);
    let mut letters = BTreeSet::from([' ', '?']);
    let (mut chars, mut cells, mut pictures) = (0, 0, 0);
    for section in sections {
        for block in section
            .blocks
            .iter_mut()
            .chain(section.frames.iter_mut().flat_map(|f| &mut f.blocks))
        {
            let mut register = |text: &mut Text| {
                text.clean();
                letters.extend(text.value.chars().filter(|ch| *ch != '\n'));
                chars += text.value.chars().count();
            };
            match block {
                Block::Text(text) => register(text),
                Block::Picture(_) => pictures += 1,
                Block::Table(table) => {
                    for row in &mut table.rows {
                        for cell in &mut row.cells {
                            register(&mut cell.text);
                            cells += 1;
                        }
                    }
                }
                Block::Break => {}
            }
            ensure!(
                chars <= 1_000_000 && cells <= 50_000 && pictures <= 256,
                BIG
            );
        }
    }
    ensure!(
        letters.len() > 2 || pictures != 0 || chars > 0,
        "沒有可匯入的文字或圖片"
    );
    let alphabet: String = letters.into_iter().collect();
    ensure!(
        alphabet.len() <= 32_768,
        "Office 使用過多不同字元，無法嵌入完整字型"
    );
    Ok(alphabet)
}
