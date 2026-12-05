//! `playground.exe`: a window with its own icon-view ListView and 40 dummy items, driven by the same engine the hook
//! runs inside Explorer. Never touches Explorer.
//!
//! The ListView uses the desktop's extended styles (double buffering, transparent background), and the parent paints
//! a high-contrast checkerboard as "wallpaper", so a misaligned fade blend shows up as visible seams.

use std::cell::Cell;

use clap::Parser;
use flashlight_core::Config;
use flashlight_win::engine::{self, AttachOptions};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HDC, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    ICC_LISTVIEW_CLASSES, ILC_COLOR32, ILC_MASK, INITCOMMONCONTROLSEX, ImageList_Create, ImageList_ReplaceIcon,
    InitCommonControlsEx, LVIF_IMAGE, LVIF_TEXT, LVIS_SELECTED, LVITEMW, LVM_INSERTITEMW, LVM_SETBKCOLOR,
    LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETIMAGELIST, LVM_SETITEMSTATE, LVM_SETTEXTBKCOLOR, LVM_SETTEXTCOLOR,
    LVN_KEYDOWN, LVS_AUTOARRANGE, LVS_EDITLABELS, LVS_EX_DOUBLEBUFFER, LVS_EX_TRANSPARENTBKGND,
    LVS_EX_TRANSPARENTSHADOWTEXT, LVS_ICON, LVSIL_NORMAL, NMHDR, NMLVKEYDOWN, WC_LISTVIEWW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
use windows::Win32::UI::Shell::{
    SHGSI_ICON, SHGSI_LARGEICON, SHGetStockIconInfo, SHSTOCKICONID, SHSTOCKICONINFO, SIID_APPLICATION, SIID_AUDIOFILES,
    SIID_DOCNOASSOC, SIID_DRIVEFIXED, SIID_FOLDER, SIID_IMAGEFILES, SIID_RECYCLER, SIID_ZIPFILE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, HMENU, IDC_ARROW,
    LoadCursorW, MSG, MoveWindow, PostQuitMessage, RegisterClassW, SendMessageW, TranslateMessage, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_DESTROY, WM_ERASEBKGND, WM_NOTIFY, WM_PAINT, WM_PRINTCLIENT, WM_SIZE, WNDCLASSW, WS_CHILD,
    WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{PWSTR, Result, w};

/// Test window with 40 dummy icons, driven by the same engine the hook runs inside Explorer.
#[derive(Parser)]
#[command(name = "playground")]
struct Args {
    /// Flashlight radius in pixels
    #[arg(long, default_value_t = Config::default().radius_px)]
    radius: u32,
    /// Opacity of icons away from the cursor, 0-100
    #[arg(long, default_value_t = Config::default().idle_opacity_pct)]
    idle_opacity: u32,
    /// Fade-in duration in ms
    #[arg(long, default_value_t = Config::default().fade_in_ms)]
    fade_in: u32,
    /// Fade-out duration in ms
    #[arg(long, default_value_t = Config::default().fade_out_ms)]
    fade_out: u32,
    /// Frames per second while icons fade
    #[arg(long, default_value_t = Config::default().fade_fps)]
    fade_fps: u32,
    /// Fade out after the mouse rests this long in ms; 0 = never
    #[arg(long, default_value_t = Config::default().hide_after_idle_ms)]
    idle_ms: u32,
    /// Hard on/off instead of fading
    #[arg(long)]
    no_fade: bool,
}

impl Args {
    fn config(&self) -> Config {
        Config {
            radius_px: self.radius,
            idle_opacity_pct: self.idle_opacity,
            fade_in_ms: self.fade_in,
            fade_out_ms: self.fade_out,
            fade_fps: self.fade_fps,
            hide_after_idle_ms: self.idle_ms,
            fade: !self.no_fade,
            ..Config::default()
        }
        .sanitized()
    }
}

const ITEM_COUNT: usize = 40;
const LISTVIEW_ID: usize = 1;
const TILE: i32 = 24;
/// COLORREF is 0x00BBGGRR.
const TEXT: u32 = 0x00FF_FFFF;
const CLR_NONE: u32 = 0xFFFF_FFFF;

thread_local! {
    static LISTVIEW: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
}

/// Checkerboard with colours that drift across the window, so every tile differs from its neighbours.
fn paint_wallpaper(hwnd: HWND, hdc: HDC) {
    let mut rc = RECT::default();
    // SAFETY: out-pointer to a local.
    let _ = unsafe { GetClientRect(hwnd, &mut rc) };
    for row in 0..=rc.bottom / TILE {
        for col in 0..=rc.right / TILE {
            let (c, r) = (col as u32, row as u32);
            let rgb = if (col + row) % 2 == 0 {
                (40 + (c * 7) % 120, 30 + (r * 11) % 90, 90 + (c * 3 + r * 5) % 120)
            } else {
                (200 - (r * 5) % 90, 140 + (c * 9) % 100, 40 + (r * 13) % 80)
            };
            let colour = COLORREF(rgb.0 | (rgb.1 << 8) | (rgb.2 << 16));
            let tile = RECT {
                left: col * TILE,
                top: row * TILE,
                right: (col + 1) * TILE,
                bottom: (row + 1) * TILE,
            };
            // SAFETY: brush created and deleted here; hdc is valid for this paint.
            unsafe {
                let brush = CreateSolidBrush(colour);
                FillRect(hdc, &tile, brush);
                let _ = DeleteObject(brush.into());
            }
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let lv = LISTVIEW.with(Cell::get);
    match msg {
        WM_SIZE if !lv.0.is_null() => {
            let (w, h) = (i32::from(lp.0 as u16), i32::from((lp.0 >> 16) as u16));
            // SAFETY: child window of this thread.
            let _ = unsafe { MoveWindow(lv, 0, 0, w, h, true) };
            LRESULT(0)
        }
        // The ListView (LVS_EX_TRANSPARENTBKGND) asks for its background with WM_PRINTCLIENT, like the desktop does.
        WM_PRINTCLIENT => {
            paint_wallpaper(hwnd, HDC(wp.0 as *mut _));
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: standard paint cycle.
            unsafe {
                let hdc = BeginPaint(hwnd, &mut ps);
                paint_wallpaper(hwnd, hdc);
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        // A plain ListView has no Ctrl+A; Explorer adds it, so the playground does too.
        WM_NOTIFY if !lv.0.is_null() => {
            // SAFETY: WM_NOTIFY carries an NMHDR; LVN_KEYDOWN carries a packed NMLVKEYDOWN, read unaligned.
            unsafe {
                let hdr = &*(lp.0 as *const NMHDR);
                if hdr.hwndFrom == lv && hdr.code == LVN_KEYDOWN {
                    let vk = std::ptr::addr_of!((*(lp.0 as *const NMLVKEYDOWN)).wVKey).read_unaligned();
                    if vk == u16::from(b'A') && GetKeyState(i32::from(VK_CONTROL.0)) < 0 {
                        let all = LVITEMW {
                            stateMask: LVIS_SELECTED,
                            state: LVIS_SELECTED,
                            ..Default::default()
                        };
                        send(lv, LVM_SETITEMSTATE, usize::MAX, &all as *const LVITEMW as isize);
                    }
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if !lv.0.is_null() {
                engine::detach(lv);
            }
            // SAFETY: no preconditions.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: default handling with our own arguments.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn send(lv: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: same-thread SendMessage; pointer arguments are owned by the caller for the call's duration.
    unsafe { SendMessageW(lv, msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))) }.0
}

fn create_listview(parent: HWND, instance: HINSTANCE) -> Result<HWND> {
    let mut rc = RECT::default();
    // SAFETY: out-pointer to a local.
    unsafe { GetClientRect(parent, &mut rc) }?;
    let style = WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WINDOW_STYLE(LVS_ICON | LVS_AUTOARRANGE | LVS_EDITLABELS);
    // SAFETY: standard child-window creation. Named FolderView like the desktop's ListView.
    let lv = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            WC_LISTVIEWW,
            w!("FolderView"),
            style,
            0,
            0,
            rc.right,
            rc.bottom,
            Some(parent),
            Some(HMENU(LISTVIEW_ID as *mut _)),
            Some(instance),
            None,
        )
    }?;
    let ex = LVS_EX_DOUBLEBUFFER | LVS_EX_TRANSPARENTBKGND | LVS_EX_TRANSPARENTSHADOWTEXT;
    send(lv, LVM_SETEXTENDEDLISTVIEWSTYLE, ex as usize, ex as isize);
    send(lv, LVM_SETBKCOLOR, 0, CLR_NONE as isize);
    send(lv, LVM_SETTEXTCOLOR, 0, TEXT as isize);
    send(lv, LVM_SETTEXTBKCOLOR, 0, CLR_NONE as isize);
    Ok(lv)
}

fn fill_items(lv: HWND) {
    let stock: [SHSTOCKICONID; 8] = [
        SIID_FOLDER,
        SIID_DOCNOASSOC,
        SIID_APPLICATION,
        SIID_RECYCLER,
        SIID_DRIVEFIXED,
        SIID_IMAGEFILES,
        SIID_AUDIOFILES,
        SIID_ZIPFILE,
    ];
    // SAFETY: plain image-list creation; ownership passes to the ListView.
    let images = unsafe { ImageList_Create(32, 32, ILC_COLOR32 | ILC_MASK, stock.len() as i32, 0) };
    let mut icon_count = 0;
    for id in stock {
        let mut info = SHSTOCKICONINFO {
            cbSize: size_of::<SHSTOCKICONINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` is initialised with its size.
        if unsafe { SHGetStockIconInfo(id, SHGSI_ICON | SHGSI_LARGEICON, &mut info) }.is_ok()
            // SAFETY: the image list copies the icon.
            && unsafe { ImageList_ReplaceIcon(images, -1, info.hIcon) } >= 0
        {
            icon_count += 1;
        }
    }
    send(lv, LVM_SETIMAGELIST, LVSIL_NORMAL as usize, images.0);

    for i in 0..ITEM_COUNT {
        let mut text: Vec<u16> = format!("Item {}", i + 1).encode_utf16().chain([0]).collect();
        let item = LVITEMW {
            mask: LVIF_TEXT | LVIF_IMAGE,
            iItem: i as i32,
            pszText: PWSTR(text.as_mut_ptr()),
            iImage: if icon_count > 0 { (i % icon_count) as i32 } else { -1 },
            ..Default::default()
        };
        send(lv, LVM_INSERTITEMW, 0, &item as *const LVITEMW as isize);
    }
}

fn main() -> Result<()> {
    let config = Args::parse().config();
    let icc = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_LISTVIEW_CLASSES,
    };
    // SAFETY: struct initialised with its size.
    let _ = unsafe { InitCommonControlsEx(&icc) };

    // SAFETY: handle of our own executable.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }?.into();
    let class = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: instance,
        lpszClassName: w!("DesktopFlashlightPlayground"),
        // SAFETY: system cursor.
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }?,
        ..Default::default()
    };
    // SAFETY: class struct is fully initialised.
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err(windows::core::Error::from_thread());
    }
    // SAFETY: standard top-level window creation.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("DesktopFlashlightPlayground"),
            w!("Desktop Flashlight playground"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1000,
            700,
            None,
            None,
            Some(instance),
            None,
        )
    }?;

    let lv = create_listview(hwnd, instance)?;
    fill_items(lv);
    LISTVIEW.with(|c| c.set(lv));

    let opts = AttachOptions {
        config,
        controller: None,
        expected_parent_class: None,
    };
    if let Err(e) = engine::attach(lv, opts) {
        eprintln!("attach failed: {e}");
        std::process::exit(1);
    }
    println!("Attached with {config:?}. Move the mouse over the window; close it to quit.");
    let mut msg = MSG::default();
    // SAFETY: standard message loop; GetMessageW returns -1 on error, 0 on WM_QUIT.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        // SAFETY: `msg` was filled by GetMessageW.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
