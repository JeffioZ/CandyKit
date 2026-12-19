//! Open-source project update monitor (GitHub):
//! - `detector`: pure local version detection (PE / plugin.json / package.json / .git / manifests)
//!   and AGY plugin directory scanner + `plugin_data` mis-selection correction.
//! - `service`: atomic store persistence, local refresh, concurrent GitHub check, and accelerated asset download.
//! - `scheduler`: startup delayed check (45s), periodic polling, sleep/resume wake catch-up (15s),
//!   and deduplicated tray notifications.

pub mod detector;
pub mod scheduler;
pub mod service;
