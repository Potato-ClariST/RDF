//! Pair two read-only file snapshots. The worker alone owns PDFium handles.
//! Navigation, manual corrections and report generation reuse the reviewed bytes.
use super::{
    ColorImage, Documents, Engine, PdfDocument, PdfSecurityHandlerRevision, PdfiumError,
    PdfiumInternalError, Rect, Render, Source, draw, staged_file, visible_text,
};
use crate::job::Job;
use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

mod align;
mod changes;
mod report;
#[cfg(test)]
pub(super) mod verification;

#[cfg(test)]
pub(crate) fn sample_reply() -> Reply {
    use eframe::egui::Color32;
    let image = ColorImage::filled([190, 256], Color32::WHITE);
    let profiles = std::array::from_fn(|_| {
        (0..3)
            .map(|_| align::Profile::new(String::new(), [190., 256.], 0, &image))
            .collect()
    });
    let input = Arc::new(Inputs {
        paths: [
            "北岸工程第三季度報告原始文件.pdf".into(),
            "北岸工程第三季度報告修訂版.pdf".into(),
        ],
        bytes: std::array::from_fn(|_| Source::new(Vec::new())),
        profiles,
    });
    let rows = (0..3)
        .map(|i| Row {
            link: Link {
                id: PairId {
                    old: Some(i),
                    new: Some(i),
                },
                moved: false,
                confidence: if i == 1 {
                    Confidence::Exact
                } else {
                    Confidence::Review
                },
            },
            diff: Difference {
                text: i != 1,
                excerpt: ["原來金額 [240]".into(), "修訂金額 [245]".into()],
                ..Default::default()
            },
        })
        .collect();
    Reply::View {
        doc: Arc::new(Comparison { input, rows }),
        index: 0,
        images: Box::new([Some(image.clone()), Some(image)]),
    }
}

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_PAGES: usize = 200;
const VIEW_WIDTH: i32 = 896;
const TOO_LARGE: &str = "每份 PDF 最多 64 MiB、200 頁及 200 萬個文字字元";
const RESTRICTED: &str = "這份 PDF 受保護或限制複製，請另選可比較的副本。";
const SIGNED: &str = "這份 PDF 含有簽章，請另選未簽署的副本。";
const LOCKED: &str = "這份 PDF 需要密碼，請另選未加密的副本。";
const UNREADABLE: &str = "無法讀取 PDF，請確認檔案完整並可開啟。";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PairId {
    pub old: Option<usize>,
    pub new: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Confidence {
    Exact,
    Likely,
    Review,
    Repeated,
    Unpaired,
    Manual,
}

impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Self::Exact => "相符",
            Self::Likely => "高相似度",
            Self::Review => "配對未確定",
            Self::Repeated => "重複頁",
            Self::Unpaired => "未配對",
            Self::Manual => "手動配對",
        }
    }
    pub fn uncertain(self) -> bool {
        matches!(self, Self::Review | Self::Repeated | Self::Manual)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Link {
    pub id: PairId,
    pub confidence: Confidence,
    pub moved: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Difference {
    pub areas: [Vec<Rect>; 2],
    pub excerpt: [String; 2],
    pub text: bool,
    pub image: bool,
    pub geometry: bool,
}

#[derive(Clone)]
pub(crate) struct Row {
    pub link: Link,
    pub diff: Difference,
}
impl Row {
    pub fn changed(&self) -> bool {
        self.diff.text || self.diff.image || self.diff.geometry
    }
    pub fn unchanged(&self) -> bool {
        self.link.id.old.is_some()
            && self.link.id.new.is_some()
            && !self.link.moved
            && !self.changed()
    }
    pub fn interesting(&self) -> bool {
        !self.unchanged() || self.link.confidence.uncertain()
    }
    pub fn label(&self) -> String {
        if self.link.id.old.is_none() {
            return "新增".into();
        }
        if self.link.id.new.is_none() {
            return "刪除".into();
        }
        let mut tags = Vec::new();
        if self.link.moved {
            tags.push("移動");
        }
        if self.diff.text {
            tags.push("文字");
        }
        if self.diff.geometry {
            tags.push("尺寸或方向");
        }
        if self.diff.image && !self.diff.text && !self.diff.geometry {
            tags.push("畫面");
        }
        if tags.is_empty() {
            "相同".into()
        } else {
            tags.join("、")
        }
    }
}

#[derive(Default, Debug)]
pub(crate) struct Stats {
    pub inserted: usize,
    pub removed: usize,
    pub moved: usize,
    pub changed: usize,
    pub equal: usize,
    pub pending: usize,
}

struct Inputs {
    bytes: [Source; 2],
    profiles: [Vec<align::Profile>; 2],
    paths: [PathBuf; 2],
}

pub(crate) struct Comparison {
    input: Arc<Inputs>,
    pub rows: Vec<Row>,
}

impl Comparison {
    pub fn pages(&self, side: usize) -> usize {
        self.input.profiles[side].len()
    }
    pub fn path(&self, side: usize) -> &Path {
        &self.input.paths[side]
    }
    pub fn stats(&self, verified: &HashSet<PairId>) -> Stats {
        let mut stats = Stats::default();
        for row in &self.rows {
            let id = row.link.id;
            stats.inserted += usize::from(id.old.is_none());
            stats.removed += usize::from(id.new.is_none());
            stats.moved += usize::from(row.link.moved);
            stats.changed += usize::from(row.changed());
            stats.equal += usize::from(row.unchanged());
            stats.pending +=
                usize::from(row.link.confidence.uncertain() && !verified.contains(&id));
        }
        stats
    }
}

pub(crate) enum Task {
    Start {
        paths: [PathBuf; 2],
        job: Job,
    },
    Show {
        doc: Arc<Comparison>,
        index: usize,
        job: Job,
    },
    Remap {
        doc: Arc<Comparison>,
        old: usize,
        new: Option<usize>,
        job: Job,
    },
    Save {
        doc: Arc<Comparison>,
        verified: HashSet<PairId>,
        path: PathBuf,
        job: Job,
    },
}

pub(crate) enum Reply {
    View {
        doc: Arc<Comparison>,
        index: usize,
        images: Box<[Option<ColorImage>; 2]>,
    },
    Saved(PathBuf),
}

fn source(path: &Path, job: &Job) -> Result<Source> {
    job.check()?;
    ensure!(
        path.extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("pdf")),
        "請選擇兩份 PDF 檔案"
    );
    let mut file = File::open(path).map_err(|_| anyhow::anyhow!(UNREADABLE))?;
    let meta = file.metadata().map_err(|_| anyhow::anyhow!(UNREADABLE))?;
    ensure!(meta.is_file() && meta.len() <= MAX_BYTES as u64, TOO_LARGE);
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    let mut block = [0; 32 * 1024];
    loop {
        job.check()?;
        let len = file
            .read(&mut block)
            .map_err(|_| anyhow::anyhow!(UNREADABLE))?;
        if len == 0 {
            break;
        }
        ensure!(bytes.len() + len <= MAX_BYTES, TOO_LARGE);
        bytes.extend_from_slice(&block[..len]);
    }
    Ok(Source::new(bytes))
}

fn open<'a>(engine: &'a Engine, source: &Source) -> Result<PdfDocument<'a>> {
    let pdf = source.open(engine, None).map_err(|e| {
        if matches!(
            e.downcast_ref::<PdfiumError>(),
            Some(PdfiumError::PdfiumLibraryInternalError(
                PdfiumInternalError::PasswordError
            ))
        ) {
            anyhow::anyhow!(LOCKED)
        } else {
            anyhow::anyhow!(UNREADABLE)
        }
    })?;
    ensure!(
        matches!(
            pdf.permissions().security_handler_revision(),
            Ok(PdfSecurityHandlerRevision::Unprotected)
        ),
        RESTRICTED
    );
    ensure!(pdf.signatures().is_empty(), SIGNED);
    ensure!(
        !pdf.pages().is_empty() && pdf.pages().len() as usize <= MAX_PAGES,
        TOO_LARGE
    );
    Ok(pdf)
}

fn profiles(pdf: &PdfDocument<'_>, offset: i32, job: &Job) -> Result<Vec<align::Profile>> {
    let mut total = 0;
    let mut result = Vec::new();
    for index in pdf.pages().as_range() {
        job.start_page(offset + index)?;
        let page = pdf.pages().get(index)?;
        let count = page.text()?.chars().len();
        ensure!(count <= 100_000, "單頁文字超過十萬字，無法完整比較");
        total += count;
        ensure!(total <= 2_000_000, TOO_LARGE);
        let text = visible_text(&page)?
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let thumb = super::render_page(&page, 224)?;
        let size = [page.width().value, page.height().value];
        result.push(align::Profile::new(
            text,
            size,
            page.rotation()? as u8,
            &thumb,
        ));
    }
    Ok(result)
}

fn images(
    pdf: &[PdfDocument<'_>; 2],
    id: PairId,
    width: i32,
    job: &Job,
) -> Result<[Option<ColorImage>; 2]> {
    let render = |side: usize, page: Option<usize>| -> Result<Option<ColorImage>> {
        job.check()?;
        page.map(|page| {
            draw(
                &pdf[side],
                Render {
                    page: page as i32,
                    width,
                },
            )
        })
        .transpose()
    };
    Ok([render(0, id.old)?, render(1, id.new)?])
}

fn rows(
    input: &Inputs,
    pdf: &[PdfDocument<'_>; 2],
    links: Vec<Link>,
    previous: Option<&Comparison>,
    job: &Job,
) -> Result<Vec<Row>> {
    let cached: HashMap<_, _> = previous
        .into_iter()
        .flat_map(|d| &d.rows)
        .map(|r| (r.link.id, &r.diff))
        .collect();
    let mut rows = Vec::new();
    for (index, mut link) in links.into_iter().enumerate() {
        job.start_page(index as i32)?;
        let id = link.id;
        let diff = if let Some(cached) = cached.get(&id) {
            (*cached).clone()
        } else if let (Some(i), Some(j)) = (id.old, id.new) {
            let pair = images(pdf, id, VIEW_WIDTH, job)?;
            let mut diff = changes::difference(
                &input.profiles[0][i],
                &input.profiles[1][j],
                pair[0].as_ref().unwrap(),
                pair[1].as_ref().unwrap(),
                job,
            )?;
            // An invisible OCR correction can change searchable text while
            // leaving every rendered pixel identical.
            if diff.text && !diff.image {
                diff.areas = changes::text_areas(
                    pdf,
                    [i, j],
                    [&input.profiles[0][i].text, &input.profiles[1][j].text],
                    job,
                )?;
            }
            diff
        } else {
            Difference::default()
        };
        if link.confidence == Confidence::Exact && (diff.text || diff.image || diff.geometry) {
            link.confidence = Confidence::Likely;
        }
        rows.push(Row { link, diff });
    }
    Ok(rows)
}

fn start(engine: &Engine, paths: [PathBuf; 2], job: &Job) -> Result<Reply> {
    let bytes = [
        source(&paths[0], job).context("原檔")?,
        source(&paths[1], job).context("新檔")?,
    ];
    let pdf = [
        open(engine, &bytes[0]).context("原檔")?,
        open(engine, &bytes[1]).context("新檔")?,
    ];
    let profiles = [
        profiles(&pdf[0], 0, job).context("原檔")?,
        profiles(&pdf[1], pdf[0].pages().len(), job).context("新檔")?,
    ];
    let links = align::match_pages(&profiles[0], &profiles[1], job)?;
    let input = Arc::new(Inputs {
        bytes,
        profiles,
        paths,
    });
    let rows = rows(&input, &pdf, links, None, job)?;
    let index = rows
        .iter()
        .position(|row| !row.unchanged())
        .or_else(|| rows.iter().position(Row::interesting))
        .unwrap_or(0);
    show(Arc::new(Comparison { input, rows }), index, &pdf, job)
}

fn show(
    doc: Arc<Comparison>,
    index: usize,
    pdf: &[PdfDocument<'_>; 2],
    job: &Job,
) -> Result<Reply> {
    let id = doc.rows.get(index).context("找不到此比較項目")?.link.id;
    let images = Box::new(images(pdf, id, VIEW_WIDTH, job)?);
    job.check()?;
    Ok(Reply::View { doc, index, images })
}

fn reopen<'a>(engine: &'a Engine, document: &Comparison) -> Result<[PdfDocument<'a>; 2]> {
    Ok([
        open(engine, &document.input.bytes[0])?,
        open(engine, &document.input.bytes[1])?,
    ])
}

impl Documents<'_> {
    pub(super) fn compare(&self, engine: &Engine, task: Task) -> Result<Reply> {
        match task {
            Task::Start { paths, job } => {
                job.check()?;
                for path in &paths {
                    self.recovery.guard(path)?;
                    for (_, tab) in &self.tabs {
                        tab.draft.guard(path)?;
                    }
                }
                start(engine, paths, &job)
            }
            Task::Show { doc, index, job } => {
                job.check()?;
                let pdf = reopen(engine, &doc)?;
                show(doc, index, &pdf, &job)
            }
            Task::Remap { doc, old, new, job } => {
                job.check()?;
                let links = align::remap(doc.rows.iter().map(|row| row.link).collect(), old, new)?;
                let pdf = reopen(engine, &doc)?;
                let rows = rows(&doc.input, &pdf, links, Some(&doc), &job)?;
                let index = rows
                    .iter()
                    .position(|row| row.link.id.old == Some(old))
                    .context("找不到已更改的配對")?;
                let input = Arc::clone(&doc.input);
                show(Arc::new(Comparison { input, rows }), index, &pdf, &job)
            }
            Task::Save {
                doc,
                verified,
                path,
                job,
            } => {
                job.check()?;
                self.recovery.guard(&path)?;
                for (_, tab) in &self.tabs {
                    tab.draft.guard(&path)?;
                }
                ensure!(
                    path.extension()
                        .is_some_and(|v| v.eq_ignore_ascii_case("pdf"))
                        && self.index_for_path(&path).is_none()
                        && !doc.input.paths.contains(&path)
                        && !path.try_exists()?,
                    "請為比較報告指定新的 PDF 檔名，無法覆寫原檔或現有檔案"
                );
                let pdf = reopen(engine, &doc)?;
                let bytes = report::create(engine, &doc, &pdf, &verified, &job)?;
                job.check()?;
                let file = staged_file(&path, &bytes)?;
                job.check()?;
                file.persist_noclobber(&path)
                    .map_err(|e| e.error)
                    .context("無法寫入報告，請選擇新的檔名")?;
                Ok(Reply::Saved(path))
            }
        }
    }
}
