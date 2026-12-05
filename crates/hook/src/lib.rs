//! `flashlight_hook.dll`, loaded into `explorer.exe` on the desktop's UI thread.
//!
//! The controller installs [`flashlight_getmsg_proc`] as a `WH_GETMESSAGE` hook on the desktop ListView's thread and
//! posts the registered ATTACH message to the ListView. When Explorer retrieves that message, the hook proc attaches
//! the shared flashlight engine. DETACH and RELOAD are handled by the engine's ListView subclass.

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};

use flashlight_win::dlog;
use flashlight_win::engine::{self, AttachOptions};
use flashlight_win::messages::messages;
use flashlight_win::shared_config::read_shared_config;
use flashlight_win::wide::hwnd_hex;
use windows::Win32::Foundation::{HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GetModuleHandleExW};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, HC_ACTION, MSG, PM_REMOVE};
use windows::core::{BOOL, Owned, PCWSTR};

const DEFVIEW_CLASS: &str = "SHELLDLL_DefView";

/// Loader-lock context: does nothing. All initialisation happens on the first ATTACH message.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: HINSTANCE, _reason: u32, _reserved: *mut c_void) -> BOOL {
    BOOL(1)
}

/// `WH_GETMESSAGE` hook procedure.
///
/// # Safety
/// Called by Windows with hook arguments: for `HC_ACTION`, `lparam` points to a valid `MSG`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn flashlight_getmsg_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && wparam.0 == PM_REMOVE.0 as usize && lparam.0 != 0 {
        // SAFETY: per the WH_GETMESSAGE contract, lparam points to the MSG being retrieved.
        let msg = unsafe { &*(lparam.0 as *const MSG) };
        if messages().is_some_and(|m| m.attach == msg.message) {
            if engine::is_disabled() {
                dlog!(
                    "ATTACH to {} ignored: disabled after an earlier panic",
                    hwnd_hex(msg.hwnd)
                );
            } else if catch_unwind(AssertUnwindSafe(|| on_attach_message(msg.hwnd))).is_err() {
                engine::disable("hook proc");
            }
        }
    }
    // SAFETY: forwarding the hook arguments unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn on_attach_message(listview: HWND) {
    if engine::is_attached() {
        return;
    }
    flashlight_win::log::enable_file_log(true);
    engine::install_panic_logger();
    // Check before pinning, so a refused ATTACH does not leave another DLL copy pinned in Explorer.
    if let Err(e) = engine::precheck(listview, Some(DEFVIEW_CLASS)) {
        dlog!("attach to {} refused: {e}", hwnd_hex(listview));
        return;
    }
    if !pin_module() {
        return;
    }

    let shared = match read_shared_config() {
        Ok(s) => s,
        Err(e) => {
            dlog!("attach to {} refused: {e}", hwnd_hex(listview));
            return;
        }
    };
    let config = match shared.config() {
        Ok(c) => c,
        Err(e) => {
            dlog!("attach to {} refused: {e}", hwnd_hex(listview));
            return;
        }
    };
    // Without a handle to the controller the watchdog could not give the icons back, so refuse to attach.
    // SAFETY: plain process open; the handle is owned below.
    let controller = match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, shared.controller_pid) } {
        // SAFETY: ownership of the new handle is taken once.
        Ok(h) => unsafe { Owned::new(h) },
        Err(e) => {
            dlog!(
                "attach refused: cannot open controller pid {}: {e}",
                shared.controller_pid
            );
            return;
        }
    };

    let opts = AttachOptions {
        config,
        controller: Some(controller),
        expected_parent_class: Some(DEFVIEW_CLASS),
    };
    if let Err(e) = engine::attach(listview, opts) {
        dlog!("attach to {} refused: {e}", hwnd_hex(listview));
    }
}

/// Adds a reference to this DLL so unhooking can never unload code a live subclass still points at.
/// After detach the DLL stays loaded but inert until Explorer restarts. Returns false if the DLL is not pinned,
/// in which case attaching would be unsafe.
fn pin_module() -> bool {
    static PINNED: AtomicBool = AtomicBool::new(false);
    if PINNED.load(Ordering::SeqCst) {
        return true;
    }
    let mut module = HMODULE::default();
    // SAFETY: FROM_ADDRESS takes any address inside this module; it increments the module's reference count.
    let pinned = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
            PCWSTR(pin_module as *const () as *const u16),
            &mut module,
        )
    };
    match pinned {
        Ok(()) => {
            PINNED.store(true, Ordering::SeqCst);
            true
        }
        Err(e) => {
            dlog!("attach refused: GetModuleHandleExW pin failed: {e}");
            false
        }
    }
}
