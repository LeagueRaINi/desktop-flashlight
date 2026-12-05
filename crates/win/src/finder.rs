//! Locates the desktop's `SysListView32`.
//!
//! The window tree differs between Windows builds, so each known path is tried in order and class names are checked
//! at every step. On failure the error names the step; nothing is guessed.

use std::fmt;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, FindWindowExW, FindWindowW, GetParent};
use windows::core::{BOOL, PCWSTR, w};

use crate::wide::class_name;

/// Where `SHELLDLL_DefView` was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefViewHost {
    /// Directly under Progman (no wallpaper animation has run since logon).
    Progman,
    /// Under a top-level WorkerW (classic layout after Progman spawned a WorkerW).
    TopLevelWorkerW(HWND),
    /// Under a WorkerW that is a child of Progman (Windows 11 24H2 and later).
    ProgmanChildWorkerW(HWND),
}

#[derive(Clone, Copy, Debug)]
pub struct DesktopWindows {
    pub progman: HWND,
    pub host: DefViewHost,
    pub defview: HWND,
    pub listview: HWND,
}

impl DesktopWindows {
    pub fn workerw(&self) -> Option<HWND> {
        match self.host {
            DefViewHost::Progman => None,
            DefViewHost::TopLevelWorkerW(w) | DefViewHost::ProgmanChildWorkerW(w) => Some(w),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindError {
    /// The lookup step that failed.
    pub step: &'static str,
    pub detail: String,
}

impl fmt::Display for FindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "desktop finder failed at step '{}': {}", self.step, self.detail)
    }
}

impl std::error::Error for FindError {}

fn fail(step: &'static str, detail: impl Into<String>) -> FindError {
    FindError {
        step,
        detail: detail.into(),
    }
}

fn find_child(parent: HWND, after: Option<HWND>, class: PCWSTR, title: PCWSTR) -> Option<HWND> {
    // SAFETY: strings are static and NUL-terminated (or null); invalid windows make the call fail.
    unsafe { FindWindowExW(Some(parent), after, class, title) }.ok()
}

fn defview_under(host: HWND) -> Option<HWND> {
    find_child(host, None, w!("SHELLDLL_DefView"), PCWSTR::null())
}

/// All top-level windows of class `WorkerW`, in Z order.
fn top_level_workerws() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: lparam is the `&mut Vec<HWND>` passed below and lives for the whole EnumWindows call.
        let out = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
        if class_name(hwnd) == "WorkerW" {
            out.push(hwnd);
        }
        BOOL(1)
    }
    let mut out = Vec::new();
    // SAFETY: the callback only runs during this call, while `out` is alive.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut out as *mut Vec<HWND> as isize)) };
    out
}

/// All WorkerW children of `progman`.
fn child_workerws(progman: HWND) -> Vec<HWND> {
    let mut out = Vec::new();
    let mut after = None;
    while let Some(w) = find_child(progman, after, w!("WorkerW"), PCWSTR::null()) {
        out.push(w);
        after = Some(w);
    }
    out
}

/// Finds Progman, the DefView host, `SHELLDLL_DefView` and the `SysListView32` named `FolderView`.
pub fn find_desktop() -> Result<DesktopWindows, FindError> {
    // SAFETY: static class name, null title.
    let progman = unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }
        .map_err(|e| fail("FindWindowW(Progman)", format!("no Progman window: {e}")))?;

    let (host, defview) = if let Some(dv) = defview_under(progman) {
        (DefViewHost::Progman, dv)
    } else if let Some((w, dv)) = top_level_workerws()
        .into_iter()
        .find_map(|w| defview_under(w).map(|dv| (w, dv)))
    {
        (DefViewHost::TopLevelWorkerW(w), dv)
    } else if let Some((w, dv)) = child_workerws(progman)
        .into_iter()
        .find_map(|w| defview_under(w).map(|dv| (w, dv)))
    {
        (DefViewHost::ProgmanChildWorkerW(w), dv)
    } else {
        return Err(fail(
            "SHELLDLL_DefView",
            "not found under Progman, any top-level WorkerW, or any WorkerW child of Progman",
        ));
    };

    let listview = find_child(defview, None, w!("SysListView32"), w!("FolderView")).ok_or_else(|| {
        fail(
            "SysListView32 FolderView",
            "SHELLDLL_DefView has no child SysListView32 named FolderView",
        )
    })?;

    let cls = class_name(listview);
    if cls != "SysListView32" {
        return Err(fail(
            "verify ListView class",
            format!("expected SysListView32, got {cls:?}"),
        ));
    }
    // SAFETY: listview is a window handle we just found.
    let parent = unsafe { GetParent(listview) }.ok();
    if parent != Some(defview) {
        return Err(fail(
            "verify ListView parent",
            "ListView's parent is not the SHELLDLL_DefView found",
        ));
    }

    Ok(DesktopWindows {
        progman,
        host,
        defview,
        listview,
    })
}
