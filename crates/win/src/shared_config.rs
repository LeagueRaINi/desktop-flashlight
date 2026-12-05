//! The `Local\DesktopFlashlight.Config.v1` file mapping.
//!
//! The controller owns the mapping and writes [`SharedConfig`] with a sequence lock; the hook copies it on attach and
//! on RELOAD without ever waiting.

use std::sync::atomic::{AtomicU32, Ordering, fence};

use flashlight_core::SharedConfig;
use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile,
};
use windows::core::{Owned, PCWSTR, w};

pub const MAPPING_NAME: PCWSTR = w!("Local\\DesktopFlashlight.Config.v1");
const SIZE: usize = size_of::<SharedConfig>();
const READ_ATTEMPTS: usize = 16;

struct View(MEMORY_MAPPED_VIEW_ADDRESS);

impl View {
    fn ptr(&self) -> *mut SharedConfig {
        self.0.Value.cast()
    }

    /// The `seq` field as an atomic.
    fn seq(&self) -> &AtomicU32 {
        // SAFETY: the view is page-aligned, at least SIZE bytes, and mapped for our lifetime.
        unsafe { AtomicU32::from_ptr(&raw mut (*self.ptr()).seq) }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: the address came from MapViewOfFile and is unmapped once.
        unsafe {
            let _ = UnmapViewOfFile(self.0);
        }
    }
}

fn map(mapping: HANDLE, access: windows::Win32::System::Memory::FILE_MAP) -> windows::core::Result<View> {
    // SAFETY: valid mapping handle; size matches the mapping.
    let addr = unsafe { MapViewOfFile(mapping, access, 0, 0, SIZE) };
    if addr.Value.is_null() {
        Err(windows::core::Error::from_thread())
    } else {
        Ok(View(addr))
    }
}

/// Controller side: creates the mapping and keeps it alive.
pub struct SharedConfigWriter {
    view: View,
    _mapping: Owned<HANDLE>,
}

impl SharedConfigWriter {
    pub fn create() -> windows::core::Result<Self> {
        // SAFETY: pagefile-backed mapping with a static name; ownership of the new handle is taken once.
        let mapping = unsafe {
            CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, SIZE as u32, MAPPING_NAME)
                .map(|h| Owned::new(h))
        }?;
        let view = map(*mapping, FILE_MAP_ALL_ACCESS)?;
        Ok(Self {
            view,
            _mapping: mapping,
        })
    }

    /// Publishes `config`. Readers that race with this call retry.
    pub fn write(&mut self, config: &SharedConfig) {
        let seq = self.view.seq();
        let even = seq.load(Ordering::Relaxed).wrapping_add(1) & !1;
        let writing = even.wrapping_add(1);
        seq.store(writing, Ordering::Relaxed);
        fence(Ordering::SeqCst);
        // SAFETY: the view is mapped and sized for one SharedConfig.
        unsafe {
            self.view.ptr().write_volatile(SharedConfig {
                seq: writing,
                ..*config
            })
        };
        fence(Ordering::SeqCst);
        seq.store(writing.wrapping_add(1), Ordering::Release);
    }
}

/// Why the hook could not read the shared config.
#[derive(Debug)]
pub enum ReadError {
    Open(windows::core::Error),
    /// The controller was mid-write on every attempt.
    Torn,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Open(e) => write!(f, "cannot open shared config mapping: {e}"),
            Self::Torn => write!(f, "shared config kept changing while being read"),
        }
    }
}

impl std::error::Error for ReadError {}

/// Hook side: copies the current config. Never blocks; gives up after a few torn reads.
pub fn read_shared_config() -> Result<SharedConfig, ReadError> {
    // SAFETY: static name; ownership of the new handle is taken once.
    let mapping = unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, MAPPING_NAME).map(|h| Owned::new(h)) }
        .map_err(ReadError::Open)?;
    let view = map(*mapping, FILE_MAP_READ).map_err(ReadError::Open)?;
    let seq = view.seq();
    for _ in 0..READ_ATTEMPTS {
        let before = seq.load(Ordering::Acquire);
        if before % 2 == 0 {
            fence(Ordering::SeqCst);
            // SAFETY: the view is mapped and sized for one SharedConfig.
            let copy = unsafe { view.ptr().read_volatile() };
            fence(Ordering::SeqCst);
            if seq.load(Ordering::Acquire) == before {
                return Ok(copy);
            }
        }
        std::hint::spin_loop();
    }
    Err(ReadError::Torn)
}
