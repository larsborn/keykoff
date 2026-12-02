//! Append-only diagnostics at `%APPDATA%/keykoff/keykoff.log`.
//!
//! The release build has no console (`windows_subsystem = "windows"`), so
//! `eprintln!` output and panic messages go nowhere. Anything worth knowing
//! after the fact goes through here instead.

use std::io::Write;
use std::path::PathBuf;

const MAX_LOG_BYTES: u64 = 256 * 1024;

pub fn log_path() -> PathBuf {
    crate::config::config_dir().join("keykoff.log")
}

/// Best effort: logging must never fail or panic the app.
pub fn log(message: &str) {
    eprintln!("keykoff: {}", message);

    let path = log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // Start over rather than growing without bound.
    if std::fs::metadata(&path).map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "[{}] {}", seconds, message);
    }
}

/// Route panics into the log file; without this a panic in the release build
/// is an invisible death.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log(&format!("panic: {}", info));
        previous(info);
    }));
}
