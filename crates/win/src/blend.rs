//! Partial-alpha drawing by blending the background back over a finished item.
//!
//! ListView has no per-item opacity. At ITEMPREPAINT the background (wallpaper) is already in `hdc`, so we copy the
//! item's rect into a cached memory DC; at ITEMPOSTPAINT we blend that copy back with `255 - alpha`, giving
//! `item × alpha + background × (1 − alpha)`.

use flashlight_core::Rect;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_OVER, AlphaBlend, BLENDFUNCTION, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    HBITMAP, HDC, HGDIOBJ, SRCCOPY, SelectObject,
};

struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    width: i32,
    height: i32,
}

impl Surface {
    fn create(reference: HDC, width: i32, height: i32) -> Option<Self> {
        // SAFETY: plain GDI object creation; everything is released in Drop or below on failure.
        unsafe {
            let dc = CreateCompatibleDC(Some(reference));
            if dc.is_invalid() {
                return None;
            }
            let bitmap = CreateCompatibleBitmap(reference, width, height);
            if bitmap.is_invalid() {
                let _ = DeleteDC(dc);
                return None;
            }
            let previous = SelectObject(dc, bitmap.into());
            Some(Self {
                dc,
                bitmap,
                previous,
                width,
                height,
            })
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: restores the DC's original bitmap, then frees what `create` made.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// One reusable memory surface, grown to the largest item seen.
#[derive(Default)]
pub struct Snapshot {
    surface: Option<Surface>,
}

impl Snapshot {
    /// Copies `rect` of `hdc` into the cache. False (draw the item normally) if GDI fails.
    pub fn capture(&mut self, hdc: HDC, rect: Rect) -> bool {
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        if w <= 0 || h <= 0 {
            return false;
        }
        let fits = self.surface.as_ref().is_some_and(|s| s.width >= w && s.height >= h);
        if !fits {
            let (old_w, old_h) = self.surface.as_ref().map_or((0, 0), |s| (s.width, s.height));
            self.surface = None;
            self.surface = Surface::create(hdc, w.max(old_w), h.max(old_h));
        }
        let Some(s) = &self.surface else {
            return false;
        };
        // SAFETY: both DCs are valid for the duration of the call.
        unsafe { BitBlt(s.dc, 0, 0, w, h, Some(hdc), rect.left, rect.top, SRCCOPY) }.is_ok()
    }

    /// Blends the captured background over `rect` of `hdc`, leaving the item at `alpha`.
    pub fn blend_back(&self, hdc: HDC, rect: Rect, alpha: u8) {
        let Some(s) = &self.surface else {
            return;
        };
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        if w <= 0 || h <= 0 || w > s.width || h > s.height {
            return;
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255 - alpha,
            AlphaFormat: 0,
        };
        // SAFETY: both DCs are valid; the source rect lies inside the cached bitmap.
        let _ = unsafe { AlphaBlend(hdc, rect.left, rect.top, w, h, s.dc, 0, 0, w, h, blend) };
    }
}
