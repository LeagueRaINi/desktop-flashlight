//! DPI of the monitor under a point.

use flashlight_core::Point;
use flashlight_core::config::BASE_DPI;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{ClientToScreen, MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_PER_MONITOR_AWARE, DPI_AWARENESS_SYSTEM_AWARE, GetAwarenessFromDpiAwarenessContext, GetDpiForMonitor,
    GetDpiForSystem, GetWindowDpiAwarenessContext, MDT_EFFECTIVE_DPI,
};

/// The DPI that converts logical to physical pixels at `client` (client coordinates of `hwnd`).
///
/// For a per-monitor-aware window (Explorer, the playground) that is the DPI of the monitor under the point; for a
/// system-aware window the system DPI; otherwise 96. No messages are sent, so this is safe inside the subclass procs.
pub fn dpi_at(hwnd: HWND, client: Point) -> u32 {
    // SAFETY: plain queries on a window of this thread; out-pointers to locals.
    unsafe {
        let awareness = GetAwarenessFromDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd));
        if awareness == DPI_AWARENESS_PER_MONITOR_AWARE {
            let mut p = POINT {
                x: client.x,
                y: client.y,
            };
            if !ClientToScreen(hwnd, &mut p).as_bool() {
                return BASE_DPI;
            }
            let monitor = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
            let (mut x, mut y) = (0, 0);
            match GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) {
                Ok(()) if x > 0 => x,
                _ => BASE_DPI,
            }
        } else if awareness == DPI_AWARENESS_SYSTEM_AWARE {
            GetDpiForSystem()
        } else {
            BASE_DPI
        }
    }
}
