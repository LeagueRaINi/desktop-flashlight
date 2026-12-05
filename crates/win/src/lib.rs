//! Win32 code shared by the hook DLL, the controller and the playground.
//!
//! Everything in [`engine`] runs on the UI thread that owns the ListView. Inside Explorer that is the desktop thread,
//! so the rules in `docs/safety-and-recovery.md` apply: no panics across FFI, no blocking, fail visible.

pub mod blend;
pub mod dpi;
pub mod draw;
pub mod engine;
pub mod finder;
pub mod listview;
pub mod log;
pub mod messages;
pub mod shared_config;
pub mod wide;
