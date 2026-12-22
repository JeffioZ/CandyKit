//! Lightweight background scheduler for Hosts Manager remote URL & DoH refresh.
//!
//! Driven by `host_window.rs`'s existing 1-second `STATUS_TIMER` and
//! `WM_POWERBROADCAST` resume events (zero extra OS timers or idle threads):
//! - Cold startup: 20-second delayed check (refreshes all remote/DoH presets
//!   when `cfg.hosts.refresh_on_startup` is enabled, or any overdue scheduled preset).
//! - Periodic polling: evaluates overdue presets every 60 seconds.
//! - Sleep/resume wake: arms a 15-second delayed catch-up check.
//! - Silent direct-write apply: if an enabled preset's content changed and the
//!   current user already has direct write permission to system hosts, applies
//!   silently without ever popping up an unexpected UAC prompt in the background.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use candykit_core::hosts::{HostsPreset, HostsSourceKind};

use crate::app::{AppEvent, AppRuntime};
use crate::hosts::{io, store};

pub const SLOT_HOSTS_BG_REFRESH: &str = "hosts.bg_refresh";

const STARTUP_DELAY_SECS: u64 = 20;
const RESUME_DELAY_SECS: u64 = 15;
const POLL_CHECK_INTERVAL_SECS: u64 = 60;
const FAILURE_RETRY_BACKOFF: Duration = Duration::from_secs(30 * 60);

static BOOT_INSTANT: LazyLock<Instant> = LazyLock::new(Instant::now);
static RUNNING: AtomicBool = AtomicBool::new(false);
static STARTUP_DONE: AtomicBool = AtomicBool::new(false);
static LAST_POLL_TICK_SECS: AtomicU64 = AtomicU64::new(0);
static RESUME_DUE_SECS: AtomicU64 = AtomicU64::new(0);
static FAILED_AT: LazyLock<Mutex<HashMap<String, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn uptime_secs() -> u64 {
    BOOT_INSTANT.elapsed().as_secs()
}

/// Called from `host_window.rs` on `WM_POWERBROADCAST` resume.
pub fn on_system_resume() {
    let due = uptime_secs().saturating_add(RESUME_DELAY_SECS);
    RESUME_DUE_SECS.store(due, Ordering::Relaxed);
}

/// Called once per second from `host_window.rs`'s `STATUS_TIMER`.
/// Performs zero disk or network I/O except when a scheduled trigger fires.
pub fn tick() {
    if RUNNING.load(Ordering::Relaxed) {
        return;
    }
    let now = uptime_secs();

    // 1. Cold-start delayed check
    if !STARTUP_DONE.load(Ordering::Relaxed) {
        if now >= STARTUP_DELAY_SECS {
            STARTUP_DONE.store(true, Ordering::Relaxed);
            LAST_POLL_TICK_SECS.store(now, Ordering::Relaxed);
            let force_all = crate::cfg_map(|c| c.hosts.refresh_on_startup);
            trigger_check(force_all);
        }
        return;
    }

    // 2. Wake-from-sleep catch-up check
    let resume_due = RESUME_DUE_SECS.load(Ordering::Relaxed);
    if resume_due > 0 && now >= resume_due {
        RESUME_DUE_SECS.store(0, Ordering::Relaxed);
        LAST_POLL_TICK_SECS.store(now, Ordering::Relaxed);
        trigger_check(false);
        return;
    }

    // 3. Periodic poll evaluation every 60s
    let last_poll = LAST_POLL_TICK_SECS.load(Ordering::Relaxed);
    if now.saturating_sub(last_poll) >= POLL_CHECK_INTERVAL_SECS {
        LAST_POLL_TICK_SECS.store(now, Ordering::Relaxed);
        trigger_check(false);
    }
}

fn is_refreshable(preset: &HostsPreset) -> bool {
    matches!(
        preset.meta.source,
        HostsSourceKind::RemoteUrl | HostsSourceKind::DohDomains
    )
}

fn is_in_failure_backoff(preset_id: &str) -> bool {
    let map = crate::runtime::lock(&FAILED_AT);
    map.get(preset_id)
        .is_some_and(|at| at.elapsed() < FAILURE_RETRY_BACKOFF)
}

fn record_refresh_result(preset_id: &str, ok: bool) {
    let mut map = crate::runtime::lock(&FAILED_AT);
    if ok {
        map.remove(preset_id);
    } else {
        map.insert(preset_id.to_string(), Instant::now());
    }
}

fn is_due(preset: &HostsPreset, now_ms: i64, force_all: bool) -> bool {
    if !is_refreshable(preset) {
        return false;
    }
    if force_all {
        return true;
    }
    if is_in_failure_backoff(&preset.meta.id) {
        return false;
    }
    let Some(secs) = preset.meta.refresh_interval.seconds() else {
        return false;
    };
    let elapsed_ms = now_ms.saturating_sub(preset.meta.updated_at_ms.unwrap_or(0));
    elapsed_ms >= (secs as i64) * 1000
}

fn trigger_check(force_all: bool) {
    // Fast skip when Hosts Manager has never been initialized on this machine.
    if !store::manifest_path().exists() {
        return;
    }
    if RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    let cfg = crate::cfg_map(|c| c.hosts.clone());
    AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_HOSTS_BG_REFRESH, move |_token| {
            run_bg_refresh(&cfg, force_all);
            RUNNING.store(false, Ordering::SeqCst);
        });
}

fn run_bg_refresh(cfg: &candykit_core::schema::HostsSection, force_all: bool) {
    let initial = store::load_store(&cfg.custom_hosts_path);
    let now_ms = store::now_ms();
    let mut due_presets: Vec<HostsPreset> = initial
        .presets
        .into_iter()
        .filter(|p| is_due(p, now_ms, force_all))
        .collect();
    if due_presets.is_empty() {
        return;
    }

    let mut refreshed: Vec<(HostsPreset, bool)> = Vec::with_capacity(due_presets.len());
    for preset in &mut due_presets {
        let res =
            crate::hosts::refresh_single_preset(preset, cfg.doh_provider, &cfg.doh_custom_url);
        let ok = res.is_ok();
        record_refresh_result(&preset.meta.id, ok);
        refreshed.push((preset.clone(), ok));
    }

    // Reload latest store before merging so user edits/toggles/deletions made
    // while network requests were in flight are never clobbered.
    let mut latest = store::load_store(&cfg.custom_hosts_path);
    let mut any_merged = false;
    let mut enabled_content_changed = false;
    for (updated, ok) in refreshed {
        let Some(target) = latest
            .presets
            .iter_mut()
            .find(|p| p.meta.id == updated.meta.id)
        else {
            continue;
        };
        let prev_content = target.content.clone();
        target.content = updated.content;
        target.meta.domains = updated.meta.domains;
        target.meta.updated_at_ms = updated.meta.updated_at_ms;
        target.meta.last_error = updated.meta.last_error;
        any_merged = true;
        if ok && target.meta.enabled && target.content != prev_content {
            enabled_content_changed = true;
        }
    }

    if !any_merged {
        return;
    }

    let target = io::system_hosts_path(&cfg.custom_hosts_path);
    if enabled_content_changed && io::can_write_directly(&target) {
        if let Err(err) =
            crate::hosts::apply_presets(&latest.presets, &mut latest.history, cfg, false, None)
        {
            crate::log_line(&format!("hosts background apply failed: {err}"));
            let _ = store::save_presets(&latest.presets);
        }
    } else {
        let _ = store::save_presets(&latest.presets);
    }

    AppRuntime::global().bus().publish(AppEvent::HostsReloaded);
}
