//! `config.toml`: the user-facing settings file.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use flashlight_core::Config;
use serde::Deserialize;

/// Written when no config file exists yet.
pub const DEFAULT_TOML: &str = include_str!("default_config.toml");

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FileConfig {
    pub enabled: bool,
    pub radius: u32,
    pub idle_opacity: u32,
    pub fade: bool,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
    pub fade_fps: u32,
    pub hide_after_idle_ms: u32,
    pub always_show_selected: bool,
    pub hotkey: String,
}

impl Default for FileConfig {
    fn default() -> Self {
        let c = Config::default();
        Self {
            enabled: c.enabled,
            radius: c.radius_px,
            idle_opacity: c.idle_opacity_pct,
            fade: c.fade,
            fade_in_ms: c.fade_in_ms,
            fade_out_ms: c.fade_out_ms,
            fade_fps: c.fade_fps,
            hide_after_idle_ms: c.hide_after_idle_ms,
            always_show_selected: c.always_show_selected,
            hotkey: "Ctrl+Alt+F".to_owned(),
        }
    }
}

impl FileConfig {
    pub fn parse(text: &str) -> Result<Self> {
        Ok(toml::from_str(text)?)
    }

    /// The settings the hook needs, clamped to valid ranges.
    pub fn core(&self) -> Config {
        Config {
            enabled: self.enabled,
            radius_px: self.radius,
            idle_opacity_pct: self.idle_opacity,
            fade: self.fade,
            fade_in_ms: self.fade_in_ms,
            fade_out_ms: self.fade_out_ms,
            fade_fps: self.fade_fps,
            hide_after_idle_ms: self.hide_after_idle_ms,
            always_show_selected: self.always_show_selected,
        }
        .sanitized()
    }
}

/// `%APPDATA%\DesktopFlashlight\config.toml`.
pub fn default_path() -> Result<PathBuf> {
    let appdata = std::env::var_os("APPDATA").context("APPDATA is not set")?;
    Ok(PathBuf::from(appdata).join("DesktopFlashlight").join("config.toml"))
}

/// Reads `path`, writing the commented defaults there first if it does not exist.
pub fn load_or_create(path: &Path) -> Result<FileConfig> {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        std::fs::write(path, DEFAULT_TOML).with_context(|| format!("writing {}", path.display()))?;
        log::info!("Created default config at {}", path.display());
    }
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    FileConfig::parse(&text).with_context(|| format!("parsing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_default_file_matches_defaults() {
        assert_eq!(FileConfig::parse(DEFAULT_TOML).unwrap(), FileConfig::default());
    }

    #[test]
    fn missing_keys_use_defaults() {
        let c = FileConfig::parse("radius = 90").unwrap();
        assert_eq!(c.radius, 90);
        assert_eq!(c.core().radius_px, 90);
        assert!(c.enabled);
    }

    #[test]
    fn typo_is_an_error() {
        let err = FileConfig::parse("raduis = 90").unwrap_err();
        assert!(format!("{err:#}").contains("raduis"), "{err:#}");
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let c = FileConfig::parse("radius = 99999999\nidle_opacity = 400")
            .unwrap()
            .core();
        assert_eq!(c.radius_px, flashlight_core::config::MAX_RADIUS_PX);
        assert_eq!(c.idle_opacity_pct, 100);
    }
}
