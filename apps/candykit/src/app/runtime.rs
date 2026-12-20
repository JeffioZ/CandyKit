//! Unified `AppRuntime` container holding the event bus and task runner.

use std::sync::{Arc, OnceLock};

use super::events::EventBus;
use super::tasks::TaskRunner;

static GLOBAL_RUNTIME: OnceLock<Arc<AppRuntime>> = OnceLock::new();

pub struct AppRuntime {
    bus: Arc<EventBus>,
    tasks: TaskRunner,
}

impl AppRuntime {
    pub fn init() -> Arc<Self> {
        let bus = Arc::new(EventBus::new());
        let tasks = TaskRunner::new(Arc::clone(&bus));
        let rt = Arc::new(Self { bus, tasks });
        let _ = GLOBAL_RUNTIME.set(Arc::clone(&rt));
        rt
    }

    /// Accesses the initialized process runtime (creating a default instance
    /// lazily in unit-test contexts).
    pub fn global() -> &'static Arc<Self> {
        GLOBAL_RUNTIME.get_or_init(|| {
            let bus = Arc::new(EventBus::new());
            let tasks = TaskRunner::new(Arc::clone(&bus));
            Arc::new(Self { bus, tasks })
        })
    }

    pub fn bus(&self) -> &Arc<EventBus> {
        &self.bus
    }

    pub fn tasks(&self) -> &TaskRunner {
        &self.tasks
    }
}
