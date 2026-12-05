//! Per-item target alpha.

use crate::config::Config;
use crate::geometry::{Point, Rect};

/// Item fully drawn.
pub const OPAQUE: u8 = 255;
/// Item not drawn; the wallpaper shows through.
pub const HIDDEN: u8 = 0;

/// What decides an item's target alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemState {
    /// Always drawn: selected, being renamed, or any item while a drag runs.
    pub forced: bool,
    /// The item's bounds lie within the radius of the cursor.
    pub near_cursor: bool,
    /// The mouse has rested longer than `hide_after_idle_ms`.
    pub idle: bool,
}

/// True if `rect` lies within `radius_px` of the cursor. No cursor (not over the desktop) means false.
pub fn near_cursor(cursor: Option<Point>, rect: Rect, radius_px: u32) -> bool {
    cursor.is_some_and(|p| rect.within_radius(p, radius_px))
}

/// Opacity of items away from the cursor. Without fading the effect is hard on/off, so this is 0.
pub fn idle_alpha(config: &Config) -> u8 {
    if !config.fade {
        return HIDDEN;
    }
    let pct = config.idle_opacity_pct.min(100);
    ((pct * 255 + 50) / 100) as u8
}

/// The alpha an item should settle at.
pub fn target_alpha(config: &Config, state: ItemState) -> u8 {
    if !config.enabled || state.forced || (state.near_cursor && !state.idle) {
        OPAQUE
    } else {
        idle_alpha(config)
    }
}

/// True once the mouse has rested at least `hide_after_idle_ms`; never when that is 0 or the mouse never moved.
pub fn is_idle(config: &Config, ms_since_last_move: Option<u64>) -> bool {
    config.hide_after_idle_ms > 0 && ms_since_last_move.is_some_and(|ms| ms >= u64::from(config.hide_after_idle_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICON: Rect = Rect::new(0, 0, 80, 100);

    fn near() -> ItemState {
        ItemState {
            near_cursor: true,
            ..Default::default()
        }
    }

    #[test]
    fn near_cursor_uses_radius() {
        assert!(near_cursor(Some(Point::new(200, 50)), ICON, 120));
        assert!(!near_cursor(Some(Point::new(201, 50)), ICON, 120));
        assert!(!near_cursor(None, ICON, 10_000));
    }

    #[test]
    fn near_items_are_opaque_others_use_idle_opacity() {
        let cfg = Config {
            idle_opacity_pct: 20,
            ..Config::default()
        };
        assert_eq!(target_alpha(&cfg, near()), OPAQUE);
        assert_eq!(target_alpha(&cfg, ItemState::default()), 51);
    }

    #[test]
    fn idle_hides_near_items_but_not_forced_ones() {
        let cfg = Config::default();
        let idle_near = ItemState { idle: true, ..near() };
        assert_eq!(target_alpha(&cfg, idle_near), HIDDEN);
        let idle_forced = ItemState {
            forced: true,
            idle: true,
            near_cursor: false,
        };
        assert_eq!(target_alpha(&cfg, idle_forced), OPAQUE);
    }

    #[test]
    fn disabled_draws_everything() {
        let cfg = Config {
            enabled: false,
            ..Config::default()
        };
        assert_eq!(target_alpha(&cfg, ItemState::default()), OPAQUE);
    }

    #[test]
    fn without_fade_idle_opacity_is_ignored() {
        let cfg = Config {
            fade: false,
            idle_opacity_pct: 60,
            ..Config::default()
        };
        assert_eq!(target_alpha(&cfg, ItemState::default()), HIDDEN);
    }

    #[test]
    fn idle_opacity_maps_to_full_alpha_range() {
        let at = |pct| {
            idle_alpha(&Config {
                idle_opacity_pct: pct,
                ..Config::default()
            })
        };
        assert_eq!((at(0), at(50), at(100)), (0, 128, 255));
    }

    #[test]
    fn idle_threshold() {
        let cfg = Config {
            hide_after_idle_ms: 1500,
            ..Config::default()
        };
        assert!(!is_idle(&cfg, Some(1499)));
        assert!(is_idle(&cfg, Some(1500)));
        assert!(!is_idle(&cfg, None));
        let never = Config {
            hide_after_idle_ms: 0,
            ..cfg
        };
        assert!(!is_idle(&never, Some(u64::MAX)));
    }
}
