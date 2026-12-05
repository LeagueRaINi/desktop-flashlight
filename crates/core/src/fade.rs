//! Per-item fade state machine.
//!
//! Each item has a `current` alpha that moves toward its `target` at a constant rate: a full 0→255 fade-in takes
//! `fade_in_ms`, a full 255→0 fade-out takes `fade_out_ms`. Callers step it from an animation timer with the real
//! elapsed time and repaint only items whose drawn (rounded) alpha changed.

use crate::config::Config;
use crate::draw::OPAQUE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FadeParams {
    /// When false, alpha jumps straight to the target.
    pub fade: bool,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
}

impl From<&Config> for FadeParams {
    fn from(c: &Config) -> Self {
        Self {
            fade: c.fade,
            fade_in_ms: c.fade_in_ms,
            fade_out_ms: c.fade_out_ms,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Item {
    current: f32,
    target: u8,
    /// No target set yet. Fresh items report no alpha (callers compute it directly) and take their first target
    /// without fading, so new or re-listed icons never flash.
    fresh: bool,
}

impl Item {
    const FRESH: Item = Item {
        current: OPAQUE as f32,
        target: OPAQUE,
        fresh: true,
    };

    fn drawn(&self) -> u8 {
        self.current.round() as u8
    }
}

#[derive(Clone, Debug, Default)]
pub struct Fader {
    items: Vec<Item>,
}

impl Fader {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Forgets every item (for example after the ListView deleted all items).
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Grows or shrinks to `len` items. New items are fresh.
    pub fn resize(&mut self, len: usize) {
        self.items.resize(len, Item::FRESH);
    }

    /// A fresh item was inserted at `index`; later items shift up. Ignored if `index` is past the end.
    pub fn insert(&mut self, index: usize) {
        if index <= self.items.len() {
            self.items.insert(index, Item::FRESH);
        }
    }

    /// The item at `index` was deleted; later items shift down. Ignored if `index` is out of range.
    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            self.items.remove(index);
        }
    }

    /// The alpha to draw `item` with now; `None` for unknown or fresh items.
    pub fn current(&self, item: usize) -> Option<u8> {
        self.items.get(item).filter(|i| !i.fresh).map(Item::drawn)
    }

    /// The target of `item`; `None` for unknown or fresh items.
    pub fn target(&self, item: usize) -> Option<u8> {
        self.items.get(item).filter(|i| !i.fresh).map(|i| i.target)
    }

    /// Sets the target of `item`. Without fading (or for a fresh item) the alpha jumps immediately; returns true if
    /// the drawn alpha changed right now (so the caller must repaint the item).
    pub fn set_target(&mut self, item: usize, target: u8, params: FadeParams) -> bool {
        let Some(it) = self.items.get_mut(item) else {
            return false;
        };
        let was_fresh = std::mem::replace(&mut it.fresh, false);
        it.target = target;
        let instant = was_fresh || !params.fade || duration_ms(it, params) == 0;
        if !instant {
            return false;
        }
        let before = it.drawn();
        it.current = f32::from(target);
        was_fresh || before != target
    }

    /// True while any item is between its current and target alpha.
    pub fn is_animating(&self) -> bool {
        self.items.iter().any(|i| i.current != f32::from(i.target))
    }

    /// Advances every fade by `elapsed_ms`, calling `changed(item)` for each item whose drawn alpha changed.
    pub fn step(&mut self, elapsed_ms: f32, params: FadeParams, mut changed: impl FnMut(usize)) {
        for (index, it) in self.items.iter_mut().enumerate() {
            let target = f32::from(it.target);
            if it.current == target {
                continue;
            }
            let before = it.drawn();
            let ms = duration_ms(it, params);
            it.current = if !params.fade || ms == 0 {
                target
            } else {
                let delta = elapsed_ms.max(0.0) * f32::from(OPAQUE) / ms as f32;
                if it.current < target {
                    (it.current + delta).min(target)
                } else {
                    (it.current - delta).max(target)
                }
            };
            if it.drawn() != before {
                changed(index);
            }
        }
    }
}

/// Duration of a full fade in the item's current direction.
fn duration_ms(it: &Item, params: FadeParams) -> u32 {
    if f32::from(it.target) > it.current {
        params.fade_in_ms
    } else {
        params.fade_out_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::HIDDEN;

    const PARAMS: FadeParams = FadeParams {
        fade: true,
        fade_in_ms: 100,
        fade_out_ms: 400,
    };

    /// `n` items that have settled fully drawn.
    fn settled(n: usize) -> Fader {
        let mut f = Fader::default();
        f.resize(n);
        for i in 0..n {
            f.set_target(i, OPAQUE, PARAMS);
        }
        f
    }

    fn one_item() -> Fader {
        settled(1)
    }

    fn run(f: &mut Fader, ms: f32) -> Vec<usize> {
        let mut changed = Vec::new();
        f.step(ms, PARAMS, |i| changed.push(i));
        changed
    }

    #[test]
    fn new_items_take_their_first_target_without_fading() {
        let mut f = Fader::default();
        f.resize(1);
        assert_eq!(
            (f.current(0), f.target(0)),
            (None, None),
            "callers compute fresh items directly"
        );
        assert!(f.set_target(0, HIDDEN, PARAMS), "first target must be repainted");
        assert_eq!(f.current(0), Some(HIDDEN));
        assert!(!f.is_animating());
    }

    #[test]
    fn fade_out_takes_fade_out_ms() {
        let mut f = one_item();
        assert!(!f.set_target(0, HIDDEN, PARAMS));
        assert!(f.is_animating());
        run(&mut f, 200.0);
        assert_eq!(f.current(0), Some(128));
        run(&mut f, 200.0);
        assert_eq!(f.current(0), Some(HIDDEN));
        assert!(!f.is_animating());
    }

    #[test]
    fn fade_in_takes_fade_in_ms() {
        let mut f = one_item();
        f.set_target(0, HIDDEN, PARAMS);
        run(&mut f, 1000.0);
        f.set_target(0, OPAQUE, PARAMS);
        run(&mut f, 50.0);
        assert_eq!(f.current(0), Some(128));
        run(&mut f, 50.0);
        assert_eq!(f.current(0), Some(OPAQUE));
    }

    #[test]
    fn reversal_mid_fade_continues_from_current_alpha() {
        let mut f = one_item();
        f.set_target(0, HIDDEN, PARAMS);
        run(&mut f, 100.0); // 255 -> ~191
        assert_eq!(f.current(0), Some(191));
        f.set_target(0, OPAQUE, PARAMS);
        run(&mut f, 25.0); // +63.75 -> 255
        assert_eq!(f.current(0), Some(OPAQUE));
    }

    #[test]
    fn never_overshoots_partial_targets() {
        let mut f = one_item();
        f.set_target(0, 51, PARAMS);
        run(&mut f, 10_000.0);
        assert_eq!(f.current(0), Some(51));
        assert!(!f.is_animating());
    }

    #[test]
    fn without_fade_alpha_jumps_and_reports_change() {
        let instant = FadeParams { fade: false, ..PARAMS };
        let mut f = one_item();
        assert!(f.set_target(0, HIDDEN, instant));
        assert_eq!(f.current(0), Some(HIDDEN));
        assert!(!f.is_animating());
        assert!(!f.set_target(0, HIDDEN, instant), "unchanged target needs no repaint");
    }

    #[test]
    fn zero_duration_is_instant() {
        let p = FadeParams {
            fade_out_ms: 0,
            ..PARAMS
        };
        let mut f = one_item();
        assert!(f.set_target(0, HIDDEN, p));
        assert_eq!(f.current(0), Some(HIDDEN));
    }

    #[test]
    fn step_reports_only_items_whose_drawn_alpha_changed() {
        let mut f = settled(3);
        f.set_target(1, HIDDEN, PARAMS);
        assert_eq!(run(&mut f, 16.0), vec![1]);
        // 0.01 ms moves alpha by ~0.006: not visible, no repaint.
        assert!(run(&mut f, 0.01).is_empty());
    }

    #[test]
    fn out_of_range_items_are_ignored() {
        let mut f = one_item();
        assert!(!f.set_target(5, HIDDEN, PARAMS));
        assert_eq!(f.current(5), None);
    }

    #[test]
    fn resize_and_clear() {
        let mut f = one_item();
        f.set_target(0, HIDDEN, PARAMS);
        f.resize(3);
        assert_eq!(f.len(), 3);
        assert_eq!(f.target(0), Some(HIDDEN));
        assert_eq!(f.target(2), None);
        f.clear();
        assert!(f.is_empty());
    }

    #[test]
    fn insert_and_remove_keep_state_with_its_item() {
        let mut f = settled(3);
        f.set_target(2, HIDDEN, FadeParams { fade: false, ..PARAMS });
        f.insert(0);
        assert_eq!(f.current(0), None, "inserted item is fresh");
        assert_eq!(f.current(3), Some(HIDDEN), "old item 2 moved to 3");
        f.remove(1);
        assert_eq!(f.len(), 3);
        assert_eq!(f.current(2), Some(HIDDEN), "old item 2 moved back to 2");
        f.insert(99);
        f.remove(99);
        assert_eq!(f.len(), 3, "out-of-range indices are ignored");
    }
}
