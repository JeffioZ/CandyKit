//! CandyKit core: pure domain models, strongly-typed sectioned configuration,
//! compile-time-verified O(1) i18n, and OS-independent business logic.

pub mod automation;
pub mod config;
pub mod ctx_catalog;
pub mod ctx_menu;
pub mod encoding;
pub mod error;
pub mod i18n;
pub mod key_hud;
mod lz4;
pub mod schema;

pub use error::CoreError;
