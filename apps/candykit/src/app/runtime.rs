//! Unified `AppRuntime` container holding configuration, state, storage paths,
//! event bus, task runner, and feature registry.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};

use candykit_core::schema::{AppConfig, AppState};
use candykit_platform::paths::StoragePaths;

use super::events::{AppEvent, EventBus};
use super::registry::{FeatureRegistry, HostApi};
use super::tasks::TaskRunner;
use crate::ui::state::ToastKind;

static GLOBAL_RUNTIME: OnceLock<Arc<AppRuntime>> = OnceLock::new();

pub struct AppRuntime {
    #[allow(dead_code)] // Reserved for HostApi::module_data_dir
    paths: StoragePaths,
    config: RwLock<AppConfig>,
    #[allow(dead_code)] // Reserved for runtime state migration
    state: RwLock<AppState>,
    bus: Arc<EventBus>,
    tasks: TaskRunner,
    registry: RwLock<FeatureRegistry>,
}

impl AppRuntime {
    pub fn init(paths: StoragePaths, config: AppConfig, state: AppState) -> Arc<Self> {
        let bus = Arc::new(EventBus::new());
        let tasks = TaskRunner::new(Arc::clone(&bus));
        let rt = Arc::new(Self {
            paths,
            config: RwLock::new(config),
            state: RwLock::new(state),
            bus,
            tasks,
            registry: RwLock::new(FeatureRegistry::with_builtins()),
        });
        let _ = GLOBAL_RUNTIME.set(Arc::clone(&rt));
        rt
    }

    /// Accesses the initialized process runtime (creating a default instance
    /// lazily in unit-test contexts).
    pub fn global() -> &'static Arc<Self> {
        GLOBAL_RUNTIME.get_or_init(|| {
            let paths = StoragePaths::resolve();
            let bus = Arc::new(EventBus::new());
            let tasks = TaskRunner::new(Arc::clone(&bus));
            Arc::new(Self {
                paths,
                config: RwLock::new(AppConfig::default()),
                state: RwLock::new(AppState::default()),
                bus,
                tasks,
                registry: RwLock::new(FeatureRegistry::with_builtins()),
            })
        })
    }

    #[allow(dead_code)]
    pub fn paths(&self) -> &StoragePaths {
        &self.paths
    }

    pub fn bus(&self) -> &Arc<EventBus> {
        &self.bus
    }

    pub fn tasks(&self) -> &TaskRunner {
        &self.tasks
    }

    #[allow(dead_code)]
    pub fn config(&self) -> AppConfig {
        self.config
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn set_config(&self, next: AppConfig) {
        *self.config.write().unwrap_or_else(|p| p.into_inner()) = next;
    }

    #[allow(dead_code)]
    pub fn state(&self) -> AppState {
        self.state.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    #[allow(dead_code)]
    pub fn update_state(&self, f: impl FnOnce(&mut AppState)) {
        let mut guard = self.state.write().unwrap_or_else(|p| p.into_inner());
        f(&mut guard);
    }

    pub fn registry(&self) -> std::sync::RwLockReadGuard<'_, FeatureRegistry> {
        self.registry.read().unwrap_or_else(|p| p.into_inner())
    }

    #[allow(dead_code)]
    pub fn registry_mut(&self) -> std::sync::RwLockWriteGuard<'_, FeatureRegistry> {
        self.registry.write().unwrap_or_else(|p| p.into_inner())
    }
}

impl HostApi for AppRuntime {
    fn config_snapshot(&self) -> AppConfig {
        self.config()
    }

    fn module_data_dir(&self, module_id: &str) -> PathBuf {
        self.paths.module_data_dir(module_id)
    }

    fn notify_toast(&self, kind: ToastKind, message: String) {
        self.bus.publish(AppEvent::Toast { kind, message });
    }

    fn publish_module_message(&self, target_module: &str, kind: &str, payload: String) {
        self.bus.publish(AppEvent::ModuleMessage {
            target_module: target_module.to_string(),
            kind: kind.to_string(),
            payload: payload.to_string(),
        });
    }
}
