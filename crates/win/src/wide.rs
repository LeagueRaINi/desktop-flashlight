//! UTF-16 helpers.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;

/// NUL-terminated UTF-16 copy of `s`.
pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Window class name of `hwnd`, or an empty string if the window is gone.
pub fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: the buffer is valid for its length; an invalid hwnd only makes the call return 0.
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..usize::try_from(len).unwrap_or(0)])
}

/// Compact hex form used in logs and `inspect` output.
pub fn hwnd_hex(hwnd: HWND) -> String {
    format!("{:#010x}", hwnd.0 as usize)
}
