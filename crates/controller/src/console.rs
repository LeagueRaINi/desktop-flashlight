//! `flashlight.exe` is a GUI-subsystem program (no console window when started from Explorer or at logon).
//! When started from a terminal, it attaches to that terminal so `--help`, `inspect` and log output show up there.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT, GetStdHandle,
    STD_ERROR_HANDLE, STD_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler, SetStdHandle,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
use windows::core::{BOOL, PCWSTR, w};

/// Attaches to the parent process's console, if there is one. Returns true when attached.
pub fn attach_parent() -> bool {
    // SAFETY: no preconditions; fails if the parent has no console.
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_err() {
        return false;
    }
    // A GUI-subsystem process starts without standard handles; point them at the console.
    route(STD_OUTPUT_HANDLE, w!("CONOUT$"));
    route(STD_ERROR_HANDLE, w!("CONOUT$"));
    true
}

fn route(which: STD_HANDLE, device: PCWSTR) {
    // SAFETY: plain handle queries; the console handle is intentionally kept for the process lifetime.
    unsafe {
        if GetStdHandle(which).is_ok_and(|h| !h.is_invalid()) {
            return;
        }
        if let Ok(h) = CreateFileW(
            device,
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        ) {
            let _ = SetStdHandle(which, h);
        }
    }
}

static APP_WINDOW: AtomicIsize = AtomicIsize::new(0);
static SHUT_DOWN: AtomicBool = AtomicBool::new(false);
/// Windows ends the process about 5 s after a close event; finish well before that.
const CLOSE_GRACE: Duration = Duration::from_millis(4500);

unsafe extern "system" fn on_ctrl(ctrl_type: u32) -> BOOL {
    let hwnd = APP_WINDOW.load(Ordering::SeqCst);
    if hwnd != 0 {
        // SAFETY: posting to our own window; WM_CLOSE runs the normal shutdown (detach, remove tray icon).
        let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    // Closing the terminal ends the process as soon as this handler returns, so wait for the shutdown first.
    if matches!(ctrl_type, CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT) {
        let deadline = Instant::now() + CLOSE_GRACE;
        while !SHUT_DOWN.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    BOOL(1)
}

/// When attached to a terminal, Ctrl+C there, or closing it, closes the app cleanly.
pub fn close_on_ctrl_c(app_window: HWND) {
    APP_WINDOW.store(app_window.0 as isize, Ordering::SeqCst);
    // SAFETY: registers a handler that only posts a message and waits on a flag.
    let _ = unsafe { SetConsoleCtrlHandler(Some(on_ctrl), true) };
}

/// Called once the app has given the icons back and removed its tray icon.
pub fn shutdown_complete() {
    SHUT_DOWN.store(true, Ordering::SeqCst);
}
