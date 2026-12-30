//! A merge must write exactly the bytes the user previewed. A source added
//! from a tab includes its current unsaved edits. Other sources are read once.
use super::*;
use crate::job::Job;
use std::ops::Range;
#[cfg(test)]
pub(super) mod verification;

pub const MAX_SOURCES: usize = 64;
const MAX_BYTES: usize = HISTORY_BYTES * 2;

#[derive(Clone)]
pub struct Input {
    bytes: Source,
    pub path: PathBuf,
    pub pages: usize,
}

impl Input {
    pub fn len(&self) -> usize {
        self.bytes.len()
    }
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.bytes.0, &other.bytes.0)
    }
}

pub struct Piece {
    pub source: Option<Input>,
    pub ranges: Vec<Range<usize>>,
}

pub struct Output {
    pub filename: String,
    pub range: Range<usize>,
}

pub enum Task {
    Add {
        paths: Vec<PathBuf>,
        existing: usize,
        job: Job,
    },
    Thumbnail {
        id: usize,
        source: Input,
        key: Render,
    },
    Merge {
        pieces: Vec<Piece>,
        path: PathBuf,
        job: Job,
    },
    Split {
        outputs: Vec<Output>,
        path: PathBuf,
        job: Job,
    },
}

pub enum Reply {
    Added(Vec<Input>),
    Preview {
        id: usize,
        source: Input,
        page: i32,
        image: Result<ColorImage>,
    },
    Finished {
        path: PathBuf,
        count: usize,
        first_part: Option<PathBuf>,
    },
}

pub fn permitted(access: Access) -> bool {
    access.edit && access.copy && !access.signed && !access.protected
}

fn check_bytes(bytes: usize) -> Result<()> {
    ensure!(
        bytes <= MAX_BYTES,
        "合併來源合計超過 256 MiB，請移除部分檔案"
    );
    Ok(())
}

impl<'a> Documents<'a> {
    fn source_for_merge(&self, engine: &'a Engine, path: PathBuf) -> Result<Input> {
        self.recovery.guard(&path)?;
        let temp;
        let doc = if let Some(index) = self.index_for_path(&path) {
            &self.tabs[index].1
        } else {
            ensure!(
                path.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("pdf")),
                "請選擇 PDF 檔案"
            );
            let meta = path.metadata().context("找不到檔案")?;
            ensure!(
                meta.is_file() && meta.len() <= HISTORY_BYTES as u64,
                "請選擇不超過 128 MiB 的 PDF"
            );
            temp = open_with_password(engine, path.clone(), None)
                .context("無法讀取檔案，請先確認 PDF 完整且未受保護")?;
            &temp
        };
        ensure!(permitted(doc.access), "已簽署或受限制的文件不能合併");
        Ok(Input {
            path,
            bytes: doc.snapshot()?.bytes,
            pages: doc.pdf.pages().len() as usize,
        })
    }

    pub(super) fn organize_task(&self, engine: &'a Engine, task: Task) -> Result<Reply> {
        if let Task::Thumbnail { id, source, key } = task {
            let image = source
                .bytes
                .open(engine, None)
                .and_then(|pdf| draw(&pdf, key));
            return Ok(Reply::Preview {
                id,
                source,
                page: key.page,
                image,
            });
        }
        let doc = &self.tabs[self.active.context("請先開啟 PDF")?].1;
        ensure!(permitted(doc.access), "已簽署或受限制的文件不能合併或分割");
        let destination = |path: &Path| -> Result<()> {
            self.recovery.guard(path)?;
            doc.draft.guard(path)?;
            ensure!(
                self.index_for_path(path).is_none(),
                "請選擇其他檔名，避免覆寫已開啟的文件"
            );
            ensure!(!path.try_exists()?, "名稱已使用，請另選輸出位置");
            Ok(())
        };
        match task {
            Task::Thumbnail { .. } => unreachable!(),
            Task::Add {
                paths,
                existing,
                job,
            } => {
                ensure!(
                    !paths.is_empty() && paths.len() <= MAX_SOURCES,
                    "一次最多可選 64 份 PDF"
                );
                let mut files = Vec::with_capacity(paths.len());
                let mut total = existing;
                for (i, path) in paths.into_iter().enumerate() {
                    job.start_page(i as i32)?;
                    let name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    let input = self
                        .source_for_merge(engine, path)
                        .with_context(|| format!("無法加入 {name}"))?;
                    total = total.saturating_add(input.len());
                    check_bytes(total)?;
                    files.push(input);
                }
                job.check()?;
                Ok(Reply::Added(files))
            }
            Task::Merge { pieces, path, job } => {
                ensure!(
                    (2..=MAX_SOURCES).contains(&pieces.len()),
                    "請加入 2 至 64 份 PDF"
                );
                ensure!(
                    path.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("pdf")),
                    "請使用 .pdf 副檔名"
                );
                destination(&path)?;
                job.check()?;
                let current = pieces
                    .iter()
                    .any(|p| p.source.is_none())
                    .then(|| doc.snapshot())
                    .transpose()?;
                let mut total = 0usize;
                let mut count = 0usize;
                let mut inputs = Vec::with_capacity(pieces.len());
                for (i, piece) in pieces.iter().enumerate() {
                    job.start_page(i as i32)?;
                    let (source, n) = match &piece.source {
                        Some(input) => {
                            ensure!(path != input.path, "請選擇其他檔名，保留來源 PDF");
                            (&input.bytes, input.pages)
                        }
                        None => (
                            &current.as_ref().context("找不到目前文件")?.bytes,
                            doc.pdf.pages().len() as usize,
                        ),
                    };
                    total = total.saturating_add(source.len());
                    check_bytes(total)?;
                    for range in &piece.ranges {
                        ensure!(!range.is_empty() && range.end <= n, "請檢查合併頁碼");
                        count = count.checked_add(range.len()).context("頁數太多")?;
                    }
                    inputs.push((source.as_ref(), piece.ranges.as_slice()));
                }
                let bytes = parts::merge(&inputs)?;
                write_piece(engine, &bytes, count, &job, &path)?;
                Ok(Reply::Finished {
                    path,
                    count,
                    first_part: None,
                })
            }
            Task::Split { outputs, path, job } => {
                destination(&path)?;
                job.check()?;
                ensure!(!outputs.is_empty(), "請先指定要匯出的頁面");
                let count = outputs.len();
                let source = parts::Split::new(&doc.snapshot()?.bytes)?;
                let parent = path.parent().context("請選擇輸出資料夾")?;
                let stage = tempfile::Builder::new()
                    .prefix(".rdf-split-")
                    .tempdir_in(parent)
                    .context("不能在此位置建立資料夾")?;
                for (i, output) in outputs.iter().enumerate() {
                    job.start_page(i as i32)?;
                    let r = &output.range;
                    ensure!(
                        !r.is_empty() && r.end <= doc.pdf.pages().len() as usize,
                        "請檢查分割頁碼"
                    );
                    let name = Path::new(&output.filename);
                    ensure!(
                        name.file_name() == Some(name.as_os_str())
                            && name
                                .extension()
                                .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
                            && !output.filename.contains(['/', '\\', ':']),
                        "請檢查輸出檔名"
                    );
                    let bytes = source.extract(r.clone())?;
                    write_piece(engine, &bytes, r.len(), &job, &stage.path().join(name))?;
                }
                job.check()?;
                destination(&path)?;
                std::fs::rename(stage.path(), &path).context("無法建立輸出資料夾，請選擇新位置")?;
                let _ = stage.keep();
                let first_part = Some(path.join(&outputs[0].filename));
                Ok(Reply::Finished {
                    path,
                    count,
                    first_part,
                })
            }
        }
    }
}

impl Document<'_> {
    /// Include in-memory edits and newly created PDFs. Quick exports do not
    /// create undo history, so they do not need an extra history-sized copy.
    pub(super) fn export_source(&self) -> Result<Source> {
        match &self.source {
            Some(source) => Ok(source.clone()),
            None => Ok(Source::new(
                self.pdf.save_to_bytes().context("無法讀取目前文件")?,
            )),
        }
    }
}

pub(super) fn write_piece(
    engine: &Engine,
    bytes: &[u8],
    pages: usize,
    job: &Job,
    path: &Path,
) -> Result<()> {
    validate_output(engine, bytes, pages, job)?;
    write_new_file(path, bytes)
}

fn validate_output(engine: &Engine, bytes: &[u8], pages: usize, job: &Job) -> Result<()> {
    job.check()?;
    let result = engine
        .load_pdf_from_byte_slice(bytes, None)
        .context("無法重新開啟整理後的 PDF")?;
    ensure!(result.pages().len() as usize == pages, "輸出頁數與預覽不符");
    for page in result.pages().as_range() {
        job.check()?;
        let _ = result.pages().get(page).context("無法重開輸出頁面")?;
    }
    job.check()
}
