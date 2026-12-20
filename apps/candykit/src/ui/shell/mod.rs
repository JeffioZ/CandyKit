//! Main window shell modules extracted from `ui/mod.rs`:
//! - `rail`: Left 176px grouped navigation rail driven by `pages::table::PAGES`
//! - `topbar`: 48px draggable topbar, status pills, pin & hide-to-tray controls
//! - `uac_bar`: Window-level sticky pending-UAC batch bar
//! - `dispatch`: Unified `EventBus` drain and generation-checked task routing

pub(super) mod dispatch;
pub(super) mod rail;
pub(super) mod topbar;
pub(super) mod uac_bar;
