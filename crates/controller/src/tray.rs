//! Notification-area icon, its menu and balloon notifications (plain `Shell_NotifyIconW`).

use flashlight_win::wide::to_wide;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{LIM_SMALL, LoadIconMetric};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, HICON, IDI_APPLICATION, LoadIconW, MF_CHECKED,
    MF_SEPARATOR, MF_STRING, PostMessageW, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, WM_NULL,
};
use windows::core::{PCWSTR, w};

/// Resource ID of the app icon (see `flashlight.rc`).
const APP_ICON_ID: u16 = 1;
const TRAY_ID: u32 = 1;

pub enum MenuItem<'a> {
    Item { id: u32, text: &'a str, checked: bool },
    Separator,
}

pub struct Tray {
    hwnd: HWND,
    callback_message: u32,
    icon: HICON,
    tip: String,
}

fn copy_into(dst: &mut [u16], s: &str) {
    let mut n = 0;
    let limit = dst.len().saturating_sub(1);
    for (slot, unit) in dst.iter_mut().zip(s.encode_utf16()).take(limit) {
        *slot = unit;
        n += 1;
    }
    dst[n] = 0;
}

fn load_app_icon() -> HICON {
    // SAFETY: loads a resource from our own module; falls back to the stock application icon.
    unsafe {
        let module = GetModuleHandleW(None).ok();
        LoadIconMetric(
            module.map(Into::into),
            PCWSTR(APP_ICON_ID as usize as *const u16),
            LIM_SMALL,
        )
        .or_else(|_| LoadIconW(None, IDI_APPLICATION))
        .unwrap_or_default()
    }
}

impl Tray {
    pub fn new(hwnd: HWND, callback_message: u32) -> Self {
        Self {
            hwnd,
            callback_message,
            icon: load_app_icon(),
            tip: String::new(),
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: self.callback_message,
            hIcon: self.icon,
            ..Default::default()
        };
        copy_into(&mut nid.szTip, &self.tip);
        nid
    }

    /// Adds the icon. Call again after Explorer restarts (`TaskbarCreated`).
    pub fn add(&self) -> bool {
        let mut nid = self.data();
        // SAFETY: `nid` is fully initialised and lives for the calls.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                return false;
            }
            nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &nid).as_bool()
        }
    }

    pub fn set_tip(&mut self, tip: &str) {
        self.tip = tip.to_owned();
        let nid = self.data();
        // SAFETY: as in `add`.
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    }

    /// Shows a warning notification (balloon / toast) from the tray icon. Only problems are reported this way.
    pub fn notify(&self, title: &str, text: &str) {
        let mut nid = self.data();
        nid.uFlags |= NIF_INFO;
        copy_into(&mut nid.szInfoTitle, title);
        copy_into(&mut nid.szInfo, text);
        nid.dwInfoFlags = NIIF_WARNING;
        // SAFETY: as in `add`.
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    }

    pub fn remove(&self) {
        let nid = self.data();
        // SAFETY: as in `add`.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
    }
}

/// Shows the context menu at the cursor and returns the chosen item ID. A free function so the caller can run it
/// without holding any app state: the menu runs a nested message loop.
pub fn show_menu(hwnd: HWND, items: &[MenuItem]) -> Option<u32> {
    // SAFETY: the menu is created, shown and destroyed here; strings outlive the AppendMenuW calls.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for item in items {
            match item {
                MenuItem::Item { id, text, checked } => {
                    let text = to_wide(text);
                    let flags = if *checked { MF_STRING | MF_CHECKED } else { MF_STRING };
                    let _ = AppendMenuW(menu, flags, *id as usize, PCWSTR(text.as_ptr()));
                }
                MenuItem::Separator => {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, w!(""));
                }
            }
        }
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Required so the menu closes when the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        u32::try_from(chosen.0).ok().filter(|&id| id != 0)
    }
}
