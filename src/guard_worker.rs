#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
#[allow(dead_code, unused_imports)]
mod guard;
fn main() {
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(guard::SWITCH)) {
        std::process::exit(guard::worker_exit());
    }
    std::process::exit(1);
}
