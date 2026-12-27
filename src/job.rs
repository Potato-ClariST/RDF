use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicI32, Ordering},
};

use anyhow::Result;

#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("已取消，文件未變更")
    }
}

impl std::error::Error for Cancelled {}

/// One cancellable document operation. Only the PDF worker touches the document.
#[derive(Clone, Default)]
pub struct Job(Arc<Progress>);

#[derive(Default)]
struct Progress {
    page: AtomicI32,
    cancelled: AtomicBool,
}

impl Job {
    pub fn page(&self) -> i32 {
        self.0.page.load(Ordering::Relaxed)
    }

    pub fn start_page(&self, page: i32) -> Result<()> {
        self.check()?;
        self.0.page.store(page + 1, Ordering::Relaxed);
        Ok(())
    }

    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Relaxed)
    }

    pub fn check(&self) -> Result<()> {
        if self.cancelled() {
            return Err(Cancelled.into());
        }
        Ok(())
    }
}
