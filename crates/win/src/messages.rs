//! Message IDs, timer IDs and names both processes agree on.

use std::sync::LazyLock;

use windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW;
use windows::core::{PCSTR, PCWSTR, s, w};

/// Window property set on the ListView while a flashlight is attached.
pub const ATTACHED_PROP: PCWSTR = w!("DesktopFlashlight.Attached");
/// Export name of the `WH_GETMESSAGE` hook procedure in `flashlight_hook.dll`.
pub const HOOK_PROC_NAME: PCSTR = s!("flashlight_getmsg_proc");
/// `uIdSubclass` used for both subclasses.
pub const SUBCLASS_ID: usize = 0xF1A5;
/// Animation and drag-poll timer on the ListView.
pub const ANIM_TIMER_ID: usize = 0xF1A5;
/// Controller-liveness watchdog timer on the ListView.
pub const WATCHDOG_TIMER_ID: usize = 0xF1A6;
pub const WATCHDOG_INTERVAL_MS: u32 = 2000;

/// Registered message IDs; identical in every process of the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Messages {
    pub attach: u32,
    pub detach: u32,
    pub reload: u32,
}

static IDS: LazyLock<Option<Messages>> = LazyLock::new(|| {
    // SAFETY: the arguments are static NUL-terminated strings.
    let (attach, detach, reload) = unsafe {
        (
            RegisterWindowMessageW(w!("DesktopFlashlight.Attach.v1")),
            RegisterWindowMessageW(w!("DesktopFlashlight.Detach.v1")),
            RegisterWindowMessageW(w!("DesktopFlashlight.Reload.v1")),
        )
    };
    (attach != 0 && detach != 0 && reload != 0).then_some(Messages { attach, detach, reload })
});

/// The registered IDs, or `None` if registration failed. A zero ID would match `WM_NULL`, so callers must treat
/// `None` as "do nothing".
pub fn messages() -> Option<Messages> {
    *IDS
}
