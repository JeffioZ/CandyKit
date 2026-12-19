//! CandyKit v4 application runtime, unified event bus, generation-cancelled
//! background task runner, and data-driven feature/plugin registry.
#![allow(dead_code)]

pub mod events;
pub mod registry;
pub mod runtime;
pub mod tasks;

#[allow(unused_imports)]
pub use events::{AppEvent, EventBus};
#[allow(unused_imports)]
pub use registry::{FeatureCategory, FeatureMeta, FeatureRegistry, HostApi, ModuleId, ModuleLabel};
#[allow(unused_imports)]
pub use runtime::AppRuntime;
#[allow(unused_imports)]
pub use tasks::{GenerationToken, TaskRunner};
