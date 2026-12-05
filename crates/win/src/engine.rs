//! The flashlight session: subclasses a ListView and its parent and decides, item by item, whether it is drawn.
//!
//! Used unchanged by the hook DLL (inside Explorer) and by the playground (own ListView), so the playground exercises
//! exactly the code Explorer runs.
//!
//! Invariants:
//! - Every callback runs on the ListView's UI thread; state lives in a `thread_local!` `RefCell`.
//! - No `RefCell` borrow is held while calling into the ListView, `DefSubclassProc` or `UpdateWindow`, because those
//!   re-enter the subclass procs.
//! - Every subclass proc body runs inside `catch_unwind`. A caught panic sets [`DISABLED`]; from then on the procs
//!   only forward (and still honour DETACH), so every icon is drawn normally.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use flashlight_core::draw::{OPAQUE, is_idle};
use flashlight_core::fade::{FadeParams, Fader};
use flashlight_core::{Config, Point, Rect};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Gdi::{HDC, InvalidateRect, ScreenToClient, UpdateWindow};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::Controls::{
    CDDS_ITEMPOSTPAINT, CDRF_NOTIFYPOSTPAINT, CDRF_SKIPDEFAULT, LVIF_STATE, LVIS_SELECTED, LVN_BEGINDRAG,
    LVN_BEGINLABELEDITW, LVN_BEGINRDRAG, LVN_DELETEALLITEMS, LVN_DELETEITEM, LVN_ENDLABELEDITW, LVN_INSERTITEM,
    LVN_ITEMCHANGED, LVN_ODSTATECHANGED, NM_CUSTOMDRAW, NMHDR, NMLISTVIEW, NMLVCUSTOMDRAW, WM_MOUSELEAVE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetParent, GetPropW, KillTimer, RemovePropW, SetPropW, SetTimer, WM_KILLFOCUS, WM_MOUSEMOVE,
    WM_NCDESTROY, WM_NOTIFY, WM_SETFOCUS, WM_TIMER, WindowFromPoint,
};
use windows::core::Owned;

use crate::blend::Snapshot;
use crate::dlog;
use crate::draw::{CustomDrawHandler, DRAW_MARGIN, DrawResult};
use crate::messages::{ANIM_TIMER_ID, ATTACHED_PROP, SUBCLASS_ID, WATCHDOG_INTERVAL_MS, WATCHDOG_TIMER_ID, messages};
use crate::shared_config::read_shared_config;
use crate::wide::{class_name, hwnd_hex};
use crate::{dpi, listview};

/// Poll interval for "mouse button released" while a drag runs.
const DRAG_POLL_MS: u32 = 50;

/// Set after a caught panic. Process-wide and permanent for this DLL instance.
static DISABLED: AtomicBool = AtomicBool::new(false);

/// A background snapshot taken at ITEMPREPAINT, waiting for the item's ITEMPOSTPAINT.
#[derive(Clone, Copy, Debug)]
struct PendingBlend {
    item: usize,
    hdc: HDC,
    rect: Rect,
    alpha: u8,
}

struct Session {
    listview: HWND,
    parent: HWND,
    config: Config,
    /// Cursor in ListView client coordinates; `None` when it is not over the ListView.
    cursor: Option<Point>,
    /// When the cursor last changed position (spurious same-position WM_MOUSEMOVEs do not count).
    last_move: Option<Instant>,
    /// The idle state the current fade targets were computed with.
    idle_applied: bool,
    tracking_leave: bool,
    dragging: bool,
    /// Current and target alpha per item index.
    fader: Fader,
    /// Time of the last fade step; `None` while nothing animates.
    last_step: Option<Instant>,
    /// When targets were last recomputed. Mouse moves refresh at most once per frame; the rest are coalesced into
    /// the next animation tick, so high-polling-rate mice cost no more than a 60 Hz one.
    last_refresh: Option<Instant>,
    /// Interval of the running animation timer, if any.
    timer_ms: Option<u32>,
    snapshot: Snapshot,
    pending_blend: Option<PendingBlend>,
    /// Selection, rename or item changes arrived; targets are recomputed on the next animation tick, coalescing
    /// bursts such as Ctrl+A.
    needs_refresh: bool,
    /// `config.radius_px` scaled to the DPI of the monitor under the cursor (physical pixels).
    radius_px: u32,
    /// Controller process (SYNCHRONIZE); when it exits, the watchdog detaches.
    controller: Option<Owned<HANDLE>>,
}

impl Session {
    fn handler(&self) -> CustomDrawHandler {
        CustomDrawHandler {
            listview: self.listview,
            config: self.config,
            dragging: self.dragging,
            radius_px: self.radius_px,
        }
    }

    fn ms_since_last_move(&self) -> Option<u64> {
        self.last_move
            .map(|t| u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX))
    }

    fn is_idle_now(&self) -> bool {
        self.cursor.is_some() && is_idle(&self.config, self.ms_since_last_move())
    }

    /// Milliseconds until the resting cursor turns idle, if that countdown is running.
    fn idle_countdown_ms(&self) -> Option<u32> {
        let hide = u64::from(self.config.hide_after_idle_ms);
        if self.cursor.is_none() || hide == 0 || self.idle_applied {
            return None;
        }
        let since = self.ms_since_last_move()?;
        Some(hide.saturating_sub(since).clamp(1, hide) as u32)
    }

    /// The animation-timer interval this session needs now.
    fn wanted_timer_ms(&self) -> Option<u32> {
        if self.needs_refresh || self.fader.is_animating() {
            Some(self.config.frame_ms())
        } else if self.dragging {
            Some(DRAG_POLL_MS)
        } else {
            self.idle_countdown_ms()
        }
    }
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

/// Runs `f` on this thread's session, if there is one and it is not already borrowed.
fn with_session<R>(f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    SESSION
        .try_with(|cell| {
            let mut guard = cell.try_borrow_mut().ok()?;
            guard.as_mut().map(f)
        })
        .ok()
        .flatten()
}

pub struct AttachOptions {
    pub config: Config,
    /// Controller process opened with `SYNCHRONIZE`. When given, a watchdog detaches as soon as it exits.
    pub controller: Option<Owned<HANDLE>>,
    /// Required class of the ListView's parent (`SHELLDLL_DefView` inside Explorer).
    pub expected_parent_class: Option<&'static str>,
}

#[derive(Debug)]
pub enum AttachError {
    Disabled,
    AlreadyAttached,
    MessagesUnavailable,
    NotListView(String),
    NoParent,
    UnexpectedParent(String),
    PropertyPresent,
    Subclass(&'static str),
    SetProperty,
    Timer,
}

impl std::fmt::Display for AttachError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Disabled => write!(f, "flashlight disabled after an earlier panic"),
            Self::AlreadyAttached => write!(f, "this thread already has an attached ListView"),
            Self::MessagesUnavailable => write!(f, "RegisterWindowMessageW failed"),
            Self::NotListView(c) => write!(f, "window class is {c:?}, not SysListView32"),
            Self::NoParent => write!(f, "ListView has no parent"),
            Self::UnexpectedParent(c) => write!(f, "parent class is {c:?}"),
            Self::PropertyPresent => write!(f, "ListView already carries the DesktopFlashlight.Attached property"),
            Self::Subclass(which) => write!(f, "SetWindowSubclass failed on the {which}"),
            Self::SetProperty => write!(f, "SetPropW failed"),
            Self::Timer => write!(f, "SetTimer for the watchdog failed"),
        }
    }
}

impl std::error::Error for AttachError {}

pub fn is_disabled() -> bool {
    DISABLED.load(Ordering::SeqCst)
}

/// True if this thread has a session (or its state is currently borrowed, which also means one exists).
pub fn is_attached() -> bool {
    SESSION
        .try_with(|cell| cell.try_borrow().map(|s| s.is_some()).unwrap_or(true))
        .unwrap_or(false)
}

/// Stops all flashlight behaviour after a caught panic and redraws every icon.
pub fn disable(context: &str) {
    if !DISABLED.swap(true, Ordering::SeqCst) {
        dlog!("panic in {context}: flashlight disabled, every icon is drawn normally until this DLL is reloaded");
    }
    let lv = SESSION
        .try_with(|cell| cell.try_borrow().ok().and_then(|s| s.as_ref().map(|s| s.listview)))
        .ok()
        .flatten();
    if let Some(lv) = lv {
        // A drag-poll timer would otherwise fire into Explorer's ListView forever.
        // SAFETY: same-thread window; the timer is ours.
        let _ = unsafe { KillTimer(Some(lv), ANIM_TIMER_ID) };
        invalidate(lv, None);
    }
}

/// Routes panic messages to the debug log. Call once from the DLL before the first attach.
pub fn install_panic_logger() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            crate::log::log(&format!("panic: {info}"));
        }));
    });
}

/// Cheap checks that `lv` can be attached, without changing anything. Returns the ListView's parent.
pub fn precheck(lv: HWND, expected_parent_class: Option<&str>) -> Result<HWND, AttachError> {
    if is_disabled() {
        return Err(AttachError::Disabled);
    }
    if is_attached() {
        return Err(AttachError::AlreadyAttached);
    }
    if messages().is_none() {
        return Err(AttachError::MessagesUnavailable);
    }
    let class = class_name(lv);
    if class != "SysListView32" {
        return Err(AttachError::NotListView(class));
    }
    // SAFETY: plain window query.
    let parent = unsafe { GetParent(lv) }.map_err(|_| AttachError::NoParent)?;
    if let Some(expected) = expected_parent_class {
        let pc = class_name(parent);
        if pc != expected {
            return Err(AttachError::UnexpectedParent(pc));
        }
    }
    // SAFETY: plain window query with a static property name.
    if !unsafe { GetPropW(lv, ATTACHED_PROP) }.0.is_null() {
        return Err(AttachError::PropertyPresent);
    }
    Ok(parent)
}

/// Subclasses `listview` and its parent and starts hiding icons away from the cursor.
pub fn attach(lv: HWND, opts: AttachOptions) -> Result<(), AttachError> {
    let parent = precheck(lv, opts.expected_parent_class)?;

    let watchdog = opts.controller.is_some();
    SESSION.with(|cell| {
        *cell.borrow_mut() = Some(Session {
            listview: lv,
            parent,
            config: opts.config.sanitized(),
            cursor: None,
            last_move: None,
            idle_applied: false,
            tracking_leave: false,
            dragging: false,
            fader: Fader::default(),
            last_step: None,
            last_refresh: None,
            timer_ms: None,
            snapshot: Snapshot::default(),
            pending_blend: None,
            needs_refresh: false,
            radius_px: opts.config.sanitized().radius_px,
            controller: opts.controller,
        });
    });

    // SAFETY: both windows belong to this thread; the procs stay valid while the module is loaded.
    unsafe {
        if !SetWindowSubclass(parent, Some(parent_proc), SUBCLASS_ID, 0).as_bool() {
            SESSION.with(|cell| cell.borrow_mut().take());
            return Err(AttachError::Subclass("parent"));
        }
        if !SetWindowSubclass(lv, Some(listview_proc), SUBCLASS_ID, 0).as_bool() {
            let _ = RemoveWindowSubclass(parent, Some(parent_proc), SUBCLASS_ID);
            SESSION.with(|cell| cell.borrow_mut().take());
            return Err(AttachError::Subclass("ListView"));
        }
        if SetPropW(lv, ATTACHED_PROP, Some(HANDLE(std::ptr::without_provenance_mut(1)))).is_err() {
            detach(lv);
            return Err(AttachError::SetProperty);
        }
        // Without the watchdog a killed controller would leave icons hidden, so it is mandatory when requested.
        if watchdog && SetTimer(Some(lv), WATCHDOG_TIMER_ID, WATCHDOG_INTERVAL_MS, None) == 0 {
            detach(lv);
            return Err(AttachError::Timer);
        }
    }

    sync_cursor(lv);
    refresh(lv, true, false);
    dlog!(
        "attached to ListView {} (parent {} {:?}), config {:?}",
        hwnd_hex(lv),
        hwnd_hex(parent),
        class_name(parent),
        opts.config
    );
    Ok(())
}

/// Removes both subclasses, timers and the property, and redraws every icon. Safe to call more than once.
pub fn detach(lv: HWND) {
    let session = SESSION
        .try_with(|cell| cell.try_borrow_mut().ok().and_then(|mut s| s.take()))
        .ok()
        .flatten();
    // SAFETY: plain window query.
    let parent = session
        .as_ref()
        .map(|s| s.parent)
        .or_else(|| unsafe { GetParent(lv) }.ok());
    // SAFETY: all calls tolerate windows or timers that no longer exist.
    unsafe {
        let _ = KillTimer(Some(lv), ANIM_TIMER_ID);
        let _ = KillTimer(Some(lv), WATCHDOG_TIMER_ID);
        if let Some(p) = parent {
            let _ = RemoveWindowSubclass(p, Some(parent_proc), SUBCLASS_ID);
        }
        let _ = RemoveWindowSubclass(lv, Some(listview_proc), SUBCLASS_ID);
        let _ = RemovePropW(lv, ATTACHED_PROP);
    }
    // Closes the controller handle.
    drop(session);
    invalidate(lv, None);
    dlog!("detached from ListView {}", hwnd_hex(lv));
}

// ---- subclass procs -------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum After {
    Nothing,
    /// LVN_BEGINDRAG was forwarded (the drag may already be over).
    DragForwarded(HWND),
    /// The item was drawn at ITEMPOSTPAINT; blend the snapshot back over it.
    Blend(HDC, PendingBlend),
}

#[derive(Clone, Copy)]
enum Action {
    Handled(LRESULT),
    Forward { or_flags: u32, after: After },
}

const FORWARD: Action = Action::Forward {
    or_flags: 0,
    after: After::Nothing,
};

/// Runs `f`, turning a panic into [`disable`] plus `fallback`.
fn guard<R>(context: &str, fallback: R, f: impl FnOnce() -> R) -> R {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => {
            disable(context);
            fallback
        }
    }
}

/// Carries out `action`. The forward happens outside `catch_unwind` so a panic can never forward a message twice.
fn complete(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, action: Action) -> LRESULT {
    match action {
        Action::Handled(r) => r,
        Action::Forward { or_flags, after } => {
            // SAFETY: called from inside a subclass proc with its own arguments.
            let r = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
            if !is_disabled() {
                match after {
                    After::Nothing => {}
                    After::DragForwarded(lv) => guard("drag end", (), || after_drag_forwarded(lv)),
                    // Blend after Explorer's own ITEMPOSTPAINT work, so everything it drew for the item fades.
                    After::Blend(hdc, p) => guard("blend", (), || {
                        with_session(|s| s.snapshot.blend_back(hdc, p.rect, p.alpha));
                    }),
                }
            }
            LRESULT(r.0 | or_flags as isize)
        }
    }
}

unsafe extern "system" fn listview_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _ref: usize,
) -> LRESULT {
    let action = if is_disabled() {
        guard("ListView proc (disabled)", FORWARD, || disabled_listview(hwnd, msg, wp))
    } else {
        guard("ListView proc", FORWARD, || listview_inner(hwnd, msg, wp, lp))
    };
    complete(hwnd, msg, wp, lp, action)
}

unsafe extern "system" fn parent_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _ref: usize,
) -> LRESULT {
    let action = if is_disabled() {
        FORWARD
    } else {
        guard("parent proc", FORWARD, || parent_inner(msg, lp))
    };
    complete(hwnd, msg, wp, lp, action)
}

/// After a panic: forward everything, but still let the controller, the watchdog or window destruction remove the
/// subclasses, and keep our own timers away from the ListView.
fn disabled_listview(lv: HWND, msg: u32, wp: WPARAM) -> Action {
    if messages().is_some_and(|m| m.detach == msg) {
        detach(lv);
        return Action::Handled(LRESULT(1));
    }
    match msg {
        WM_NCDESTROY => detach(lv),
        WM_TIMER if wp.0 == WATCHDOG_TIMER_ID => {
            on_watchdog(lv);
            return Action::Handled(LRESULT(0));
        }
        WM_TIMER if wp.0 == ANIM_TIMER_ID => {
            // SAFETY: same-thread window; the timer is ours.
            let _ = unsafe { KillTimer(Some(lv), ANIM_TIMER_ID) };
            return Action::Handled(LRESULT(0));
        }
        _ => {}
    }
    FORWARD
}

fn listview_inner(lv: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Action {
    let Some(m) = messages() else {
        return FORWARD;
    };
    if msg == m.detach {
        detach(lv);
        return Action::Handled(LRESULT(1));
    }
    if msg == m.reload {
        on_reload(lv);
        return Action::Handled(LRESULT(1));
    }
    match msg {
        WM_MOUSEMOVE => on_mouse_move(lv, lp),
        WM_MOUSELEAVE => on_mouse_leave(lv),
        // Activation moved to or from the desktop: selected icons are only forced visible while it is active.
        WM_SETFOCUS | WM_KILLFOCUS => request_refresh(lv),
        WM_TIMER if wp.0 == ANIM_TIMER_ID => {
            on_anim_timer(lv);
            return Action::Handled(LRESULT(0));
        }
        WM_TIMER if wp.0 == WATCHDOG_TIMER_ID => {
            on_watchdog(lv);
            return Action::Handled(LRESULT(0));
        }
        WM_NCDESTROY => detach(lv),
        _ => {}
    }
    FORWARD
}

fn parent_inner(msg: u32, lp: LPARAM) -> Action {
    if msg != WM_NOTIFY || lp.0 == 0 {
        return FORWARD;
    }
    // SAFETY: WM_NOTIFY always carries an NMHDR.
    let hdr = unsafe { &*(lp.0 as *const NMHDR) };
    let Some((handler, cursor, idle)) = with_session(|s| (s.handler(), s.cursor, s.idle_applied)) else {
        return FORWARD;
    };
    let lv = handler.listview;
    if hdr.hwndFrom != lv {
        return FORWARD;
    }
    // SAFETY: only read for LVN_* codes, which carry an NMLISTVIEW.
    let item_of = || unsafe { (*(lp.0 as *const NMLISTVIEW)).iItem };
    match hdr.code {
        NM_CUSTOMDRAW => {
            // SAFETY: a ListView's NM_CUSTOMDRAW carries an NMLVCUSTOMDRAW.
            let cd = unsafe { &*(lp.0 as *const NMLVCUSTOMDRAW) };
            on_custom_draw(&handler, cd, cursor, idle)
        }
        LVN_BEGINDRAG | LVN_BEGINRDRAG => {
            on_begin_drag(lv);
            Action::Forward {
                or_flags: 0,
                after: After::DragForwarded(lv),
            }
        }
        LVN_DELETEALLITEMS => {
            with_session(|s| s.fader.clear());
            FORWARD
        }
        // Keep per-item fade state attached to its item when indices shift.
        LVN_INSERTITEM => {
            let item = item_of();
            with_session(|s| s.fader.insert(item as usize));
            request_refresh(lv);
            FORWARD
        }
        LVN_DELETEITEM => {
            let item = item_of();
            with_session(|s| s.fader.remove(item as usize));
            request_refresh(lv);
            FORWARD
        }
        // Selection and rename change which items are forced visible, without any mouse movement. Other state
        // changes (overlays, cut, drop highlight while dragging) do not affect visibility.
        LVN_ITEMCHANGED => {
            // SAFETY: LVN_ITEMCHANGED carries an NMLISTVIEW.
            let nm = unsafe { &*(lp.0 as *const NMLISTVIEW) };
            let selection_changed = (nm.uNewState ^ nm.uOldState) & LVIS_SELECTED.0 != 0;
            if nm.uChanged.0 & LVIF_STATE.0 != 0 && (selection_changed || nm.iItem == -1) {
                request_refresh(lv);
            }
            FORWARD
        }
        // The desktop ListView is owner-data (LVS_OWNERDATA): range selection (Shift+arrows) arrives here, not as
        // LVN_ITEMCHANGED.
        LVN_BEGINLABELEDITW | LVN_ENDLABELEDITW | LVN_ODSTATECHANGED => {
            request_refresh(lv);
            FORWARD
        }
        _ => FORWARD,
    }
}

fn on_custom_draw(handler: &CustomDrawHandler, cd: &NMLVCUSTOMDRAW, cursor: Option<Point>, idle: bool) -> Action {
    let item = cd.nmcd.dwItemSpec;
    let hdc = cd.nmcd.hdc;
    if cd.nmcd.dwDrawStage == CDDS_ITEMPOSTPAINT {
        let pending = with_session(|s| s.pending_blend.take_if(|p| p.item == item && p.hdc == hdc)).flatten();
        return Action::Forward {
            or_flags: 0,
            after: pending.map_or(After::Nothing, |p| After::Blend(hdc, p)),
        };
    }
    // A snapshot whose post-paint never came (e.g. Explorer skipped the item) must not leak into a later frame.
    with_session(|s| s.pending_blend = None);
    let result = handler.handle(cd, |i| {
        // The fader knows the animated alpha; an item it has not seen yet gets its target directly.
        with_session(|s| s.fader.current(i))
            .flatten()
            .unwrap_or_else(|| handler.target_of(i, cursor, idle))
    });
    match result {
        DrawResult::Skip => Action::Handled(LRESULT(CDRF_SKIPDEFAULT as isize)),
        DrawResult::Forward { or_flags } => Action::Forward {
            or_flags,
            after: After::Nothing,
        },
        DrawResult::Blend { alpha } => {
            // Snapshot the background now; if that fails the item is drawn fully.
            let captured = listview::item_rect(handler.listview, item).is_some_and(|r| {
                let rect = r.inflated(DRAW_MARGIN);
                with_session(|s| {
                    let ok = s.snapshot.capture(hdc, rect);
                    s.pending_blend = ok.then_some(PendingBlend { item, hdc, rect, alpha });
                    ok
                })
                .unwrap_or(false)
            });
            Action::Forward {
                or_flags: if captured { CDRF_NOTIFYPOSTPAINT } else { 0 },
                after: After::Nothing,
            }
        }
    }
}

// ---- event handlers -------------------------------------------------------------------------------------------

fn on_mouse_move(lv: HWND, lp: LPARAM) {
    // GET_X_LPARAM / GET_Y_LPARAM: signed, because coordinates can be negative on multi-monitor setups.
    let p = Point::new(lp.0 as u16 as i16 as i32, (lp.0 >> 16) as u16 as i16 as i32);
    let Some((moved, start_tracking, refresh_now)) = with_session(|s| {
        // Windows also sends WM_MOUSEMOVE when windows change under a still cursor; that must not end idle.
        let moved = s.cursor != Some(p);
        if moved {
            s.cursor = Some(p);
            s.last_move = Some(Instant::now());
        }
        let frame = Duration::from_millis(s.config.frame_ms().into());
        let refresh_now = moved && s.last_refresh.is_none_or(|t| t.elapsed() >= frame);
        if moved && !refresh_now {
            s.needs_refresh = true;
        }
        (moved, !std::mem::replace(&mut s.tracking_leave, true), refresh_now)
    }) else {
        return;
    };
    if start_tracking {
        track_leave(lv);
    }
    if refresh_now {
        refresh(lv, false, false);
    } else if moved {
        schedule(lv, false);
    }
}

fn on_mouse_leave(lv: HWND) {
    with_session(|s| {
        s.cursor = None;
        s.tracking_leave = false;
    });
    refresh(lv, false, false);
}

fn on_begin_drag(lv: HWND) {
    with_session(|s| s.dragging = true);
    // Draw every icon at once, before Explorer enters its drag loop, so drop targets are visible.
    refresh(lv, true, true);
    // SAFETY: same-thread window.
    let _ = unsafe { UpdateWindow(lv) };
}

fn after_drag_forwarded(lv: HWND) {
    // Explorer's drag loop pumps messages, so a DETACH may already have ended the session.
    if !is_attached() {
        return;
    }
    if mouse_buttons_down() {
        schedule(lv, false);
    } else {
        end_drag(lv);
    }
}

fn end_drag(lv: HWND) {
    with_session(|s| s.dragging = false);
    sync_cursor(lv);
    refresh(lv, true, false);
}

fn on_anim_timer(lv: HWND) {
    // WM_TIMER timers repeat until killed. Treat every tick as one-shot; `schedule(.., true)` below re-arms the timer
    // only if something still needs it, so Explorer is not woken while the mouse is still.
    // SAFETY: same-thread window; the timer is ours.
    let _ = unsafe { KillTimer(Some(lv), ANIM_TIMER_ID) };
    let Some((dragging, idle_changed, needs_refresh)) = with_session(|s| {
        s.timer_ms = None;
        (s.dragging, s.is_idle_now() != s.idle_applied, s.needs_refresh)
    }) else {
        return;
    };
    if dragging && !mouse_buttons_down() {
        end_drag(lv);
    } else if idle_changed || needs_refresh {
        refresh(lv, false, false);
    }
    step_fades(lv);
    schedule(lv, true);
}

fn on_watchdog(lv: HWND) {
    let controller_gone = with_session(|s| {
        s.controller
            .as_ref()
            // SAFETY: zero-timeout wait on a handle we own.
            .is_some_and(|h| unsafe { WaitForSingleObject(**h, 0) } == WAIT_OBJECT_0)
    })
    .unwrap_or(false);
    if controller_gone {
        dlog!("controller process exited; detaching");
        detach(lv);
    }
}

fn on_reload(lv: HWND) {
    let config = read_shared_config()
        .map_err(|e| e.to_string())
        .and_then(|shared| shared.config().map_err(|e| e.to_string()));
    match config {
        Ok(config) => {
            with_session(|s| s.config = config);
            refresh(lv, true, false);
            dlog!("reloaded config {config:?}");
        }
        Err(e) => dlog!("reload failed, keeping previous settings: {e}"),
    }
}

// ---- helpers --------------------------------------------------------------------------------------------------

/// Recomputes every item's target alpha. Items whose drawn alpha changes at once are invalidated (everything if
/// `full`); fades are left to the animation timer. `instant` skips fading for this update.
fn refresh(lv: HWND, mut full: bool, instant: bool) {
    let Some((mut handler, cursor, idle, mut params, mut fader)) = with_session(|s| {
        s.needs_refresh = false;
        s.last_refresh = Some(Instant::now());
        s.idle_applied = s.is_idle_now();
        (
            s.handler(),
            s.cursor,
            s.idle_applied,
            FadeParams::from(&s.config),
            std::mem::take(&mut s.fader),
        )
    }) else {
        return;
    };
    if instant {
        params.fade = false;
    }
    // `radius` is in logical pixels; Explorer's coordinates are physical, so scale by the monitor under the cursor.
    if let Some(c) = cursor {
        handler.radius_px = handler.config.radius_for_dpi(dpi::dpi_at(lv, c));
    }
    let count = listview::item_count(lv);
    if fader.len() != count {
        fader.resize(count);
        full = true;
    }
    // Item-independent queries once per refresh instead of once per item.
    let frame = handler.frame();
    for item in 0..count {
        let rect = listview::item_rect(lv, item);
        let target = rect.map_or(OPAQUE, |r| handler.target_for(item, r, cursor, idle, frame));
        if fader.target(item) != Some(target) && fader.set_target(item, target, params) && !full {
            match rect {
                Some(r) => invalidate(lv, Some(r.inflated(DRAW_MARGIN))),
                None => full = true,
            }
        }
    }
    let animating = fader.is_animating();
    with_session(|s| {
        s.fader = fader;
        s.radius_px = handler.radius_px;
        if animating && s.last_step.is_none() {
            s.last_step = Some(Instant::now());
        }
    });
    if full {
        invalidate(lv, None);
    }
    schedule(lv, false);
}

/// Advances all fades by the real time since the last step and invalidates items whose alpha changed.
fn step_fades(lv: HWND) {
    let Some((mut fader, params, elapsed_ms)) = with_session(|s| {
        let now = Instant::now();
        let elapsed = s
            .last_step
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32() * 1000.0);
        s.last_step = Some(now);
        (std::mem::take(&mut s.fader), FadeParams::from(&s.config), elapsed)
    }) else {
        return;
    };
    // The fader is out of the session, so querying the ListView here cannot hit a borrowed RefCell.
    fader.step(elapsed_ms, params, |item| {
        if let Some(r) = listview::item_rect(lv, item) {
            invalidate(lv, Some(r.inflated(DRAW_MARGIN)));
        }
    });
    with_session(|s| {
        s.fader = fader;
        if !s.fader.is_animating() {
            s.last_step = None;
        }
    });
}

/// Arms, re-arms or kills the animation timer. Outside a tick, a running timer is only replaced when a shorter
/// interval is needed; resetting it on every mouse move would starve the animation.
fn schedule(lv: HWND, from_tick: bool) {
    let Some((wanted, running)) = with_session(|s| (s.wanted_timer_ms(), s.timer_ms)) else {
        return;
    };
    let apply = match (wanted, running) {
        (None, None) => false,
        (None, Some(_)) | (Some(_), None) => true,
        (Some(w), Some(r)) => from_tick || w < r,
    };
    if !apply {
        return;
    }
    let armed = match wanted {
        // SAFETY: same-thread window; the timer is ours. Setting an existing ID replaces its interval.
        Some(ms) => (unsafe { SetTimer(Some(lv), ANIM_TIMER_ID, ms, None) } != 0).then_some(ms),
        None => {
            // SAFETY: same-thread window; the timer is ours.
            let _ = unsafe { KillTimer(Some(lv), ANIM_TIMER_ID) };
            None
        }
    };
    with_session(|s| s.timer_ms = armed);
}

/// Asks for a coalesced target refresh on the next animation tick.
fn request_refresh(lv: HWND) {
    with_session(|s| s.needs_refresh = true);
    schedule(lv, false);
}

/// Reads the real cursor position, so state is right before the first WM_MOUSEMOVE arrives.
fn sync_cursor(lv: HWND) {
    let cursor = cursor_over(lv);
    with_session(|s| {
        s.cursor = cursor;
        s.last_move = cursor.map(|_| Instant::now());
        s.tracking_leave = cursor.is_some();
    });
    if cursor.is_some() {
        track_leave(lv);
    }
}

fn cursor_over(lv: HWND) -> Option<Point> {
    let mut p = POINT::default();
    // SAFETY: out-pointer to a local.
    unsafe { GetCursorPos(&mut p) }.ok()?;
    // SAFETY: plain window queries.
    if unsafe { WindowFromPoint(p) } != lv || !unsafe { ScreenToClient(lv, &mut p) }.as_bool() {
        return None;
    }
    Some(Point::new(p.x, p.y))
}

fn track_leave(lv: HWND) {
    let mut tme = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: lv,
        dwHoverTime: 0,
    };
    // SAFETY: the struct is fully initialised and lives for the call.
    let _ = unsafe { TrackMouseEvent(&mut tme) };
}

fn mouse_buttons_down() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .iter()
        // SAFETY: no preconditions. The high bit means "down now".
        .any(|vk| unsafe { GetAsyncKeyState(i32::from(vk.0)) } < 0)
}

fn invalidate(lv: HWND, rect: Option<Rect>) {
    let rc = rect.map(listview::to_win_rect);
    // SAFETY: `rc` outlives the call; InvalidateRect only marks the region, it does not paint synchronously.
    let _ = unsafe { InvalidateRect(Some(lv), rc.as_ref().map(|r| r as *const _), true) };
}
