//! Integer geometry in client pixels.

/// A point in client coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// A rectangle with the same field layout as a Win32 `RECT`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    /// Squared distance from `p` to the nearest point of the rectangle; 0 when `p` is inside or on an edge.
    /// Saturates at `u64::MAX` for points billions of pixels apart.
    pub fn distance_sq(&self, p: Point) -> u64 {
        let dx = axis_gap(p.x, self.left, self.right);
        let dy = axis_gap(p.y, self.top, self.bottom);
        (dx * dx).saturating_add(dy * dy)
    }

    /// The rectangle grown by `by` pixels on every side (saturating).
    pub fn inflated(&self, by: i32) -> Rect {
        Rect::new(
            self.left.saturating_sub(by),
            self.top.saturating_sub(by),
            self.right.saturating_add(by),
            self.bottom.saturating_add(by),
        )
    }

    /// True if any point of the rectangle lies within `radius` of `p`.
    /// Measuring to the nearest edge makes large items light up as soon as the cursor reaches their edge.
    pub fn within_radius(&self, p: Point, radius: u32) -> bool {
        let r = u64::from(radius);
        self.distance_sq(p) <= r * r
    }
}

/// Distance from `v` to the closed interval `[lo, hi]` along one axis.
fn axis_gap(v: i32, lo: i32, hi: i32) -> u64 {
    let (v, lo, hi) = (i64::from(v), i64::from(lo), i64::from(hi));
    let gap = if v < lo {
        lo - v
    } else if v > hi {
        v - hi
    } else {
        0
    };
    gap.unsigned_abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICON: Rect = Rect::new(100, 100, 180, 200);

    #[test]
    fn inside_and_on_edges_is_zero() {
        assert_eq!(ICON.distance_sq(Point::new(140, 150)), 0);
        assert_eq!(ICON.distance_sq(Point::new(100, 100)), 0);
        assert_eq!(ICON.distance_sq(Point::new(180, 200)), 0);
    }

    #[test]
    fn measures_to_nearest_edge_not_centre() {
        // 10 px left of the left edge, vertically inside.
        assert_eq!(ICON.distance_sq(Point::new(90, 150)), 100);
        // 20 px below the bottom edge.
        assert_eq!(ICON.distance_sq(Point::new(140, 220)), 400);
    }

    #[test]
    fn measures_to_nearest_corner_diagonally() {
        // 3 px right and 4 px above the top-right corner: distance 5.
        assert_eq!(ICON.distance_sq(Point::new(183, 96)), 25);
        assert!(ICON.within_radius(Point::new(183, 96), 5));
        assert!(!ICON.within_radius(Point::new(183, 96), 4));
    }

    #[test]
    fn radius_boundary_is_inclusive() {
        assert!(ICON.within_radius(Point::new(40, 150), 60));
        assert!(!ICON.within_radius(Point::new(39, 150), 60));
    }

    #[test]
    fn zero_radius_only_lights_items_under_cursor() {
        assert!(ICON.within_radius(Point::new(120, 120), 0));
        assert!(!ICON.within_radius(Point::new(99, 120), 0));
    }

    #[test]
    fn negative_coordinates_on_secondary_monitors() {
        let left_monitor_icon = Rect::new(-1800, 40, -1720, 140);
        assert!(left_monitor_icon.within_radius(Point::new(-1700, 90), 20));
        assert!(!left_monitor_icon.within_radius(Point::new(-1699, 90), 20));
    }

    #[test]
    fn extreme_coordinates_do_not_overflow() {
        let r = Rect::new(i32::MIN, i32::MIN, i32::MIN + 1, i32::MIN + 1);
        let far = Point::new(i32::MAX, i32::MAX);
        assert!(!r.within_radius(far, u32::MAX));
        assert_eq!(r.distance_sq(far), u64::MAX);
    }
}
