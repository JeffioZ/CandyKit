//! Generation-aware background task runner.
//!
//! Each named task `slot` (e.g. `"ctx.scan"`, `"ctx.ext_scan"`, `"startup.scan"`)
//! maintains a monotonically increasing generation counter. Submitting a new task
//! to the same slot automatically cancels any previous in-flight work for that
//! slot, preventing stale results from overwriting fresh UI state.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::events::{AppEvent, EventBus};

/// Lightweight cancellation token checked cooperatively by long-running tasks.
#[derive(Clone)]
pub struct GenerationToken {
    expected: u64,
    current: Arc<AtomicU64>,
}

impl GenerationToken {
    #[inline]
    pub fn is_cancelled(&self) -> bool {
        self.current.load(Ordering::Relaxed) != self.expected
    }

    #[inline]
    pub fn generation(&self) -> u64 {
        self.expected
    }
}

pub struct TaskRunner {
    slots: Mutex<HashMap<String, Arc<AtomicU64>>>,
    bus: Arc<EventBus>,
}

impl TaskRunner {
    pub fn new(bus: Arc<EventBus>) -> Self {
        Self {
            slots: Mutex::new(HashMap::new()),
            bus,
        }
    }

    /// Returns the latest active generation for `slot` (0 if never scheduled).
    pub fn current_generation(&self, slot: &str) -> u64 {
        self.slots
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(slot)
            .map_or(0, |counter| counter.load(Ordering::Relaxed))
    }

    /// Cancels any in-flight task registered under `slot`.
    pub fn cancel(&self, slot: &str) {
        let guard = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(counter) = guard.get(slot) {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Spawns a background task under `slot`. Previous in-flight work in the same
    /// slot is automatically marked stale. When `work` completes and is still
    /// current, its result is published to `EventBus` and wakes `cpui`.
    pub fn spawn_latest<T, F>(&self, slot: impl Into<String>, work: F) -> GenerationToken
    where
        T: Send + 'static,
        F: FnOnce(GenerationToken) -> T + Send + 'static,
    {
        let slot_name = slot.into();
        let counter = {
            let mut guard = self.slots.lock().unwrap_or_else(|p| p.into_inner());
            guard
                .entry(slot_name.clone())
                .or_insert_with(|| Arc::new(AtomicU64::new(0)))
                .clone()
        };
        let generation = counter.fetch_add(1, Ordering::Relaxed) + 1;
        let token = GenerationToken {
            expected: generation,
            current: counter,
        };
        let worker_token = token.clone();
        let bus = Arc::clone(&self.bus);
        let thread_name = format!("ck-task-{slot_name}");

        let spawn_res = std::thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    work(worker_token.clone())
                }));
                if let Ok(result) = result
                    && !worker_token.is_cancelled()
                {
                    bus.publish(AppEvent::TaskFinished {
                        slot: slot_name,
                        generation,
                        payload: Box::new(result),
                    });
                }
            });
        if spawn_res.is_err() {
            // Invalidate this generation so callers never wait on a dead thread.
            token.current.fetch_add(1, Ordering::Relaxed);
        }

        token
    }
}

/// RAII guard that resets a static scheduler `RUNNING` flag even if the worker
/// closure panics or returns early (and also on thread-spawn failure if moved
/// into the closure).
pub struct RunningGuard(&'static std::sync::atomic::AtomicBool);

impl RunningGuard {
    pub fn try_acquire(flag: &'static std::sync::atomic::AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self(flag))
    }
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
