//! Layout of the shared-memory block the controller writes and the hook reads.

use crate::config::Config;

/// Bump when the field layout of [`SharedConfig`] changes.
pub const LAYOUT_VERSION: u32 = 2;

/// The `#[repr(C)]` struct stored in the `Local\DesktopFlashlight.Config.v1` mapping.
///
/// `seq` is odd while the controller is writing; readers retry until they see the same even value before and after
/// copying.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SharedConfig {
    pub layout_version: u32,
    pub seq: u32,
    pub enabled: u32,
    pub radius_px: u32,
    pub idle_opacity_pct: u32,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
    pub hide_after_idle_ms: u32,
    pub always_show_selected: u32,
    pub fade: u32,
    pub controller_pid: u32,
    pub fade_fps: u32,
}

const _: () = assert!(size_of::<SharedConfig>() == 12 * 4);

/// The block was written by an incompatible build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutMismatch {
    pub found: u32,
}

impl std::fmt::Display for LayoutMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "shared config layout {} does not match expected layout {LAYOUT_VERSION}",
            self.found
        )
    }
}

impl std::error::Error for LayoutMismatch {}

impl SharedConfig {
    pub fn new(config: &Config, controller_pid: u32) -> Self {
        let c = config.sanitized();
        Self {
            layout_version: LAYOUT_VERSION,
            seq: 0,
            enabled: c.enabled.into(),
            radius_px: c.radius_px,
            idle_opacity_pct: c.idle_opacity_pct,
            fade_in_ms: c.fade_in_ms,
            fade_out_ms: c.fade_out_ms,
            hide_after_idle_ms: c.hide_after_idle_ms,
            always_show_selected: c.always_show_selected.into(),
            fade: c.fade.into(),
            controller_pid,
            fade_fps: c.fade_fps,
        }
    }

    /// Decodes the settings, rejecting blocks from an incompatible build.
    pub fn config(&self) -> Result<Config, LayoutMismatch> {
        if self.layout_version != LAYOUT_VERSION {
            return Err(LayoutMismatch {
                found: self.layout_version,
            });
        }
        Ok(Config {
            enabled: self.enabled != 0,
            radius_px: self.radius_px,
            idle_opacity_pct: self.idle_opacity_pct,
            fade: self.fade != 0,
            fade_in_ms: self.fade_in_ms,
            fade_out_ms: self.fade_out_ms,
            fade_fps: self.fade_fps,
            hide_after_idle_ms: self.hide_after_idle_ms,
            always_show_selected: self.always_show_selected != 0,
        }
        .sanitized())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_config() {
        let cfg = Config {
            enabled: false,
            radius_px: 222,
            idle_opacity_pct: 15,
            fade: false,
            fade_in_ms: 1,
            fade_out_ms: 2,
            fade_fps: 30,
            hide_after_idle_ms: 0,
            always_show_selected: false,
        };
        let shared = SharedConfig::new(&cfg, 4242);
        assert_eq!(shared.controller_pid, 4242);
        assert_eq!(shared.config(), Ok(cfg));
    }

    #[test]
    fn rejects_other_layouts() {
        let shared = SharedConfig {
            layout_version: LAYOUT_VERSION + 1,
            ..SharedConfig::new(&Config::default(), 1)
        };
        assert_eq!(
            shared.config(),
            Err(LayoutMismatch {
                found: LAYOUT_VERSION + 1
            })
        );
    }

    #[test]
    fn zeroed_block_is_rejected() {
        // A mapping created but never written must not be read as "radius 0, disabled".
        assert!(SharedConfig::default().config().is_err());
    }

    #[test]
    fn decoding_clamps_hostile_values() {
        let shared = SharedConfig {
            radius_px: u32::MAX,
            idle_opacity_pct: 1000,
            ..SharedConfig::new(&Config::default(), 1)
        };
        let cfg = shared.config().unwrap();
        assert_eq!(cfg.radius_px, crate::config::MAX_RADIUS_PX);
        assert_eq!(cfg.idle_opacity_pct, 100);
    }
}
