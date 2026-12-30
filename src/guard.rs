mod platform;
mod protocol;
mod session;
mod worker;
pub(crate) use protocol::{EDGE, Raster, View};
pub(crate) use session::{Session, Update};
pub const SWITCH: &str = "--rdf-guard-worker";
#[allow(
    dead_code,
    reason = "only the standalone rdf-guard executable invokes this entry point"
)]
pub fn worker_exit() -> i32 {
    match worker::run() {
        Ok(()) => 0,
        Err(err) => {
            let cause = err.chain().nth(1).map(|e| e.to_string());
            let detail = err
                .downcast_ref::<std::io::Error>()
                .and_then(std::io::Error::raw_os_error)
                .unwrap_or_default();
            let group = match err.to_string().as_str() {
                "boundary" if cause.as_deref() == Some("worker token") => 0x10000,
                "boundary" => 0x20000,
                "path" => 0x30000,
                "library" => 0x40000,
                _ => 0x50000,
            };
            group | (detail & 0xffff)
        }
    }
}
