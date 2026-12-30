//! Replace selected image streams in the current revision. Keep a verified
//! candidate in memory until the user chooses a new name for this exact copy.
use super::*;
use crate::job::Job;
use lopdf::{Document as File, Object, ObjectId};

mod images;
mod placements;
mod preview;
#[cfg(test)]
pub(super) mod verification;

pub const MIN_DPI: u16 = 72;
pub const MAX_DPI: u16 = 600;
pub const MIN_QUALITY: u8 = 40;
pub const MAX_QUALITY: u8 = 95;
const MAX_SOURCE: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub dpi: u16,
    pub quality: u8,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            dpi: 150,
            quality: 82,
        }
    }
}

pub enum Task {
    Preview {
        options: Options,
        page: i32,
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
    data: Source,
}

#[cfg(test)]
impl Candidate {
    pub(crate) fn for_dialog_test() -> Self {
        Self {
            tab: 1,
            revision: 1,
            data: Source::new(Vec::new()),
        }
    }
}

pub struct Preview {
    pub options: Options,
    pub before: usize,
    pub after: usize,
    pub changed: usize,
    pub skipped: Skipped,
    pub sample: Option<Sample>,
    pub candidate: Option<Candidate>,
}

pub struct Sample {
    pub page: i32,
    pub original: [u32; 2],
    pub reduced: [u32; 2],
    pub parts: Vec<Detail>,
}

pub struct Detail {
    pub name: &'static str,
    pub before: ColorImage,
    pub after: ColorImage,
}

#[derive(Default)]
pub struct Skipped {
    pub shared: usize,
    pub masks: usize,
    pub unsupported: usize,
    pub small: usize,
    pub larger: usize,
}

impl Skipped {
    pub fn total(&self) -> usize {
        self.shared + self.masks + self.unsupported + self.small + self.larger
    }
}

pub fn permitted(access: Access) -> bool {
    access.edit && access.copy && !access.protected && !access.signed
}

impl Documents<'_> {
    pub(super) fn optimize_task(&self, engine: &Engine, task: Task) -> Result<Reply> {
        let (tab, doc) = self
            .tabs
            .get(self.active.context("請先開啟 PDF")?)
            .context("找不到文件")?;
        ensure!(
            permitted(doc.access)
                && doc.protection.is_none()
                && doc.original.is_none()
                && doc.pdf.signatures().is_empty(),
            "已簽署、受保護或限制編輯與複製的文件無法最佳化"
        );
        match task {
            Task::Preview { options, page, job } => {
                let preview = prepare(engine, *tab, doc, options, page, &job)?;
                job.check()?;
                Ok(Reply::Preview(Box::new(preview)))
            }
            Task::Save {
                candidate,
                path,
                job,
            } => {
                job.check()?;
                ensure!(
                    *tab == candidate.tab && doc.revision == candidate.revision,
                    "文件已變更，請重新預覽"
                );
                ensure!(
                    path.extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("pdf")),
                    "請使用 .pdf 副檔名"
                );
                self.recovery.guard(&path)?;
                doc.draft.guard(&path)?;
                ensure!(
                    self.index_for_path(&path).is_none() && !path.try_exists()?,
                    "請選擇新檔名，以保留原始文件"
                );
                let temp = staged_file(&path, &candidate.data)?;
                job.check()?;
                temp.persist_noclobber(&path)
                    .map_err(|e| e.error)
                    .context("請為副本選擇新的檔名")?;
                Ok(Reply::Saved(path))
            }
        }
    }
}

fn prepare(
    engine: &Engine,
    tab: TabId,
    doc: &Document<'_>,
    options: Options,
    preferred: i32,
    job: &Job,
) -> Result<Preview> {
    job.check()?;
    ensure!(
        (MIN_DPI..=MAX_DPI).contains(&options.dpi)
            && (MIN_QUALITY..=MAX_QUALITY).contains(&options.quality),
        "請使用有效的解析度與 JPEG 品質"
    );
    let source = doc.export_source()?;
    ensure!(source.len() <= MAX_SOURCE, "最佳化支援 256 MiB 以內的文件");
    let mut pdf = File::load_mem(&source).context("無法分析 PDF 圖片結構")?;
    job.check()?;
    ensure!(
        !pdf.is_encrypted() && !pdf.trailer.has(b"Encrypt"),
        "無法最佳化受保護的文件"
    );
    ensure!(
        pdf.get_pages().len() == doc.pdf.pages().len() as usize,
        "無法確認所有頁面，已停止最佳化"
    );
    let mut result = Preview {
        options,
        before: source.len(),
        after: source.len(),
        changed: 0,
        skipped: Skipped::default(),
        sample: None,
        candidate: None,
    };
    let items = placements::collect(&pdf, job, &mut result.skipped)?;
    let count = doc.pdf.pages().len();
    let mut changes = Vec::new();
    for item in items {
        job.start_page(count + item.page)?;
        let stream = pdf.get_object_mut(item.id)?.as_stream_mut()?;
        if let Some(change) = images::shrink(stream, &item, options, &mut result.skipped, job)? {
            changes.push(change);
        }
    }
    result.changed = changes.len();
    job.check()?;
    if result.changed == 0 {
        return Ok(result);
    }
    let mut output = Vec::new();
    pdf.save_to(&mut output).context("無法產生最佳化副本")?;
    drop(pdf);
    job.check()?;
    result.after = output.len();
    if output.len() >= result.before {
        return Ok(result);
    }
    let data = Source::new(output);
    let reopened = data.open(engine, None).context("無法重開最佳化副本")?;
    validate(&doc.pdf, &reopened, job)?;
    result.sample = Some(preview::compare(
        engine, &doc.pdf, &reopened, &changes, preferred, job,
    )?);
    result.candidate = Some(Candidate {
        tab,
        revision: doc.revision,
        data,
    });
    Ok(result)
}

fn validate(original: &PdfDocument<'_>, reopened: &PdfDocument<'_>, job: &Job) -> Result<()> {
    let total = original.pages().len();
    ensure!(
        reopened.pages().len() == total,
        "輸出頁數不符，已停止最佳化"
    );
    for n in original.pages().as_range() {
        job.start_page(2 * total + n)?;
        let a = original.pages().get(n)?;
        let b = reopened.pages().get(n)?;
        ensure!(
            a.width() == b.width()
                && a.height() == b.height()
                && a.rotation()? == b.rotation()?
                && a.annotations().len() == b.annotations().len()
                && visible_text(&a)? == visible_text(&b)?,
            "第 {} 頁的尺寸、旋轉、註解或文字有變，已停止最佳化",
            n + 1
        );
    }
    job.check()
}
