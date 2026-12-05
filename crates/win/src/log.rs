//! Lifecycle logging for code that runs inside Explorer.
//!
//! Every line goes to `OutputDebugStringW` (visible in DebugView). When file logging is on, it is also appended to
//! `%LOCALAPPDATA%\DesktopFlashlight\hook.log`. Only rare events (attach, detach, errors) are logged, never per-frame
//! work, so the file write stays off Explorer's hot path.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::PCWSTR;

use crate::wide::to_wide;

static FILE_LOG: AtomicBool = AtomicBool::new(false);

/// Turns appending to `hook.log` on or off for this process.
pub fn enable_file_log(on: bool) {
    FILE_LOG.store(on, Ordering::Relaxed);
}

/// `%LOCALAPPDATA%\DesktopFlashlight`.
pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("DesktopFlashlight"))
}

/// `%LOCALAPPDATA%\DesktopFlashlight\hook.log`.
pub fn hook_log_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("hook.log"))
}

/// Writes one log line. Never panics and never fails visibly.
pub fn log(message: &str) {
    // SAFETY: GetLocalTime has no preconditions.
    let t = unsafe { GetLocalTime() };
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} [flashlight pid {}] {message}\n",
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond,
        t.wMilliseconds,
        std::process::id()
    );
    let wide = to_wide(&line);
    // SAFETY: `wide` is NUL-terminated and outlives the call.
    unsafe { OutputDebugStringW(PCWSTR(wide.as_ptr())) };

    if FILE_LOG.load(Ordering::Relaxed)
        && let Some(path) = hook_log_path()
    {
        let _ = append(&path, &line);
    }
}

fn append(path: &std::path::Path, line: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

/// `format!`-style wrapper around [`log`].
#[macro_export]
macro_rules! dlog {
    ($($arg:tt)*) => {
        $crate::log::log(&format!($($arg)*))
    };
}
