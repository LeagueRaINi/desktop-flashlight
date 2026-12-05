//! `NM_CUSTOMDRAW` decisions for the flashlight.

use flashlight_core::draw::{HIDDEN, ItemState, OPAQUE, near_cursor, target_alpha};
use flashlight_core::{Config, Point, Rect};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::{CDDS_ITEMPREPAINT, CDDS_PREPAINT, CDRF_NOTIFYITEMDRAW, NMLVCUSTOMDRAW};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::listview;

/// Extra pixels around an item's bounds that are repainted and blended, so label shadows fade with the item.
pub const DRAW_MARGIN: i32 = 4;

/// What the parent's `NM_CUSTOMDRAW` handler must do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawResult {
    /// Call the original handler and OR these `CDRF_*` flags into its result.
    Forward { or_flags: u32 },
    /// Return `CDRF_SKIPDEFAULT` without calling the original handler: the item is not drawn.
    Skip,
    /// Draw the item at partial opacity (snapshot, draw, blend).
    Blend { alpha: u8 },
}

/// Snapshot of everything a draw decision needs. Copy it out of the session before calling into the ListView, so no
/// session borrow is held while messages re-enter the subclass procs.
#[derive(Clone, Copy, Debug)]
pub struct CustomDrawHandler {
    pub listview: HWND,
    pub config: Config,
    /// A drag is in progress: every item is drawn.
    pub dragging: bool,
    /// The radius in physical pixels for the monitor under the cursor (`config.radius_px` scaled by its DPI).
    pub radius_px: u32,
}

impl CustomDrawHandler {
    /// Decides how to handle one `NM_CUSTOMDRAW` notification from the ListView. `alpha_of` returns the alpha an
    /// item is drawn with right now.
    pub fn handle(&self, cd: &NMLVCUSTOMDRAW, alpha_of: impl FnOnce(usize) -> u8) -> DrawResult {
        let stage = cd.nmcd.dwDrawStage;
        if stage == CDDS_PREPAINT {
            DrawResult::Forward {
                or_flags: CDRF_NOTIFYITEMDRAW,
            }
        } else if stage == CDDS_ITEMPREPAINT {
            match alpha_of(cd.nmcd.dwItemSpec) {
                HIDDEN => DrawResult::Skip,
                OPAQUE => DrawResult::Forward { or_flags: 0 },
                alpha => DrawResult::Blend { alpha },
            }
        } else {
            DrawResult::Forward { or_flags: 0 }
        }
    }

    /// Target alpha of `item`, querying its rect. Anything uncertain (unknown item, failed query) draws the item.
    pub fn target_of(&self, item: usize, cursor: Option<Point>, idle: bool) -> u8 {
        if item >= listview::item_count(self.listview) {
            return OPAQUE;
        }
        listview::item_rect(self.listview, item)
            .map_or(OPAQUE, |rect| self.target_for(item, rect, cursor, idle, self.frame()))
    }

    /// Per-refresh facts that do not depend on the item. Query once and pass to [`target_for`](Self::target_for):
    /// every ListView query costs a full message dispatch, so per-item queries dominate a refresh.
    pub fn frame(&self) -> Frame {
        Frame {
            renamed: listview::item_being_renamed(self.listview),
            // Only while the desktop is in use: once another window is active (for example the folder that was just
            // opened by double-clicking), selected icons fade like the others instead of staying lit.
            any_selected: self.config.always_show_selected
                && desktop_is_active()
                && listview::selected_count(self.listview) > 0,
        }
    }

    /// Target alpha of `item` whose bounds are `rect`.
    pub fn target_for(&self, item: usize, rect: Rect, cursor: Option<Point>, idle: bool, frame: Frame) -> u8 {
        if !self.config.enabled || self.dragging {
            return OPAQUE;
        }
        let near_cursor = near_cursor(cursor, rect, self.radius_px);
        // Lit items need no selection query, and none is needed when nothing is selected.
        let forced = !(near_cursor && !idle)
            && (frame.renamed == Some(item) || (frame.any_selected && listview::is_selected(self.listview, item)));
        let state = ItemState {
            forced,
            near_cursor,
            idle,
        };
        target_alpha(&self.config, state)
    }
}

/// See [`CustomDrawHandler::frame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The item whose label is being edited, if any.
    pub renamed: Option<usize>,
    /// Some item is selected, selected items are always shown, and the desktop is the active window.
    pub any_selected: bool,
}

/// True while the foreground window belongs to this thread (the desktop, its rename box or its menus), i.e. while
/// the user is working with the desktop. No messages are sent.
fn desktop_is_active() -> bool {
    // SAFETY: plain queries without preconditions.
    unsafe {
        let foreground = GetForegroundWindow();
        !foreground.is_invalid() && GetWindowThreadProcessId(foreground, None) == GetCurrentThreadId()
    }
}
