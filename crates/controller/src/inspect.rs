//! `flashlight.exe inspect`: prints the desktop window tree and every icon's rect.
//!
//! LVM_GETITEMRECT and LVM_GETITEMTEXTW take pointers, which are not marshalled across processes, so the buffers
//! live in a small scratch block allocated inside Explorer and freed afterwards. Nothing is injected, and the desktop is
//! not changed.

use std::ffi::c_void;
use std::mem::{offset_of, size_of};

use anyhow::{Context, Result, bail};
use flashlight_win::finder::{DefViewHost, find_desktop};
use flashlight_win::wide::hwnd_hex;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};
use windows::Win32::UI::Controls::{
    LVIF_TEXT, LVIR_BOUNDS, LVITEMW, LVM_GETEXTENDEDLISTVIEWSTYLE, LVM_GETITEMCOUNT, LVM_GETITEMRECT, LVM_GETITEMTEXTW,
    LVS_EX_DOUBLEBUFFER,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_PER_MONITOR_AWARE, DPI_AWARENESS_SYSTEM_AWARE, DPI_AWARENESS_UNAWARE,
    GetAwarenessFromDpiAwarenessContext, GetDpiForMonitor, GetWindowDpiAwarenessContext, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetWindowLongPtrW, GetWindowThreadProcessId, MONITORINFOF_PRIMARY, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
};
use windows::core::{BOOL, Owned, PWSTR};

const TEXT_CHARS: usize = 260;
const SEND_TIMEOUT_MS: u32 = 1000;

/// Buffer layout inside Explorer.
#[repr(C)]
struct Remote {
    rect: RECT,
    item: LVITEMW,
    text: [u16; TEXT_CHARS],
}

/// A block of memory in another process, freed on drop.
struct RemoteBlock {
    process: Owned<HANDLE>,
    base: *mut c_void,
}

impl RemoteBlock {
    fn alloc(pid: u32) -> Result<Self> {
        // SAFETY: plain process open.
        let raw = unsafe {
            OpenProcess(
                PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            )
        }
        .with_context(|| format!("OpenProcess({pid})"))?;
        // SAFETY: ownership of the new handle is taken once.
        let process = unsafe { Owned::new(raw) };
        // SAFETY: fresh allocation in the target process.
        let base = unsafe {
            VirtualAllocEx(
                *process,
                None,
                size_of::<Remote>(),
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if base.is_null() {
            bail!("VirtualAllocEx in pid {pid}: {}", windows::core::Error::from_thread());
        }
        Ok(Self { process, base })
    }

    fn addr(&self, offset: usize) -> *mut c_void {
        self.base.wrapping_byte_add(offset)
    }

    fn write<T>(&self, offset: usize, value: &T) -> Result<()> {
        // SAFETY: the target range lies inside our allocation.
        unsafe {
            WriteProcessMemory(
                *self.process,
                self.addr(offset),
                (value as *const T).cast(),
                size_of::<T>(),
                None,
            )
        }?;
        Ok(())
    }

    fn read<T: Default>(&self, offset: usize) -> Result<T> {
        let mut value = T::default();
        // SAFETY: the source range lies inside our allocation; `value` is a valid destination of size_of::<T>().
        unsafe {
            ReadProcessMemory(
                *self.process,
                self.addr(offset),
                (&mut value as *mut T).cast(),
                size_of::<T>(),
                None,
            )
        }?;
        Ok(value)
    }
}

impl Drop for RemoteBlock {
    fn drop(&mut self) {
        // SAFETY: frees the allocation made in `alloc`.
        unsafe {
            let _ = VirtualFreeEx(*self.process, self.base, 0, MEM_RELEASE);
        }
    }
}

/// SendMessageTimeoutW returning the message result, or an error if Explorer did not answer in time.
pub fn send_timeout(hwnd: HWND, msg: u32, wparam: usize, lparam: isize, timeout_ms: u32) -> Result<usize> {
    let mut result = 0usize;
    // SAFETY: plain cross-process send; pointer arguments point into the target process.
    let ok = unsafe {
        SendMessageTimeoutW(
            hwnd,
            msg,
            WPARAM(wparam),
            LPARAM(lparam),
            SMTO_ABORTIFHUNG,
            timeout_ms,
            Some(&mut result),
        )
    };
    if ok.0 == 0 {
        bail!(
            "SendMessageTimeoutW(msg {msg:#x}) failed: {}",
            windows::core::Error::from_thread()
        );
    }
    Ok(result)
}

struct ItemInfo {
    rect: RECT,
    name: String,
}

fn read_item(lv: HWND, block: &RemoteBlock, index: usize) -> Result<ItemInfo> {
    let rect = RECT {
        left: LVIR_BOUNDS as i32,
        ..Default::default()
    };
    block.write(offset_of!(Remote, rect), &rect)?;
    if send_timeout(
        lv,
        LVM_GETITEMRECT,
        index,
        block.addr(offset_of!(Remote, rect)) as isize,
        SEND_TIMEOUT_MS,
    )? == 0
    {
        bail!("LVM_GETITEMRECT({index}) returned FALSE");
    }
    let rect: RECT = block.read(offset_of!(Remote, rect))?;

    let item = LVITEMW {
        mask: LVIF_TEXT,
        iItem: i32::try_from(index)?,
        pszText: PWSTR(block.addr(offset_of!(Remote, text)).cast()),
        cchTextMax: TEXT_CHARS as i32,
        ..Default::default()
    };
    block.write(offset_of!(Remote, item), &item)?;
    let len = send_timeout(
        lv,
        LVM_GETITEMTEXTW,
        index,
        block.addr(offset_of!(Remote, item)) as isize,
        SEND_TIMEOUT_MS,
    )?;
    let text: [u16; TEXT_CHARS] = read_array(block, offset_of!(Remote, text))?;
    let name = String::from_utf16_lossy(&text[..len.min(TEXT_CHARS)]);
    Ok(ItemInfo { rect, name })
}

fn read_array(block: &RemoteBlock, offset: usize) -> Result<[u16; TEXT_CHARS]> {
    let mut buf = [0u16; TEXT_CHARS];
    // SAFETY: the source range lies inside our allocation.
    unsafe {
        ReadProcessMemory(
            *block.process,
            block.addr(offset),
            buf.as_mut_ptr().cast(),
            size_of_val(&buf),
            None,
        )
    }?;
    Ok(buf)
}

fn awareness_name(hwnd: HWND) -> &'static str {
    // SAFETY: plain window queries; work across processes.
    let awareness = unsafe { GetAwarenessFromDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd)) };
    match awareness {
        DPI_AWARENESS_PER_MONITOR_AWARE => "per-monitor (radius scales with the monitor under the cursor)",
        DPI_AWARENESS_SYSTEM_AWARE => "system (radius scales with the system DPI)",
        DPI_AWARENESS_UNAWARE => "unaware (radius is not scaled)",
        _ => "unknown",
    }
}

/// Every monitor with its rectangle (physical pixels), DPI and orientation.
fn print_monitors() {
    unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the `&mut Vec` passed below and outlives EnumDisplayMonitors.
        unsafe { (*(data.0 as *mut Vec<HMONITOR>)).push(monitor) };
        BOOL(1)
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback only runs during this call, while `monitors` is alive.
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut monitors as *mut Vec<HMONITOR> as isize),
        )
    };
    for (i, &monitor) in monitors.iter().enumerate() {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dpi, mut dpi_y) = (0u32, 0u32);
        // SAFETY: valid monitor handle from the enumeration; out-pointers to locals.
        let (info_ok, dpi_ok) = unsafe {
            (
                GetMonitorInfoW(monitor, &mut info).as_bool(),
                GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y).is_ok(),
            )
        };
        if !info_ok {
            println!("Monitor {i}         (query failed)");
            continue;
        }
        let r = info.rcMonitor;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let dpi_text = if dpi_ok {
            format!("{dpi} DPI ({} %)", dpi * 100 / 96)
        } else {
            "DPI unknown".to_owned()
        };
        println!(
            "Monitor {i}         ({},{})-({},{})  {w}x{h}  {dpi_text}  {}{}",
            r.left,
            r.top,
            r.right,
            r.bottom,
            if w >= h { "landscape" } else { "portrait" },
            if info.dwFlags & MONITORINFOF_PRIMARY != 0 {
                ", primary"
            } else {
                ""
            }
        );
    }
}

pub fn run() -> Result<()> {
    let d = find_desktop()?;
    let lv = d.listview;
    let host = match d.host {
        DefViewHost::Progman => "Progman (no WorkerW)".to_owned(),
        DefViewHost::TopLevelWorkerW(w) => format!("top-level WorkerW {}", hwnd_hex(w)),
        DefViewHost::ProgmanChildWorkerW(w) => format!("WorkerW child of Progman {} (24H2 layout)", hwnd_hex(w)),
    };
    let mut pid = 0u32;
    // SAFETY: out-pointer to a local.
    let tid = unsafe { GetWindowThreadProcessId(lv, Some(&mut pid)) };

    println!("Progman           {}", hwnd_hex(d.progman));
    println!(
        "WorkerW           {}",
        d.workerw().map_or_else(|| "(none)".to_owned(), hwnd_hex)
    );
    println!("DefView host      {host}");
    println!("SHELLDLL_DefView  {}", hwnd_hex(d.defview));
    println!("SysListView32     {}", hwnd_hex(lv));
    println!("Owner             pid {pid}, thread {tid}");
    // SAFETY: plain window query; works across processes.
    let style = unsafe { GetWindowLongPtrW(lv, GWL_STYLE) } as u32;
    let ex_style = send_timeout(lv, LVM_GETEXTENDEDLISTVIEWSTYLE, 0, 0, SEND_TIMEOUT_MS)? as u32;
    println!(
        "Styles            {style:#010x}, LVS_EX {ex_style:#010x} (double buffer: {})",
        ex_style & LVS_EX_DOUBLEBUFFER != 0
    );
    println!("DPI awareness     {}", awareness_name(lv));
    print_monitors();

    let count = send_timeout(lv, LVM_GETITEMCOUNT, 0, 0, SEND_TIMEOUT_MS)?;
    let mut origin = POINT::default();
    // SAFETY: out-pointer to a local.
    let _ = unsafe { ClientToScreen(lv, &mut origin) };
    println!("Item count        {count}");
    println!("Client origin     ({}, {}) on screen", origin.x, origin.y);
    println!();
    println!(
        "{:>4}  {:<26} {:<26} {:>9}  name",
        "#", "client rect (l,t)-(r,b)", "screen rect", "size"
    );

    let block = RemoteBlock::alloc(pid).context("allocating a buffer in Explorer for item queries")?;
    for i in 0..count {
        match read_item(lv, &block, i) {
            Ok(ItemInfo { rect: r, name }) => println!(
                "{i:>4}  {:<26} {:<26} {:>9}  {name}",
                format!("({},{})-({},{})", r.left, r.top, r.right, r.bottom),
                format!(
                    "({},{})-({},{})",
                    r.left + origin.x,
                    r.top + origin.y,
                    r.right + origin.x,
                    r.bottom + origin.y
                ),
                format!("{}x{}", r.right - r.left, r.bottom - r.top),
            ),
            Err(e) => println!("{i:>4}  error: {e:#}"),
        }
    }
    Ok(())
}
