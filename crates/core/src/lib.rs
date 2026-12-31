//! CandyKit core: pure domain models, strongly-typed sectioned configuration,
//! compile-time-verified O(1) i18n, and OS-independent business logic.

pub mod agent_usage;
pub mod automation;
pub mod ctx_catalog;
pub mod ctx_menu;
pub mod encoding;
pub mod error;
pub mod hosts;
pub mod i18n;
pub mod key_hud;
pub mod repo_monitor;
pub mod schema;
pub mod util;
pub mod version_compare;

pub use error::CoreError;
