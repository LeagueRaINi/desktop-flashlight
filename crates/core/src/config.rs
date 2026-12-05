//! Settings the hook needs to make drawing decisions.
//!
//! The controller parses the user's TOML file into this struct; the hook receives it through shared memory.

/// Largest accepted radius in pixels.
pub const MAX_RADIUS_PX: u32 = 10_000;
/// Largest accepted fade or idle duration in milliseconds.
pub const MAX_DURATION_MS: u32 = 60_000;
/// Accepted fade frame rates. Windows timers cannot fire faster than every 10 ms.
pub const MIN_FADE_FPS: u32 = 10;
pub const MAX_FADE_FPS: u32 = 100;
/// DPI of a monitor at 100 % scaling; `radius` is given in pixels at this DPI.
pub const BASE_DPI: u32 = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// When false every icon is drawn normally.
    pub enabled: bool,
    /// Icons whose bounds come within this distance of the cursor are drawn.
    pub radius_px: u32,
    /// Opacity of icons outside the radius, 0–100 %.
    pub idle_opacity_pct: u32,
    /// Fade between states instead of switching hard.
    pub fade: bool,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
    /// Frames per second while icons fade. Lower values cost Explorer less redrawing, but fades look less smooth.
    pub fade_fps: u32,
    /// Hide lit icons after the mouse rests this long; 0 keeps them lit.
    pub hide_after_idle_ms: u32,
    /// Selected icons are always drawn.
    pub always_show_selected: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            radius_px: 160,
            idle_opacity_pct: 0,
            fade: true,
            fade_in_ms: 120,
            fade_out_ms: 400,
            fade_fps: 60,
            hide_after_idle_ms: 1500,
            always_show_selected: true,
        }
    }
}

impl Config {
    /// Clamps every field into its accepted range.
    pub fn sanitized(self) -> Self {
        Self {
            radius_px: self.radius_px.min(MAX_RADIUS_PX),
            idle_opacity_pct: self.idle_opacity_pct.min(100),
            fade_in_ms: self.fade_in_ms.min(MAX_DURATION_MS),
            fade_out_ms: self.fade_out_ms.min(MAX_DURATION_MS),
            fade_fps: self.fade_fps.clamp(MIN_FADE_FPS, MAX_FADE_FPS),
            hide_after_idle_ms: self.hide_after_idle_ms.min(MAX_DURATION_MS),
            ..self
        }
    }

    /// Animation timer interval for `fade_fps`.
    pub fn frame_ms(&self) -> u32 {
        1000 / self.fade_fps.clamp(MIN_FADE_FPS, MAX_FADE_FPS)
    }

    /// `radius_px` (logical pixels) in physical pixels on a monitor with `dpi` (96 = 100 % scaling). An unknown
    /// DPI of 0 counts as 96.
    pub fn radius_for_dpi(&self, dpi: u32) -> u32 {
        let dpi = if dpi == 0 { BASE_DPI } else { dpi };
        let scaled = (u64::from(self.radius_px) * u64::from(dpi) + u64::from(BASE_DPI / 2)) / u64::from(BASE_DPI);
        u32::try_from(scaled).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitized_clamps_out_of_range_values() {
        let c = Config {
            radius_px: u32::MAX,
            idle_opacity_pct: 250,
            fade_in_ms: u32::MAX,
            fade_out_ms: 70_000,
            hide_after_idle_ms: u32::MAX,
            ..Config::default()
        }
        .sanitized();
        assert_eq!(c.radius_px, MAX_RADIUS_PX);
        assert_eq!(c.idle_opacity_pct, 100);
        assert_eq!(c.fade_in_ms, MAX_DURATION_MS);
        assert_eq!(c.fade_out_ms, MAX_DURATION_MS);
        assert_eq!(c.hide_after_idle_ms, MAX_DURATION_MS);
    }

    #[test]
    fn fade_fps_is_clamped_and_converted_to_a_timer_interval() {
        let at = |fade_fps| Config {
            fade_fps,
            ..Config::default()
        };
        assert_eq!(at(60).frame_ms(), 16);
        assert_eq!(at(30).frame_ms(), 33);
        assert_eq!(at(0).sanitized().fade_fps, MIN_FADE_FPS);
        assert_eq!(at(0).frame_ms(), 100);
        assert_eq!(at(1000).frame_ms(), 10);
    }

    #[test]
    fn radius_scales_with_monitor_dpi() {
        let c = Config::default();
        assert_eq!(c.radius_for_dpi(96), 160);
        assert_eq!(c.radius_for_dpi(120), 200, "125 %");
        assert_eq!(c.radius_for_dpi(144), 240, "150 %");
        assert_eq!(c.radius_for_dpi(192), 320, "200 %");
        assert_eq!(c.radius_for_dpi(0), 160, "unknown DPI counts as 100 %");
        let huge = Config {
            radius_px: u32::MAX,
            ..c
        };
        assert_eq!(huge.radius_for_dpi(480), u32::MAX, "saturates instead of overflowing");
    }

    #[test]
    fn sanitized_keeps_valid_values() {
        let c = Config::default();
        assert_eq!(c.sanitized(), c);
    }
}
