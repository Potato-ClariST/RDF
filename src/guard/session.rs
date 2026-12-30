//! The regular PDF worker never receives a restricted document or path. A
//! background supervisor owns one renderer and watches the blocking pipe I/O.
use super::{
    platform::{Child, Deployment, open_local},
    protocol::{Client, MAX_DOCUMENT, Raster, View},
};
use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const TIMEOUT: Duration = Duration::from_secs(25);
const CHECK: Duration = Duration::from_millis(60);

pub(crate) enum Update {
    Opened(u32),
    Image(View, Raster),
    Ended(Result<()>),
}

struct Bridge {
    stop: Arc<AtomicBool>,
    views: Receiver<View>,
    updates: Sender<Update>,
}

impl Bridge {
    fn cancelled(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn exchange(
        self,
        input: impl Read,
        output: impl Write,
        bytes: Zeroizing<Vec<u8>>,
        activity: Sender<bool>,
    ) -> Result<()> {
        if self.cancelled() {
            return Ok(());
        }
        let mut client = Client::open(input, output, &bytes).context("隔離程序未能開啟文件")?;
        drop(bytes);
        let _ = activity.send(false);
        self.updates
            .send(Update::Opened(client.count()))
            .map_err(|_| anyhow::anyhow!("已關閉閱覽視窗"))?;
        while !self.cancelled() {
            match self.views.recv_timeout(CHECK) {
                Ok(view) => {
                    let _ = activity.send(true);
                    let image = client.render(view)?;
                    let _ = activity.send(false);
                    if self.updates.send(Update::Image(view, image)).is_err() {
                        break;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        client.close()
    }
}

pub(crate) struct Session {
    requests: Option<SyncSender<View>>,
    updates: Receiver<Update>,
    stop: Arc<AtomicBool>,
    supervisor: Option<JoinHandle<Result<()>>>,
}

impl Session {
    pub(crate) fn start(path: PathBuf) -> Result<Self> {
        let (mut session, bridge) = Self::channels();
        session.supervisor = Some(
            thread::Builder::new()
                .name("RDF restricted session".into())
                .spawn(move || {
                    let program = std::env::current_exe()?.with_file_name("rdf-guard.exe");
                    let library = program.with_file_name("pdfium.dll");
                    run(&path, &program, &library, &std::env::temp_dir(), bridge)
                })?,
        );
        Ok(session)
    }

    fn channels() -> (Self, Bridge) {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, views) = mpsc::sync_channel(1);
        let (updates, rx) = mpsc::channel();
        (
            Self {
                requests: Some(tx),
                updates: rx,
                stop: stop.clone(),
                supervisor: None,
            },
            Bridge {
                stop,
                views,
                updates,
            },
        )
    }

    #[cfg(test)]
    pub(crate) fn fake() -> (Self, Receiver<View>, Sender<Update>) {
        let (session, bridge) = Self::channels();
        (session, bridge.views, bridge.updates)
    }

    pub(crate) fn request(&self, view: View) -> bool {
        self.requests
            .as_ref()
            .is_some_and(|tx| tx.try_send(view).is_ok())
    }

    pub(crate) fn poll(&mut self) -> Option<Update> {
        if let Ok(event) = self.updates.try_recv() {
            return Some(event);
        }
        if self.supervisor.as_ref().is_some_and(|t| t.is_finished()) {
            let result = self
                .supervisor
                .take()?
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("隔離工作意外中止")));
            return Some(Update::Ended(result));
        }
        None
    }

    pub(crate) fn cancel(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.requests = None;
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel();
        if let Some(task) = self.supervisor.take() {
            let _ = task.join();
        }
    }
}

fn read_document(file: File) -> Result<Zeroizing<Vec<u8>>> {
    let size = usize::try_from(file.metadata()?.len())?;
    ensure!((1..=MAX_DOCUMENT).contains(&size), "檔案大小超出限制");
    let mut bytes = Zeroizing::new(Vec::new());
    bytes.try_reserve_exact(size + 1)?;
    file.take(size as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() == size, "檔案大小已變更，請重新選擇");
    Ok(bytes)
}

fn run(path: &Path, program: &Path, library: &Path, root: &Path, bridge: Bridge) -> Result<()> {
    let file = open_local(path)?;
    if bridge.cancelled() {
        return Ok(());
    }
    let mut deployment = Deployment::create(program, library, root)?;
    let outcome = if bridge.cancelled() {
        Ok(())
    } else {
        supervise(&deployment, file, bridge)
    };
    // The child and all its pipe handles have gone out of scope.
    deployment.cleanup()?;
    outcome
}

fn supervise(deployment: &Deployment, file: File, bridge: Bridge) -> Result<()> {
    let (mut child, input, output) = Child::start(deployment)?;
    let stop = bridge.stop.clone();
    let (activity, status) = mpsc::channel();
    let io = thread::Builder::new()
        .name("RDF restricted IPC".into())
        .spawn(move || {
            let data = read_document(file)?;
            bridge.exchange(input, output, data, activity)
        })?;
    let mut deadline = Some(Instant::now() + TIMEOUT);
    let mut timed_out = false;
    while !io.is_finished() && !stop.load(Ordering::Acquire) && !child.exited() {
        match status.recv_timeout(CHECK) {
            Ok(busy) => deadline = busy.then(|| Instant::now() + TIMEOUT),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if deadline.is_some_and(|t| Instant::now() >= t) {
            timed_out = true;
            break;
        }
    }
    let cancelled = stop.swap(true, Ordering::AcqRel);
    // Job termination closes the worker's endpoints, releasing any blocked
    // read or write on the I/O thread before joining it.
    let stopped = child.stop();
    drop(child);
    let transfer = io.join().map_err(|_| anyhow::anyhow!("隔離通訊意外中止"))?;
    stopped?;
    if cancelled {
        return Ok(());
    }
    ensure!(!timed_out, "受限制閱覽逾時，已停止隔離程序。");
    transfer?;
    anyhow::bail!("隔離程序已結束，未以一般模式開啟文件。")
}

#[cfg(test)]
mod native;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_session_does_not_transfer_or_queue_any_input() -> Result<()> {
        let (mut session, bridge) = Session::channels();
        session.cancel();
        let mut output = Vec::new();
        let (activity, _) = mpsc::channel();
        bridge.exchange(
            std::io::empty(),
            &mut output,
            Zeroizing::new(b"synthetic".to_vec()),
            activity,
        )?;
        assert!(output.is_empty());
        assert!(!session.request(View {
            page: 0,
            width: 1,
            height: 1,
            zoom: 0
        }));
        assert!(session.poll().is_none());
        Ok(())
    }

    #[test]
    fn failed_handshake_does_not_send_pdf_or_normal_open_request() {
        let (mut session, bridge) = Session::channels();
        let mut output = Vec::new();
        let (activity, _) = mpsc::channel();
        assert!(
            bridge
                .exchange(
                    std::io::empty(),
                    &mut output,
                    Zeroizing::new(b"synthetic".to_vec()),
                    activity
                )
                .is_err()
        );
        assert!(output.is_empty());
        assert!(session.poll().is_none());
    }
}
