//! CandyKit Windows platform abstraction layer.
//!
//! Centralizes Win32/COM/Shell/Registry/Hotkey/Overlay primitives behind safe,
//! modular Rust APIs with zero hidden global application state.

pub mod com;
pub mod display;
pub mod dpapi;
pub mod dpi;
pub mod elevated;
pub mod file_version;
pub mod gpu_activity;
pub mod hotkeys;
pub mod net;
pub mod overlay;
pub mod paths;
pub mod reg;
pub mod single_instance;

/// Encodes a Rust string slice as a NUL-terminated UTF-16 buffer for Win32 APIs.
#[inline]
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
