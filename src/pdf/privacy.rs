//! Inspect the active PDF revision on the document worker. The UI receives
//! counts and a revision token only. Never replace the input or its undo stack.
use super::{
    Document, Engine, PdfPage, PdfRenderConfig, PdfSecurityHandlerRevision, organizer_io,
    staged_file, visible_text,
};
use crate::job::Job;
use anyhow::{Context, Result, ensure};
use std::{
    path::PathBuf,
    sync::{Arc, Weak},
};

mod graph;
mod history;
mod layers;
#[cfg(test)]
pub(super) mod verification;

pub(crate) use history::History;

#[derive(Default)]
pub(super) struct State {
    identity: Arc<()>,
    origin: History,
}

impl State {
    pub(super) fn record(&mut self, original: Option<&[u8]>) {
        self.identity = Arc::new(());
        self.origin = original.map(history::probe).unwrap_or_default();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Choices {
    pub properties: bool,
    pub metadata: bool,
    pub attachments: bool,
    pub layers: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Layers {
    pub total: usize,
    pub hidden: usize,
    pub unsupported: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stats {
    pub properties: bool,
    pub metadata: usize,
    pub metadata_issue: Option<&'static str>,
    pub attachments: usize,
    pub attachment_icons: usize,
    pub attachment_issue: Option<&'static str>,
    pub layers: Layers,
    pub history: History,
    pub unreachable: usize,
    pub streams: usize,
}

impl Stats {
    pub(crate) fn available(self) -> Choices {
        Choices {
            properties: self.properties,
            metadata: self.metadata != 0 && self.metadata_issue.is_none(),
            attachments: self.has_attachments() && self.attachment_issue.is_none(),
            layers: self.layers.hidden != 0 && self.layers.unsupported.is_none(),
        }
    }

    pub(crate) fn can_save(self, choices: Choices) -> bool {
        (self.history != History::Single
            || self.unreachable != 0
            || (self.properties && choices.properties)
            || (self.metadata != 0 && choices.metadata)
            || (self.has_attachments() && choices.attachments)
            || (self.layers.hidden != 0 && choices.layers))
            && !(choices.layers && self.layers.unsupported.is_some())
            && !(choices.attachments && self.attachment_issue.is_some())
            && !(choices.metadata && self.metadata_issue.is_some())
    }

    pub(crate) fn has_attachments(self) -> bool {
        self.attachments != 0 || self.attachment_icons != 0 || self.attachment_issue.is_some()
    }
}

#[derive(Clone)]
pub(crate) struct Review {
    identity: Weak<()>,
    revision: u64,
    pub stats: Stats,
}

#[cfg(test)]
impl Review {
    pub(crate) fn synthetic(stats: Stats) -> Self {
        Self {
            identity: Weak::new(),
            revision: 0,
            stats,
        }
    }
}

pub(crate) enum Task {
    Inspect(Job),
    Save {
        review: Box<Review>,
        choices: Choices,
        path: PathBuf,
        job: Job,
    },
}

pub(crate) enum Reply {
    Inspected(Box<Review>),
    Saved {
        path: PathBuf,
        before: Box<Stats>,
        after: Box<Stats>,
    },
}

impl Document<'_> {
    pub(super) fn handle_privacy(&self, engine: &Engine, task: Task) -> Result<Reply> {
        let job = match &task {
            Task::Inspect(job) | Task::Save { job, .. } => job.clone(),
        };
        job.check()?;
        ensure!(
            organizer_io::permitted(self.access)
                && self.protection.is_none()
                && self.pdf.signatures().is_empty()
                && matches!(
                    self.pdf.permissions().security_handler_revision(),
                    Ok(PdfSecurityHandlerRevision::Unprotected)
                ),
            "受保護、已簽署或沒有編輯及複製權限的文件不能清理"
        );
        if let Task::Save { review, path, .. } = &task {
            ensure!(
                review.revision == self.revision
                    && review
                        .identity
                        .ptr_eq(&Arc::downgrade(&self.privacy.identity)),
                "文件已變更，請重新檢查隱私"
            );
            ensure!(
                path.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                    && self.path.as_ref() != Some(path)
                    && !path.try_exists()?,
                "請用新的 PDF 檔名，原檔及現有檔案不能覆寫"
            );
        }
        let source = self.export_source()?;
        // A recovered tab was opened from a draft copy. Its trailer tells us
        // nothing about revisions of the unavailable original.
        let history = if self.path.is_some() {
            self.privacy.origin
        } else {
            History::Unknown
        };
        let (pdf, stats) = graph::inspect(&source, history, &job)?;
        let Task::Save {
            review,
            choices,
            path,
            ..
        } = task
        else {
            return Ok(Reply::Inspected(Box::new(Review {
                identity: Arc::downgrade(&self.privacy.identity),
                revision: self.revision,
                stats,
            })));
        };
        ensure!(review.stats == stats, "檢查結果已變更，請重新檢查隱私");
        ensure!(
            stats.can_save(choices),
            "沒有可清理的項目，或所選項目無法安全移除"
        );
        let bytes = graph::rewrite(pdf, choices, &job)?;
        drop(source);
        let (_, after) = graph::inspect(&bytes, history::probe(&bytes), &job)?;
        ensure!(
            after.history == History::Single
                && after.unreachable == 0
                && (!choices.properties || !after.properties)
                && (!choices.metadata || after.metadata == 0)
                && (!choices.attachments || !after.has_attachments())
                && (!choices.layers || after.layers == Layers::default()),
            "仍找到所選類別或無法確認清理結果，未建立副本"
        );
        self.compare_copy(engine, &bytes, choices, &job)?;
        job.check()?;
        let staged = staged_file(&path, &bytes)?;
        job.check()?;
        staged
            .persist_noclobber(&path)
            .map_err(|error| error.error)
            .context("無法建立副本，請選擇未使用的檔名")?;
        Ok(Reply::Saved {
            path,
            before: Box::new(stats),
            after: Box::new(after),
        })
    }

    fn compare_copy(
        &self,
        engine: &Engine,
        bytes: &[u8],
        choices: Choices,
        job: &Job,
    ) -> Result<()> {
        let copy = engine
            .load_pdf_from_byte_slice(bytes, None)
            .context("無法重新開啟清理後的副本")?;
        ensure!(
            self.pdf.pages().len() == copy.pages().len(),
            "副本頁數不符，已停止"
        );
        for index in self.pdf.pages().as_range() {
            job.start_page(index)?;
            let before = self.pdf.pages().get(index)?;
            let after = copy.pages().get(index)?;
            ensure!(
                before.width() == after.width()
                    && before.height() == after.height()
                    && before.rotation()? == after.rotation()?,
                "第 {} 頁尺寸或方向改變，已停止",
                index + 1
            );
            // Some PDFium builds index hidden OCG text. A layer cleanup may
            // remove these runs. Visible content must still render identically.
            let original = visible_text(&before)?;
            let result = visible_text(&after)?;
            ensure!(
                original == result || (choices.layers && text_only_removed(&original, &result)),
                "第 {} 頁文字改變，已停止",
                index + 1
            );
            let pixels = |page: &PdfPage<'_>| -> Result<Vec<u8>> {
                job.check()?;
                let config = PdfRenderConfig::new()
                    .set_target_width(640)
                    .set_maximum_height(2048)
                    .render_annotations(!choices.attachments)
                    .render_form_data(true);
                Ok(page.render_with_config(&config)?.as_raw_bytes())
            };
            ensure!(
                pixels(&before)? == pixels(&after)?,
                "第 {} 頁畫面改變，可能含有不支援的圖層，未建立副本",
                index + 1
            );
        }
        job.check()
    }
}

fn text_only_removed(before: &str, after: &str) -> bool {
    let mut source = before.chars();
    after
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .all(|ch| source.any(|next| next == ch))
}
