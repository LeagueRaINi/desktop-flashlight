//! Loads `flashlight_hook.dll` into Explorer's desktop thread and removes it again.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use flashlight_win::messages::{ATTACHED_PROP, HOOK_PROC_NAME, messages};
use flashlight_win::wide::{hwnd_hex, to_wide};
use log::{debug, info, warn};
use sha2::{Digest, Sha256};
use windows::Win32::Foundation::{FreeLibrary, HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::{
    GetPropW, GetWindowThreadProcessId, HHOOK, IsWindow, PostMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_GETMESSAGE,
};
use windows::core::PCWSTR;

use crate::inspect::send_timeout;

const DLL_NAME: &str = "flashlight_hook.dll";
const DETACH_TIMEOUT_MS: u32 = 2000;
const ATTACH_WAIT: Duration = Duration::from_secs(3);

/// Copies the DLL next to `flashlight.exe` to `%LOCALAPPDATA%\DesktopFlashlight\bin\flashlight_hook-<hash>.dll`.
///
/// A loaded DLL stays locked inside Explorer, so a content-named copy lets rebuilds load fresh. Older copies are
/// deleted; copies still loaded in Explorer fail to delete, which is ignored.
pub fn prepare_dll() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("locating flashlight.exe")?;
    let src = exe.with_file_name(DLL_NAME);
    let bytes =
        std::fs::read(&src).with_context(|| format!("reading {} (build the whole workspace)", src.display()))?;
    let digest = Sha256::digest(&bytes);
    let hash: String = digest[..6].iter().map(|b| format!("{b:02x}")).collect();
    let name = format!("flashlight_hook-{hash}.dll");

    let dir = flashlight_win::log::data_dir()
        .context("LOCALAPPDATA is not set")?
        .join("bin");
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let file = entry.file_name();
            let file = file.to_string_lossy();
            if file.starts_with("flashlight_hook-") && file != name {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    let dest = dir.join(&name);
    if !dest.exists() {
        let tmp = dir.join(format!("{name}.tmp"));
        std::fs::write(&tmp, &bytes).with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, &dest).with_context(|| format!("renaming to {}", dest.display()))?;
    }
    Ok(dest)
}

/// Sends DETACH to whatever flashlight may be attached (for example, left over from a crashed run).
pub fn detach_previous(listview: HWND) {
    let Some(m) = messages() else { return };
    if let Ok(1) = send_timeout(listview, m.detach, 0, 0, DETACH_TIMEOUT_MS) {
        info!("Detached a flashlight left over from an earlier run");
    }
}

fn is_attached(listview: HWND) -> bool {
    // SAFETY: plain window query; properties are readable across processes.
    !unsafe { GetPropW(listview, ATTACHED_PROP) }.0.is_null()
}

/// An installed hook. Dropping it detaches the flashlight, unhooks and unloads the controller's copy of the DLL.
pub struct Injection {
    listview: HWND,
    hook: HHOOK,
    module: HMODULE,
}

impl Injection {
    /// False once the desktop ListView is gone (Explorer restarted).
    pub fn window_exists(&self) -> bool {
        // SAFETY: plain window query.
        unsafe { IsWindow(Some(self.listview)) }.as_bool()
    }

    /// True while the flashlight inside Explorer reports itself attached.
    pub fn is_attached(&self) -> bool {
        is_attached(self.listview)
    }

    /// Tells the flashlight to re-read the shared config.
    pub fn reload(&self) {
        if let Some(m) = messages() {
            // SAFETY: posting a registered message with no pointers.
            if let Err(e) = unsafe { PostMessageW(Some(self.listview), m.reload, WPARAM(0), LPARAM(0)) } {
                warn!("posting RELOAD failed: {e}");
            }
        }
    }
}

type GetMsgProc = unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT;

/// Explorer did not report the attach in time; usually a busy desktop thread (logon, right after a restart).
#[derive(Debug)]
pub struct AttachTimeout;

impl std::fmt::Display for AttachTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let log = flashlight_win::log::hook_log_path()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        write!(
            f,
            "Explorer did not attach within {ATTACH_WAIT:?}; see {log} or DebugView output"
        )
    }
}

impl std::error::Error for AttachTimeout {}

/// Installs the hook on the ListView's thread, posts ATTACH and waits until the ListView reports attached.
/// A timeout is returned as [`AttachTimeout`].
pub fn inject(listview: HWND, dll: &Path) -> Result<Injection> {
    let m = messages().context("RegisterWindowMessageW failed")?;
    let wide = to_wide(&dll.to_string_lossy());
    // SAFETY: NUL-terminated path; DllMain does nothing.
    let module =
        unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }.with_context(|| format!("LoadLibraryW({})", dll.display()))?;
    // SAFETY: valid module, static export name.
    let Some(proc) = (unsafe { GetProcAddress(module, HOOK_PROC_NAME) }) else {
        // SAFETY: module loaded above.
        let _ = unsafe { FreeLibrary(module) };
        bail!("{} does not export flashlight_getmsg_proc", dll.display());
    };
    // SAFETY: the export has exactly the HOOKPROC signature (see the hook crate).
    let proc: GetMsgProc = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, GetMsgProc>(proc) };

    // SAFETY: plain window query.
    let thread_id = unsafe { GetWindowThreadProcessId(listview, None) };
    if thread_id == 0 {
        // SAFETY: module loaded above.
        let _ = unsafe { FreeLibrary(module) };
        bail!("GetWindowThreadProcessId({}) failed: window gone?", hwnd_hex(listview));
    }
    // SAFETY: proc lives in `module`, which stays loaded while the hook is installed.
    let hook = match unsafe { SetWindowsHookExW(WH_GETMESSAGE, Some(proc), Some(HINSTANCE(module.0)), thread_id) } {
        Ok(h) => h,
        Err(e) => {
            // SAFETY: module loaded above.
            let _ = unsafe { FreeLibrary(module) };
            bail!("SetWindowsHookExW(WH_GETMESSAGE, thread {thread_id}): {e}");
        }
    };
    let injection = Injection { listview, hook, module };

    // SAFETY: posting a registered message with no pointers.
    unsafe { PostMessageW(Some(listview), m.attach, WPARAM(0), LPARAM(0)) }.context("posting ATTACH")?;
    let deadline = Instant::now() + ATTACH_WAIT;
    while !is_attached(listview) {
        if Instant::now() > deadline {
            // Dropping `injection` unhooks before it detaches, so the still-queued ATTACH cannot attach later.
            return Err(AttachTimeout.into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(injection)
}

impl Drop for Injection {
    fn drop(&mut self) {
        // Unhook first: once the hook is gone, a still-queued ATTACH can no longer attach behind our back. A hook
        // call already running completes on Explorer's thread before our DETACH below is processed, and the DLL
        // pinned itself, so unhooking never unloads code a subclass still points at.
        // SAFETY: hook and module were created by `inject` and are released once.
        unsafe {
            if let Err(e) = UnhookWindowsHookEx(self.hook) {
                debug!("UnhookWindowsHookEx: {e} (expected after an Explorer restart)");
            }
        }
        if !self.window_exists() {
            debug!("Desktop ListView is gone (Explorer restarted); nothing to detach");
        } else if let Some(m) = messages() {
            match send_timeout(self.listview, m.detach, 0, 0, DETACH_TIMEOUT_MS) {
                Ok(1) => info!("Detached; all icons restored"),
                Ok(_) => info!("Flashlight was not attached"),
                Err(e) => warn!(
                    "DETACH not delivered ({e:#}); the hook's watchdog restores the icons within 2 s of this process exiting"
                ),
            }
        }
        // SAFETY: loaded by `inject`; released once.
        unsafe {
            let _ = FreeLibrary(self.module);
        }
    }
}
