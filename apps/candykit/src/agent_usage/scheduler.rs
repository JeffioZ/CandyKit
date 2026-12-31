//! Lightweight background scheduler for AI Quota periodic refresh.
//!
//! Driven by `host_window.rs`'s existing 1-second `STATUS_TIMER` and
//! `WM_POWERBROADCAST` resume events (zero extra OS timers or idle threads).

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use crate::agent_usage::{self, logs};
use crate::app::AppRuntime;
use crate::ui::pages::agents::SLOT_AGENTS_REFRESH;

const RESUME_DELAY_SECS: u64 = 15;
const POLL_CHECK_INTERVAL_SECS: u64 = 60;

static BOOT_INSTANT: LazyLock<Instant> = LazyLock::new(Instant::now);
static RUNNING: AtomicBool = AtomicBool::new(false);
static LAST_POLL_TICK_SECS: AtomicU64 = AtomicU64::new(0);
static RESUME_DUE_SECS: AtomicU64 = AtomicU64::new(0);

fn uptime_secs() -> u64 {
    BOOT_INSTANT.elapsed().as_secs()
}

/// Called from `host_window.rs` on `WM_POWERBROADCAST` resume.
pub fn on_system_resume() {
    let due = uptime_secs().saturating_add(RESUME_DELAY_SECS);
    RESUME_DUE_SECS.store(due, Ordering::Relaxed);
}

/// Called once per second from `host_window.rs`'s `STATUS_TIMER`.
/// Performs zero disk or network I/O except when a scheduled interval is overdue.
pub fn tick() {
    if RUNNING.load(Ordering::Relaxed) {
        return;
    }
    let now = uptime_secs();

    let resume_due = RESUME_DUE_SECS.load(Ordering::Relaxed);
    if resume_due > 0 && now >= resume_due {
        RESUME_DUE_SECS.store(0, Ordering::Relaxed);
        LAST_POLL_TICK_SECS.store(now, Ordering::Relaxed);
        trigger_if_due();
        return;
    }

    let last_poll = LAST_POLL_TICK_SECS.load(Ordering::Relaxed);
    if now.saturating_sub(last_poll) >= POLL_CHECK_INTERVAL_SECS {
        LAST_POLL_TICK_SECS.store(now, Ordering::Relaxed);
        trigger_if_due();
    }
}

fn trigger_if_due() {
    let (enabled, interval_secs, providers) = crate::cfg_map(|c| {
        (
            c.agent_usage.enabled,
            c.agent_usage.sync_interval.as_secs(),
            c.agent_usage.enabled_providers.clone(),
        )
    });
    let Some(interval) = interval_secs else {
        return;
    };
    if !enabled || providers.is_empty() {
        return;
    }

    static LAST_KNOWN_SYNC: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    let now_unix = logs::now_unix_secs();
    let cached_sync = LAST_KNOWN_SYNC.load(Ordering::Relaxed);
    if cached_sync > 0 && now_unix.saturating_sub(cached_sync) < interval {
        return;
    }

    let Some(guard) = crate::app::tasks::RunningGuard::try_acquire(&RUNNING) else {
        return;
    };
    AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_AGENTS_REFRESH, move |_token| {
            let _guard = guard;
            let store = agent_usage::load_store();
            let now_unix = logs::now_unix_secs();
            LAST_KNOWN_SYNC.store(store.last_sync_unix, Ordering::Relaxed);
            if now_unix.saturating_sub(store.last_sync_unix) < interval {
                return store;
            }
            let updated = agent_usage::refresh_providers(&providers, store, None);
            LAST_KNOWN_SYNC.store(updated.last_sync_unix, Ordering::Relaxed);
            updated
        });
}
