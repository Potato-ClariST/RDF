//! Local, one-way export. We only generate our own OOXML parts and relative
//! relationships. No document actions, formulas, macros or URLs are copied.
use super::*;
use crate::job::Job;
use std::collections::HashSet;

mod layout;
mod package;
mod slides;
mod spreadsheet;
#[cfg(test)]
pub(super) mod verification;
mod word;

pub const MAX_PAGES: usize = 200;
const MAX_BYTES: usize = 96 * 1024 * 1024;
const MAX_GLYPHS: usize = 1_000_000;
const MAX_ITEMS: usize = 40_000;
const MAX_IMAGES: usize = 512;
const MAX_CELL: usize = 32_767;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Format {
    #[default]
    Word,
    Excel,
    PowerPoint,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Word => "docx",
            Self::Excel => "xlsx",
            Self::PowerPoint => "pptx",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Word => "Word",
            Self::Excel => "Excel",
            Self::PowerPoint => "PowerPoint",
        }
    }
    pub fn explanation(self) -> &'static str {
        match self {
            Self::Word => "每頁獨立分節。段落及表格可編輯，文字換行會因字型而異。",
            Self::Excel => "每頁一張工作表。文字存入儲存格，公式與連結僅保留顯示文字。",
            Self::PowerPoint => "每頁一張投影片。文字及表格可編輯，不同尺寸會等比例置中。",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Options {
    pub format: Format,
    pub pages: Vec<i32>,
}

pub enum Task {
    Preview {
        options: Options,
        job: Job,
    },
    Save {
        candidate: Candidate,
        path: PathBuf,
        job: Job,
    },
}

pub enum Reply {
    Preview(Box<Preview>),
    Saved(PathBuf),
}

#[derive(Clone)]
pub struct Candidate {
    tab: TabId,
    revision: u64,
    format: Format,
    bytes: Source,
}

pub struct Preview {
    pub options: Options,
    pub pages: Vec<Page>,
    pub candidate: Candidate,
}

impl Preview {
    pub fn bytes(&self) -> usize {
        self.candidate.bytes.len()
    }
}

pub struct Page {
    pub source: i32,
    pub size: Vec2,
    pub blocks: Vec<Block>,
    pub kind: Kind,
    pub upright: bool,
    pub simplified: bool,
    pub annotated: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Editable,
    Scan,
    Flattened,
    Empty,
}

pub struct Block {
    pub bounds: Rect,
    pub content: Content,
}

pub enum Content {
    Paragraph(Text),
    Table(Table),
    Picture(Picture),
}

pub struct Text {
    pub value: String,
    pub style: Style,
}

#[derive(Clone, Copy)]
pub struct Style {
    pub size: f32,
    pub rgb: [u8; 3],
    pub bold: bool,
}

impl Style {
    fn hex(self) -> String {
        let [r, g, b] = self.rgb;
        format!("{r:02X}{g:02X}{b:02X}")
    }
}

pub struct Picture {
    png: Vec<u8>,
    pub thumbnail: ColorImage,
}

pub struct Table {
    pub rows: Vec<Vec<Text>>,
    pub widths: Vec<f32>,
}

impl Page {
    pub fn pictures(&self) -> impl Iterator<Item = &Picture> {
        self.blocks.iter().filter_map(|b| match &b.content {
            Content::Picture(p) => Some(p),
            _ => None,
        })
    }
    pub fn counts(&self) -> [usize; 3] {
        let mut counts = [0; 3];
        for b in &self.blocks {
            match &b.content {
                Content::Paragraph(_) => counts[0] += 1,
                Content::Table(t) => counts[1] += t.widths.len() * t.rows.len(),
                Content::Picture(_) => counts[2] += 1,
            }
        }
        counts
    }
}

pub fn permitted(access: Access) -> bool {
    access.copy && !access.signed && !access.protected
}

impl Documents<'_> {
    pub(super) fn office_export(&self, task: Task) -> Result<Reply> {
        let (id, doc) = self
            .tabs
            .get(self.active.context("請先開啟 PDF")?)
            .context("找不到目前文件")?;
        ensure!(
            permitted(doc.access)
                && doc.protection.is_none()
                && doc.original.is_none()
                && doc.pdf.signatures().is_empty(),
            "已簽署、受保護或限制複製的 PDF 無法匯出"
        );
        match task {
            Task::Preview { options, job } => {
                let count = options.pages.len();
                ensure!(
                    (1..=MAX_PAGES).contains(&count),
                    "每次可匯出 1 至 {MAX_PAGES} 頁"
                );
                let mut seen = HashSet::new();
                ensure!(
                    options
                        .pages
                        .iter()
                        .all(|&n| (0..doc.pdf.pages().len()).contains(&n) && seen.insert(n)),
                    "請檢查頁碼範圍及重複頁面"
                );
                let mut budget = layout::Budget::default();
                let mut pages = Vec::with_capacity(count);
                for (i, &n) in options.pages.iter().enumerate() {
                    job.start_page(i as i32)?;
                    let page = layout::extract(&doc.pdf, n, &mut budget, &job)
                        .with_context(|| format!("未能準備第 {} 頁", n + 1))?;
                    pages.push(page);
                }
                job.check()?;
                let result = package::write(options.format, &pages, &job)?;
                job.check()?;
                // The dialog needs the thumbnail and editable objects only.
                for page in &mut pages {
                    for block in &mut page.blocks {
                        if let Content::Picture(p) = &mut block.content {
                            p.png = Vec::new();
                        }
                    }
                }
                let candidate = Candidate {
                    tab: *id,
                    revision: doc.revision,
                    format: options.format,
                    bytes: Source::new(result),
                };
                Ok(Reply::Preview(Box::new(Preview {
                    options,
                    pages,
                    candidate,
                })))
            }
            Task::Save {
                candidate,
                path,
                job,
            } => {
                job.check()?;
                ensure!(
                    *id == candidate.tab && doc.revision == candidate.revision,
                    "文件已變更，請重新預覽"
                );
                let extension = candidate.format.extension();
                ensure!(
                    path.extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case(extension)),
                    "請使用 .{extension} 副檔名"
                );
                self.recovery.guard(&path)?;
                doc.draft.guard(&path)?;
                ensure!(
                    self.index_for_path(&path).is_none() && !path.try_exists()?,
                    "請使用新的檔名，現有文件不會被覆寫"
                );
                let temp = staged_file(&path, &candidate.bytes)?;
                job.check()?;
                temp.persist_noclobber(&path)
                    .map_err(|e| e.error)
                    .context("無法以此名稱另存，請選擇新檔名")?;
                Ok(Reply::Saved(path))
            }
        }
    }
}
