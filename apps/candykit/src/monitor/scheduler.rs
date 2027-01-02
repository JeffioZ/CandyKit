//! Lightweight background scheduler for GitHub Project Updates.
//!
//! Driven by `host_window.rs`'s existing 1-second `STATUS_TIMER` and
//! `WM_POWERBROADCAST` resume events (zero extra OS timers or idle threads):
//! - Cold startup: 45-second delayed check of overdue repositories.
//! - Periodic polling: checks overdue repos per `cfg.monitor.sync_frequency`.
//! - Sleep/resume wake: arms a 15-second delayed catch-up check.
//! - Deduplicated tray notifications: records `snap.notified_tag` per `(repo_id, tag_or_sha)`
//!   so the same release/commit never notifies twice across sessions.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use candykit_core::i18n::MsgKey;
use candykit_core::repo_monitor::{MonitorSyncFrequency, RepoMonitorStore};
use candykit_core::version_compare;

use crate::monitor::service;

pub const SLOT_MONITOR_BG_SYNC: &str = "monitor.bg_sync";

const STARTUP_DELAY_SECS: u64 = 45;
const RESUME_DELAY_SECS: u64 = 15;
const POLL_CHECK_INTERVAL_SECS: u64 = 60;

static BOOT_INSTANT: LazyLock<Instant> = LazyLock::new(Instant::now);
static RUNNING: AtomicBool = AtomicBool::new(false);
static STARTUP_DONE: AtomicBool = AtomicBool::new(false);
static LAST_POLL_TICK_SECS: AtomicU64 = AtomicU64::new(0);
static RESUME_DUE_SECS: AtomicU64 = AtomicU64::new(0);

fn uptime_secs() -> u64 {
    BOOT_INSTANT.elapsed().as_secs()
}

/// Called from `host_window.rs` on `WM_POWERBROADCAST` resume (`PBT_APMRESUMEAUTOMATIC` / `PBT_APMRESUMESUSPEND`).
pub fn on_system_resume() {
    let due = uptime_secs().saturating_add(RESUME_DELAY_SECS);
    RESUME_DUE_SECS.store(due, Ordering::Relaxed);
}

/// Triggers a zero-network background local version refresh (reusing the
/// scheduler's single-flight lock and `SLOT_MONITOR_BG_SYNC` slot).
pub fn trigger_local_refresh() {
    let Some(guard) = crate::app::tasks::RunningGuard::try_acquire(&RUNNING) else {
        return;
    };
    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_MONITOR_BG_SYNC, move |_token| {
            let _guard = guard;
            let mut store = service::load_store();
            if store.repos.is_empty() {
                return None;
            }
            if service::refresh_local_versions(&mut store) && service::save_store(&store).is_ok() {
                return Some(store);
            }
            None
        });
}

/// Called once per second from `host_window.rs`'s `STATUS_TIMER`.
/// Performs zero disk or network I/O except when a scheduled trigger fires.
pub fn tick() {
    if RUNNING.load(Ordering::Relaxed) {
        return;
    }

    let now = uptime_secs();
    let freq = crate::cfg_map(|c| c.monitor.sync_frequency);
    if freq == MonitorSyncFrequency::Manual {
        // Even in Manual mode, reconcile local installed versions every 60s
        // while updatable items are cached so tray tips clear automatically
        // after external updates (zero I/O when updatable == 0).
        if service::cached_summary().1 > 0 {
            let last_poll = LAST_POLL_TICK_SECS.load(Ordering::Relaxed);
            if now.saturating_sub(last_poll) >= POLL_CHECK_INTERVAL_SECS {
                LAST_POLL_TICK_SECS.store(now, Ordering::Relaxed);
                trigger_local_refresh();
            }
        }
        return;
    }

    // 1. Cold-start 45s delayed check
    if !STARTUP_DONE.load(Ordering::Relaxed) {
        if now >= STARTUP_DELAY_SECS {
            STARTUP_DONE.store(true, Ordering::Relaxed);
            LAST_POLL_TICK_SECS.store(now, Ordering::Relaxed);
            trigger_overdue_check(freq);
        }
        return;
    }

    // 2. Wake-from-sleep 15s catch-up check
    let resume_due = RESUME_DUE_SECS.load(Ordering::Relaxed);
    if resume_due > 0 && now >= resume_due {
        RESUME_DUE_SECS.store(0, Ordering::Relaxed);
        LAST_POLL_TICK_SECS.store(now, Ordering::Relaxed);
        trigger_overdue_check(freq);
        return;
    }

    // 3. Periodic poll evaluation every 60s
    let last_poll = LAST_POLL_TICK_SECS.load(Ordering::Relaxed);
    if now.saturating_sub(last_poll) >= POLL_CHECK_INTERVAL_SECS {
        LAST_POLL_TICK_SECS.store(now, Ordering::Relaxed);
        trigger_overdue_check(freq);
    }
}

fn trigger_overdue_check(freq: MonitorSyncFrequency) {
    let interval_secs = freq.hours().saturating_mul(3600);
    if interval_secs == 0 {
        return;
    }
    let Some(guard) = crate::app::tasks::RunningGuard::try_acquire(&RUNNING) else {
        return;
    };

    let notifications_on = crate::cfg_map(|c| c.monitor.notifications_enabled);

    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_MONITOR_BG_SYNC, move |token| {
            let _guard = guard;
            run_overdue_sync(interval_secs, notifications_on, token)
        });
}

fn run_overdue_sync(
    interval_secs: u64,
    notifications_on: bool,
    token: crate::app::GenerationToken,
) -> Option<RepoMonitorStore> {
    let mut store = service::load_store();
    if store.repos.is_empty() {
        return None;
    }
    let local_changed = service::refresh_local_versions(&mut store);

    let now_unix = service::now_unix_secs();
    let overdue: Vec<_> = store
        .repos
        .iter()
        .filter(|r| {
            let last = store
                .snapshots
                .get(&r.id)
                .and_then(|s| s.last_sync_at)
                .unwrap_or(0);
            now_unix.saturating_sub(last) >= interval_secs
        })
        .cloned()
        .collect();

    if overdue.is_empty() {
        if local_changed {
            let _ = service::save_store(&store);
            return Some(store);
        }
        return None;
    }

    let outcomes = service::check_all_repos(overdue, store.snapshots.clone(), token);
    if outcomes.is_empty() {
        if local_changed {
            let _ = service::save_store(&store);
            return Some(store);
        }
        return None;
    }

    // Reload latest store before merging so user add/edit/pin/delete changes
    // made while network requests were in flight are never clobbered.
    let mut latest = service::load_store();
    if local_changed {
        let _ = service::refresh_local_versions(&mut latest);
    }
    let mut newly_notified: Vec<(String, String)> = Vec::new();
    for outcome in outcomes {
        let Some(repo) = latest.repos.iter_mut().find(|r| r.id == outcome.repo_id) else {
            // Repo was deleted while background sync was in flight; skip it.
            continue;
        };
        if let Some(local) = outcome.refreshed_local {
            service::apply_detected_local(repo, local);
        }
        if let Some(gid) = outcome.github_id {
            repo.github_id = Some(gid);
        }
        if let Some(owner) = outcome.resolved_owner {
            repo.owner = owner;
        }
        if let Some(name) = outcome.resolved_repo {
            repo.repo = name;
        }
        let mut snap = outcome.snapshot;
        snap.scrub_disallowed_prerelease(repo.include_prerelease);
        latest.snapshots.insert(outcome.repo_id.clone(), snap);

        // Deduplicated notification check per (repo_id, marker)
        if notifications_on
            && let Some(repo) = latest.repos.iter().find(|r| r.id == outcome.repo_id)
            && let Some(snap) = latest.snapshots.get_mut(&outcome.repo_id)
            && let Some(tag_or_sha) = repo.notification_marker(snap)
            && snap.notified_tag.as_deref() != Some(tag_or_sha.as_str())
        {
            snap.notified_tag = Some(tag_or_sha.clone());
            let ver_display = if repo.is_well_known_suite() {
                let upd = snap.suite_skills.iter().filter(|s| s.updated).count();
                let tot = snap.suite_skills.len();
                crate::t_args(
                    MsgKey::MonitorSuiteSummaryUpd,
                    &[&tot.to_string(), &upd.to_string()],
                )
            } else {
                version_compare::display_version(&tag_or_sha).to_string()
            };
            newly_notified.push((repo.display_name().to_string(), ver_display));
        }
    }

    let _ = service::save_store(&latest);

    if !newly_notified.is_empty() {
        let title = crate::t_pub(MsgKey::MonitorNotifyTitle);
        let body = if newly_notified.len() == 1 {
            let (name, ver) = &newly_notified[0];
            crate::t_args(MsgKey::MonitorNotifySingle, &[name, ver])
        } else {
            let first = &newly_notified[0].0;
            crate::t_args(
                MsgKey::MonitorNotifyMulti,
                &[first, &newly_notified.len().to_string()],
            )
        };
        crate::tray::show_balloon(&title, &body);
    }

    Some(latest)
}
