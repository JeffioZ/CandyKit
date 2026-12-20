//! CandyKit v4 application runtime, unified event bus, and generation-cancelled
//! background task runner.

pub mod events;
pub mod runtime;
pub mod tasks;

pub use events::AppEvent;
pub use runtime::AppRuntime;
pub use tasks::GenerationToken;
