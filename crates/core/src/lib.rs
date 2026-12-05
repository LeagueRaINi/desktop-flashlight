//! Platform-independent logic for Desktop Flashlight.
//!
//! Nothing in this crate touches Win32, so it builds and tests on any OS.

pub mod config;
pub mod draw;
pub mod fade;
pub mod geometry;
pub mod shared;

pub use config::Config;
pub use geometry::{Point, Rect};
pub use shared::SharedConfig;
