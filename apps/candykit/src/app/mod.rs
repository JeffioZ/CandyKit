//! CandyKit v4 application runtime, unified event bus, generation-cancelled
//! background task runner, and data-driven feature/plugin registry.

pub mod events;
pub mod registry;
pub mod runtime;
pub mod tasks;

pub use events::AppEvent;
pub use registry::{FeatureCategory, ModuleId};
pub use runtime::AppRuntime;
pub use tasks::GenerationToken;
