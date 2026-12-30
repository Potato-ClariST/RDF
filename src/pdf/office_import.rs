//! In-memory conversion of selected, static Office Open XML content. PDFium
//! stays on the document worker. Preview and publication share identical bytes.
use super::{ColorImage, Documents, Engine, Render, Source, draw, staged_file, visible_text};
use crate::job::Job;
use anyhow::{Context, Result, ensure};
use package::{Kind, Package};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
};

mod images;
mod layout;
mod model;
mod package;
mod sheet;
mod slides;
#[cfg(test)]
pub(super) mod verification;
mod word;
mod xml;

type Notes = BTreeSet<&'static str>;

pub(crate) fn supported(path: &Path) -> bool {
    Kind::from_path(path).is_ok()
}

pub(crate) struct Converted {
    pub source: PathBuf,
    pub pages: i32,
    pub notes: Vec<&'static str>,
    bytes: Source,
}

#[cfg(test)]
impl Converted {
    pub(crate) fn sample() -> Self {
        Self {
            source: PathBuf::from("Synthetic 文字及圖片.xlsx"),
            pages: 2,
            notes: vec!["只匯入 PNG 或 JPEG 圖片，已略過其他圖片格式。"; 8],
            bytes: Source::new(Vec::new()),
        }
    }
}

pub(crate) enum Task {
    Convert {
        path: PathBuf,
        job: Job,
    },
    Preview {
        doc: Arc<Converted>,
        page: i32,
        job: Job,
    },
    Save {
        doc: Arc<Converted>,
        path: PathBuf,
        job: Job,
    },
}

pub(crate) enum Reply {
    Preview {
        doc: Arc<Converted>,
        page: i32,
        image: ColorImage,
    },
    Saved(PathBuf),
}

fn preview(engine: &Engine, doc: Arc<Converted>, page: i32, job: &Job) -> Result<Reply> {
    job.check()?;
    ensure!((0..doc.pages).contains(&page), "預覽頁碼超出範圍");
    let pdf = doc.bytes.open(engine, None)?;
    let image = draw(&pdf, Render { page, width: 896 })?;
    job.check()?;
    Ok(Reply::Preview { doc, page, image })
}

fn convert(engine: &Engine, path: PathBuf, job: &Job) -> Result<Reply> {
    let mut notes = Notes::new();
    let pkg = Package::open(&path, job, &mut notes)?;
    let mut sections = match pkg.kind {
        Kind::Word => word::read(&pkg, &mut notes)?,
        Kind::Sheet => sheet::read(&pkg, &mut notes)?,
        Kind::Slides => slides::read(&pkg, &mut notes)?,
    };
    job.check()?;
    let alphabet = model::validate(&mut sections)?;
    let (bytes, searchable) = layout::render(&pkg, &sections, &alphabet, &mut notes)?;
    drop(sections);
    drop(pkg);
    job.check()?;
    let bytes = Source::new(bytes);
    let pages = {
        let pdf = bytes
            .open(engine, None)
            .context("無法重新開啟轉換後的 PDF")?;
        ensure!(
            pdf.pages().len() as usize == searchable.len() && !searchable.is_empty(),
            "轉換後 PDF 頁數不符"
        );
        for (page, &has_text) in searchable.iter().enumerate() {
            let page = page as i32;
            job.start_page(page)?;
            let sheet = pdf.pages().get(page)?;
            ensure!(
                !has_text || !visible_text(&sheet)?.trim().is_empty(),
                "第 {} 頁文字無法讀回，已停止轉換",
                page + 1
            );
            drop(sheet);
            draw(&pdf, Render { page, width: 176 })?;
        }
        pdf.pages().len()
    };
    let doc = Arc::new(Converted {
        source: path,
        pages,
        notes: notes.into_iter().collect(),
        bytes,
    });
    preview(engine, doc, 0, job)
}

fn save(doc: &Converted, path: &Path, job: &Job) -> Result<Reply> {
    job.check()?;
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
            && path != doc.source
            && !path.try_exists()?,
        "請使用新的 PDF 檔名，無法覆寫現有檔案"
    );
    let staged = staged_file(path, &doc.bytes)?;
    job.check()?;
    staged
        .persist_noclobber(path)
        .map_err(|e| e.error)
        .context("建立 PDF 副本失敗，請選擇新的檔名")?;
    Ok(Reply::Saved(path.to_owned()))
}

impl Documents<'_> {
    pub(super) fn office_import(&self, engine: &Engine, task: Task) -> Result<Reply> {
        match task {
            Task::Convert { path, job } => convert(engine, path, &job),
            Task::Preview { doc, page, job } => preview(engine, doc, page, &job),
            Task::Save { doc, path, job } => {
                self.recovery.guard(&path)?;
                ensure!(self.index_for_path(&path).is_none(), "請勿覆寫已開啟的文件");
                for (_, doc) in &self.tabs {
                    doc.draft.guard(&path)?;
                }
                save(&doc, &path, &job)
            }
        }
    }
}
