//! In-process ListView queries.
//!
//! These pass pointers in `lParam`, so they only work on a ListView owned by the calling process.

use flashlight_core::Rect;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Controls::{
    LVIR_BOUNDS, LVIS_SELECTED, LVM_GETEDITCONTROL, LVM_GETITEMCOUNT, LVM_GETITEMRECT, LVM_GETITEMSTATE,
    LVM_GETNEXTITEM, LVM_GETSELECTEDCOUNT, LVNI_FOCUSED,
};
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

fn send(lv: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: same-thread SendMessage; pointer arguments are owned by the caller for the duration of the call.
    unsafe { SendMessageW(lv, msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))) }.0
}

pub fn item_count(lv: HWND) -> usize {
    usize::try_from(send(lv, LVM_GETITEMCOUNT, 0, 0)).unwrap_or(0)
}

/// Bounds (icon and label) of `item` in client coordinates.
pub fn item_rect(lv: HWND, item: usize) -> Option<Rect> {
    let mut rc = RECT {
        left: LVIR_BOUNDS as i32,
        ..Default::default()
    };
    let ok = send(lv, LVM_GETITEMRECT, item, &mut rc as *mut RECT as isize) != 0;
    ok.then_some(Rect::new(rc.left, rc.top, rc.right, rc.bottom))
}

pub fn is_selected(lv: HWND, item: usize) -> bool {
    let mask = LVIS_SELECTED.0;
    (send(lv, LVM_GETITEMSTATE, item, mask as isize) as u32) & mask != 0
}

pub fn selected_count(lv: HWND) -> usize {
    usize::try_from(send(lv, LVM_GETSELECTEDCOUNT, 0, 0)).unwrap_or(0)
}

/// The focused item while its label is being edited (F2), otherwise `None`.
pub fn item_being_renamed(lv: HWND) -> Option<usize> {
    if send(lv, LVM_GETEDITCONTROL, 0, 0) == 0 {
        return None;
    }
    usize::try_from(send(lv, LVM_GETNEXTITEM, usize::MAX, LVNI_FOCUSED as isize)).ok()
}

pub fn to_win_rect(r: Rect) -> RECT {
    RECT {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}
