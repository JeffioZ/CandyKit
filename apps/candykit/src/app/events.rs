//! Unified thread-safe event bus with automatic `cpui::Waker` notification.
//!
//! Replaces scattered per-page `mpsc::Receiver` polling and ad-hoc `PostMessageW`
//! wakeups with one coherent publish/drain channel.

use std::collections::VecDeque;
use std::sync::Mutex;

use candykit_platform::system_events::SystemEvent;
use cpui::Waker;

use crate::ui::state::ToastKind;

/// Typed application-wide events flowing from OS/background threads to the
/// runtime and UI shell.
#[derive(Debug)]
pub enum AppEvent {
    System(SystemEvent),
    ConfigReloaded,
    ThemeUpdated,
    UiRefresh,
    Toast {
        kind: ToastKind,
        message: String,
    },
    /// Completed background task routed back to its owning module.
    TaskFinished {
        slot: String,
        generation: u64,
        payload: Box<dyn std::any::Any + Send>,
    },
    /// Open extension channel for inter-module & future plugin messaging.
    ModuleMessage {
        target_module: String,
        kind: String,
        payload: String,
    },
}

pub struct EventBus {
    queue: Mutex<VecDeque<AppEvent>>,
    waker: Mutex<Option<Waker>>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    pub fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            waker: Mutex::new(None),
        }
    }

    pub fn install_waker(&self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(|p| p.into_inner()) = Some(waker);
    }

    pub fn publish(&self, event: AppEvent) {
        self.queue
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push_back(event);
        if let Some(waker) = self.waker.lock().unwrap_or_else(|p| p.into_inner()).clone() {
            waker.wake();
        }
    }

    pub fn drain(&self) -> Vec<AppEvent> {
        let mut guard = self.queue.lock().unwrap_or_else(|p| p.into_inner());
        guard.drain(..).collect()
    }
}
