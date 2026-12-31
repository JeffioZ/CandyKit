//! System Hosts Manager page (dual-pane workbench + background task dispatch).
//!
//! Layout (`643px` net width):
//! - Sticky sub-toolbar (`render_header`): left = Hosts Settings / History / Trash
//!   (no noisy counts); right = Primary "New Profile" + rightmost Refresh icon button.
//! - Dual-pane body (`render`, owns viewport scroll):
//!   - Left `224px` `L1` card: pinned "Current Hosts" + grouped split-row presets
//!     (empty groups stay hidden).
//!   - `12px` gap.
//!   - Right flex `L1` card: live merged preview / native `cpui::textarea` local editor /
//!     read-only remote feed preview / DoH dual-view (status cards | generated text).

pub(crate) mod drawers;

use std::time::{Duration, Instant};

use candykit_core::hosts::{
    self as core_hosts, DomainResolveStatus, HostsGroupKind, HostsPreset, HostsSourceKind,
    HostsTrashEntry, HostsWriteMode, MAX_TRASH_ITEMS, SYSTEM_PRESET_ID, doh_provider_spec,
};
use candykit_core::i18n::MsgKey;
use cpui::{IconName, Sizing, Ui};

use crate::hosts as svc;
use crate::ui::state::{HostsPresetDrawer, ToastKind, UiState, UndoPayload};
use crate::ui::tokens::{CandyPalette, FS_BODY, FS_CARD, FS_CTRL, FS_META, FS_SUB, R_CTRL, R_ROW};
use crate::ui::widgets::{
    ContainerDynExt, TagTone, l1_card_fill, outline_icon_btn, pill_tag, row_divider,
    segmented_choice,
};
use crate::{cfg_map, t_args, t_pub};

pub const SLOT_HOSTS_APPLY: &str = "hosts_apply";
pub const SLOT_HOSTS_REFRESH: &str = "hosts_refresh";
pub const SLOT_HOSTS_ACL: &str = "hosts_acl";

const MIN_REFRESH_SPIN_MS: u64 = 450;

pub struct HostsApplyTaskResult {
    pub presets: Vec<HostsPreset>,
    pub history: Vec<core_hosts::HostsHistoryEntry>,
    pub trash: Vec<HostsTrashEntry>,
    pub outcome: Result<svc::ApplyOutcome, String>,
    pub can_write_directly: bool,
    pub silent: bool,
    pub replace_draft: bool,
}

#[derive(Default)]
struct HostsFrameCache {
    draft_snapshot: Vec<HostsPreset>,
    committed_snapshot: Vec<HostsPreset>,
    live_system_external: Option<String>,
    write_mode: HostsWriteMode,
    remove_duplicate: bool,
    suppress_dirty: bool,
    merged: Option<std::rc::Rc<core_hosts::MergeResult>>,
    mapping_counts: std::rc::Rc<Vec<usize>>,
    dirty_flags: std::rc::Rc<Vec<bool>>,
}

thread_local! {
    static HOSTS_FRAME_CACHE: std::cell::RefCell<HostsFrameCache> =
        std::cell::RefCell::new(HostsFrameCache::default());
}

fn get_or_compute_hosts_frame(
    state: &UiState,
    hosts_cfg: &candykit_core::schema::HostsSection,
) -> (
    std::rc::Rc<core_hosts::MergeResult>,
    std::rc::Rc<Vec<usize>>,
    std::rc::Rc<Vec<bool>>,
) {
    let suppress_dirty = !state.hosts.loaded
        || state.hosts.silent_applying
        || (state.hosts.can_write_directly && state.hosts.auto_apply_deadline.is_some());

    HOSTS_FRAME_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        let hit = cache.merged.is_some()
            && cache.write_mode == hosts_cfg.write_mode
            && cache.remove_duplicate == hosts_cfg.remove_duplicate
            && cache.suppress_dirty == suppress_dirty
            && cache.live_system_external == state.hosts.live_system_external
            && cache.draft_snapshot == state.hosts.draft
            && cache.committed_snapshot == state.hosts.committed;
        if hit {
            return (
                std::rc::Rc::clone(cache.merged.as_ref().unwrap()),
                std::rc::Rc::clone(&cache.mapping_counts),
                std::rc::Rc::clone(&cache.dirty_flags),
            );
        }

        let preview_presets: Vec<HostsPreset> = if hosts_cfg.write_mode == HostsWriteMode::Append
            && let Some(ref ext) = state.hosts.live_system_external
        {
            state
                .hosts
                .draft
                .iter()
                .map(|preset| {
                    if preset.meta.source == HostsSourceKind::SystemBase {
                        let mut live = preset.clone();
                        live.meta.title = t_pub(MsgKey::HostsLiveSystemTitle);
                        live.content = ext.clone();
                        live
                    } else {
                        preset.clone()
                    }
                })
                .collect()
        } else {
            state.hosts.draft.clone()
        };

        let merged = std::rc::Rc::new(core_hosts::merge_presets(
            &preview_presets,
            hosts_cfg.remove_duplicate,
        ));
        let mapping_counts = std::rc::Rc::new(
            state
                .hosts
                .draft
                .iter()
                .map(|p| core_hosts::validate_hosts_text(&p.content).mapping_count)
                .collect(),
        );
        let committed_map: std::collections::HashMap<&str, &HostsPreset> = state
            .hosts
            .committed
            .iter()
            .map(|c| (c.meta.id.as_str(), c))
            .collect();
        let dirty_flags = std::rc::Rc::new(
            state
                .hosts
                .draft
                .iter()
                .map(|p| {
                    !suppress_dirty
                        && committed_map
                            .get(p.meta.id.as_str())
                            .is_none_or(|c| *c != p)
                })
                .collect(),
        );

        cache.draft_snapshot = state.hosts.draft.clone();
        cache.committed_snapshot = state.hosts.committed.clone();
        cache.live_system_external = state.hosts.live_system_external.clone();
        cache.write_mode = hosts_cfg.write_mode;
        cache.remove_duplicate = hosts_cfg.remove_duplicate;
        cache.suppress_dirty = suppress_dirty;
        cache.merged = Some(std::rc::Rc::clone(&merged));
        cache.mapping_counts = std::rc::Rc::clone(&mapping_counts);
        cache.dirty_flags = std::rc::Rc::clone(&dirty_flags);

        (merged, mapping_counts, dirty_flags)
    })
}

pub struct HostsRefreshTaskResult {
    /// `(preset_id, updated_preset, error)`
    pub updates: Vec<(String, HostsPreset, Option<String>)>,
    /// Local preset contents reloaded from disk (e.g. after External Edit).
    pub local_reloads: Vec<(String, String)>,
    pub live_system_external: Option<String>,
    pub sys_mtime: Option<std::time::SystemTime>,
    pub can_write_directly: bool,
}

pub struct HostsAclTaskResult {
    pub granted: bool,
    pub result: Result<(), String>,
    pub can_write_directly: bool,
}

fn read_live_system_external(
    target: &std::path::Path,
) -> (Option<String>, Option<std::time::SystemTime>) {
    let mtime = std::fs::metadata(target)
        .ok()
        .and_then(|m| m.modified().ok());
    let ext = svc::io::read_system_hosts(target)
        .ok()
        .map(|s| core_hosts::strip_managed_block(&s.text));
    (ext, mtime)
}

fn poll_external_hosts_change(state: &mut UiState, custom_path: &str, force: bool) {
    if !force
        && state
            .hosts
            .last_sys_hosts_probe
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
    {
        return;
    }
    state.hosts.last_sys_hosts_probe = Some(Instant::now());
    let target = svc::io::system_hosts_path(custom_path);
    let mtime = std::fs::metadata(&target)
        .ok()
        .and_then(|m| m.modified().ok());
    if force
        || mtime != state.hosts.last_sys_hosts_mtime
        || state.hosts.live_system_external.is_none()
    {
        let (ext, fresh_mtime) = read_live_system_external(&target);
        state.hosts.live_system_external = ext;
        state.hosts.last_sys_hosts_mtime = fresh_mtime;
        state.hosts.can_write_directly = svc::io::can_write_directly(&target);
    }
}

/// Ensures the Hosts store is loaded and probes direct write capability.
pub fn ensure_loaded(state: &mut UiState) {
    if state.hosts.loaded {
        return;
    }
    let (custom_path, refresh_on_startup) = cfg_map(|c| {
        (
            c.hosts.custom_hosts_path.clone(),
            c.hosts.refresh_on_startup,
        )
    });
    let store = svc::store::load_store(&custom_path);
    let target = svc::io::system_hosts_path(&custom_path);
    let (ext, mtime) = read_live_system_external(&target);
    state.hosts.committed = store.presets.clone();
    state.hosts.draft = store.presets;
    state.hosts.history = store.history;
    state.hosts.committed_trash = store.trash.clone();
    state.hosts.trash = store.trash;
    state.hosts.live_system_external = ext;
    state.hosts.last_sys_hosts_mtime = mtime;
    state.hosts.last_sys_hosts_probe = Some(Instant::now());
    state.hosts.can_write_directly = svc::io::can_write_directly(&target);
    state.hosts.loaded = true;
    if refresh_on_startup {
        spawn_refresh(state, None);
    }
}

/// Reloads Hosts presets, history, and trash from disk (triggered by CLI or
/// background scheduler). Preserves unsaved user drafts when pending edits exist.
pub fn reload_from_disk(state: &mut UiState) {
    if !state.hosts.loaded {
        return;
    }
    let custom_path = cfg_map(|c| c.hosts.custom_hosts_path.clone());
    let store = svc::store::load_store(&custom_path);
    let target = svc::io::system_hosts_path(&custom_path);
    let (ext, mtime) = read_live_system_external(&target);
    state.hosts.live_system_external = ext;
    state.hosts.last_sys_hosts_mtime = mtime;
    state.hosts.last_sys_hosts_probe = Some(Instant::now());
    state.hosts.can_write_directly = svc::io::can_write_directly(&target);
    let has_pending = state.hosts.op_busy || state.hosts.pending_count() > 0;
    state.hosts.committed = store.presets.clone();
    state.hosts.history = store.history;
    state.hosts.committed_trash = store.trash.clone();
    if !has_pending {
        state.hosts.draft = store.presets;
        state.hosts.trash = store.trash;
        if let Some(ref sel) = state.hosts.selected_id
            && (sel == SYSTEM_PRESET_ID || !state.hosts.draft.iter().any(|p| p.meta.id == *sel))
        {
            state.hosts.selected_id = None;
        }
    }
}

pub fn on_enter_page(state: &mut UiState) {
    ensure_loaded(state);
    let custom_path = cfg_map(|c| c.hosts.custom_hosts_path.clone());
    poll_external_hosts_change(state, &custom_path, true);

    // Auto-refresh any remote/DoH presets whose scheduled interval has elapsed.
    let now = svc::store::now_ms();
    let has_due = state.hosts.draft.iter().any(|p| {
        if !matches!(
            p.meta.source,
            HostsSourceKind::RemoteUrl | HostsSourceKind::DohDomains
        ) {
            return false;
        }
        let Some(secs) = p.meta.refresh_interval.seconds() else {
            return false;
        };
        let elapsed_ms = now.saturating_sub(p.meta.updated_at_ms.unwrap_or(0));
        elapsed_ms >= (secs as i64) * 1000
    });
    if has_due {
        spawn_refresh(state, None);
    }
}

/// Opens the UAC apply confirmation modal when elevation is needed, or applies
/// immediately when current user already has direct write access.
pub fn request_apply_pending(state: &mut UiState) {
    if state.hosts.op_busy || state.hosts.pending_count() == 0 {
        return;
    }
    if state.hosts.can_write_directly {
        spawn_apply(state, false, None);
    } else {
        state.hosts.apply_grant_check = false;
        state.hosts.apply_modal_open = true;
        state.open_dialog_queue.push("hosts_apply_modal");
    }
}

/// In direct-write mode, immediately applies staged Hosts changes silently
/// (no bottom apply banner or extra click needed). No-op when UAC is required.
pub fn apply_immediately_if_direct(state: &mut UiState) {
    if state.hosts.can_write_directly && !state.hosts.op_busy {
        state.hosts.auto_apply_deadline = None;
        state.hosts.silent_applying = true;
        spawn_apply(state, false, None);
    }
}

pub fn spawn_apply(state: &mut UiState, grant_acl: bool, custom_label: Option<String>) {
    if state.hosts.op_busy {
        return;
    }
    state.hosts.op_busy = true;
    let silent = state.hosts.silent_applying;
    let presets = state.hosts.draft.clone();
    let mut history = state.hosts.history.clone();
    let trash = state.hosts.trash.clone();
    let cfg = cfg_map(|c| c.hosts.clone());

    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_HOSTS_APPLY, move |_token| {
            let outcome = svc::apply_presets(&presets, &mut history, &cfg, grant_acl, custom_label);
            if outcome.is_ok() {
                let _ = svc::store::save_trash(&trash);
            }
            let target = svc::io::system_hosts_path(&cfg.custom_hosts_path);
            let can_write_directly = svc::io::can_write_directly(&target);
            HostsApplyTaskResult {
                presets,
                history,
                trash,
                outcome,
                can_write_directly,
                silent,
                replace_draft: false,
            }
        });
}

pub fn spawn_restore_baseline(state: &mut UiState) {
    if state.hosts.op_busy {
        return;
    }
    state.hosts.op_busy = true;
    let mut presets = state.hosts.draft.clone();
    let mut history = state.hosts.history.clone();
    let trash = state.hosts.trash.clone();
    let cfg = cfg_map(|c| c.hosts.clone());

    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_HOSTS_APPLY, move |_token| {
            let outcome = svc::restore_system_baseline(&mut presets, &mut history, &cfg);
            if outcome.is_ok() {
                let _ = svc::store::save_trash(&trash);
            }
            let target = svc::io::system_hosts_path(&cfg.custom_hosts_path);
            let can_write_directly = svc::io::can_write_directly(&target);
            HostsApplyTaskResult {
                presets,
                history,
                trash,
                outcome,
                can_write_directly,
                silent: false,
                replace_draft: true,
            }
        });
}

pub fn on_apply_finished(state: &mut UiState, res: HostsApplyTaskResult) {
    state.hosts.op_busy = false;
    state.hosts.silent_applying = false;
    state.hosts.can_write_directly = res.can_write_directly;
    match res.outcome {
        Ok(outcome) => {
            let diverged = !res.replace_draft
                && (state.hosts.draft != res.presets || state.hosts.trash != res.trash);
            state.hosts.committed = res.presets.clone();
            state.hosts.history = res.history;
            state.hosts.committed_trash = res.trash.clone();
            if res.replace_draft {
                state.hosts.draft = res.presets;
                state.hosts.trash = res.trash;
            } else if diverged && state.hosts.can_write_directly {
                // User edited or clicked Undo while apply was in flight: preserve their
                // newer draft/trash and immediately queue a follow-up direct apply.
                state.hosts.auto_apply_deadline = Some(Instant::now());
            }
            let custom_path = cfg_map(|c| c.hosts.custom_hosts_path.clone());
            poll_external_hosts_change(state, &custom_path, true);
            if outcome.unchanged {
                if !res.silent {
                    state.toast(ToastKind::Info, t_pub(MsgKey::HostsToastUnchanged));
                }
            } else if let Some(cmd_err) = outcome.post_cmd_error {
                state.toast(
                    ToastKind::Warning,
                    format!("{} ({cmd_err})", t_pub(MsgKey::HostsToastApplied)),
                );
            } else {
                state.toast(ToastKind::Success, t_pub(MsgKey::HostsToastApplied));
            }
        }
        Err(err) => {
            state.toast(ToastKind::Error, err);
        }
    }
}

pub fn spawn_refresh(state: &mut UiState, only_id: Option<String>) {
    if state.hosts.refreshing {
        return;
    }
    let targets: Vec<HostsPreset> = state
        .hosts
        .draft
        .iter()
        .filter(|p| {
            matches!(
                p.meta.source,
                HostsSourceKind::RemoteUrl | HostsSourceKind::DohDomains
            ) && only_id.as_deref().is_none_or(|id| p.meta.id == id)
        })
        .cloned()
        .collect();
    if only_id.is_some() && targets.is_empty() {
        return;
    }
    // Also collect non-dirty local preset IDs so full Refresh picks up edits
    // saved via "Open External" without clobbering unsaved in-app edits.
    let local_reload_ids: Vec<String> = if only_id.is_none() {
        state
            .hosts
            .draft
            .iter()
            .filter(|p| p.meta.source == HostsSourceKind::Local && !state.hosts.is_preset_dirty(p))
            .map(|p| p.meta.id.clone())
            .collect()
    } else {
        Vec::new()
    };
    state.hosts.refreshing = true;
    state.hosts.refresh_started_at = Some(Instant::now());
    let (provider, custom_url, custom_path) = cfg_map(|c| {
        (
            c.hosts.doh_provider,
            c.hosts.doh_custom_url.clone(),
            c.hosts.custom_hosts_path.clone(),
        )
    });

    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_HOSTS_REFRESH, move |_token| {
            let started = Instant::now();
            let mut updates = Vec::with_capacity(targets.len());
            for mut preset in targets {
                let id = preset.meta.id.clone();
                let err = svc::refresh_single_preset(&mut preset, provider, &custom_url).err();
                updates.push((id, preset, err));
            }
            let mut local_reloads = Vec::new();
            for id in local_reload_ids {
                let path = svc::store::preset_file_path(&id);
                if let Ok(text) = std::fs::read_to_string(&path) {
                    local_reloads.push((id, text));
                }
            }
            let target = svc::io::system_hosts_path(&custom_path);
            let (live_system_external, sys_mtime) = read_live_system_external(&target);
            let can_write_directly = svc::io::can_write_directly(&target);
            let elapsed = started.elapsed();
            let min_dur = Duration::from_millis(MIN_REFRESH_SPIN_MS);
            if elapsed < min_dur {
                std::thread::sleep(min_dur - elapsed);
            }
            HostsRefreshTaskResult {
                updates,
                local_reloads,
                live_system_external,
                sys_mtime,
                can_write_directly,
            }
        });
}

pub fn on_refresh_finished(state: &mut UiState, res: HostsRefreshTaskResult) {
    state.hosts.refreshing = false;
    state.hosts.refresh_started_at = None;
    state.hosts.live_system_external = res.live_system_external;
    state.hosts.last_sys_hosts_mtime = res.sys_mtime;
    state.hosts.last_sys_hosts_probe = Some(Instant::now());
    state.hosts.can_write_directly = res.can_write_directly;

    for (id, disk_text) in res.local_reloads {
        if let Some(slot) = state.hosts.draft.iter_mut().find(|p| p.meta.id == id)
            && slot.content != disk_text
        {
            slot.content = disk_text;
        }
    }

    let mut err_count = 0usize;
    let mut last_err = None;
    for (id, updated, err) in res.updates {
        if let Some(e) = err {
            err_count += 1;
            last_err = Some(e);
        }
        if let Some(slot) = state.hosts.draft.iter_mut().find(|p| p.meta.id == id) {
            *slot = updated;
        }
    }
    if err_count > 0 {
        state.toast(
            ToastKind::Warning,
            last_err.unwrap_or_else(|| t_pub(MsgKey::HostsDohFailed)),
        );
    } else {
        state.toast(ToastKind::Success, t_pub(MsgKey::HostsToastRefreshed));
    }
    if state.hosts.can_write_directly
        && core_hosts::count_draft_changes(&state.hosts.committed, &state.hosts.draft) > 0
    {
        apply_immediately_if_direct(state);
    }
}

pub fn spawn_acl_change(state: &mut UiState, grant: bool) {
    if state.hosts.op_busy {
        return;
    }
    state.hosts.op_busy = true;
    let custom_path = cfg_map(|c| c.hosts.custom_hosts_path.clone());
    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_HOSTS_ACL, move |_token| {
            let target = svc::io::system_hosts_path(&custom_path);
            let result = if grant {
                svc::elevation::grant_current_user_write(&target)
            } else {
                svc::elevation::restore_default_acl(&target)
            };
            let can_write_directly = svc::io::can_write_directly(&target);
            HostsAclTaskResult {
                granted: grant,
                result,
                can_write_directly,
            }
        });
}

pub fn on_acl_finished(state: &mut UiState, res: HostsAclTaskResult) {
    state.hosts.op_busy = false;
    state.hosts.can_write_directly = res.can_write_directly;
    match res.result {
        Ok(()) => {
            let key = if res.granted {
                MsgKey::HostsToastGranted
            } else {
                MsgKey::HostsToastRevoked
            };
            state.toast(ToastKind::Success, t_pub(key));
        }
        Err(err) => state.toast(ToastKind::Error, err),
    }
}

pub fn move_preset_to_trash(state: &mut UiState, id: &str) {
    let Some(pos) = state
        .hosts
        .draft
        .iter()
        .position(|p| p.meta.id == id && p.meta.source != HostsSourceKind::SystemBase)
    else {
        return;
    };
    let removed = state.hosts.draft.remove(pos);
    let title = removed.meta.title.clone();
    let trash_id = format!("t-{}", svc::store::now_ms());
    let mut stored = removed.clone();
    stored.meta.enabled = false;
    state.hosts.trash.insert(
        0,
        HostsTrashEntry {
            trash_id: trash_id.clone(),
            deleted_at_ms: svc::store::now_ms(),
            preset: stored,
        },
    );
    state.hosts.trash.truncate(MAX_TRASH_ITEMS);
    if state.hosts.selected_id.as_deref() == Some(id) {
        state.hosts.selected_id = None;
    }
    state.toast_undo(
        t_args(MsgKey::HostsToastTrashed, &[&title]),
        UndoPayload::RestoreHostsPreset {
            trash_id,
            preset: removed,
        },
    );
    apply_immediately_if_direct(state);
}

// ============================================================================
// Sticky sub-toolbar
// ============================================================================

pub fn render_header(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    ensure_loaded(state);

    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(8.0)
        .body(|ui| {
            // Left: independent Settings / History / Trash buttons (no noisy counts)
            ui.row().items_center().gap(6.0).body(|ui| {
                if outline_icon_btn(
                    ui,
                    IconName::Settings,
                    crate::t_str(MsgKey::FeatureSettings),
                    false,
                ) {
                    state.hosts.settings_drawer_open = true;
                    state.hosts.settings_drawer_closing = false;
                    state.open_dialog_queue.push("hosts_settings_drawer");
                }
                if ui
                    .button(t_pub(MsgKey::HostsBtnHistory))
                    .outline()
                    .small()
                    .icon(IconName::Clock)
                    .clicked()
                {
                    state.hosts.history_drawer_open = true;
                    state.hosts.history_drawer_closing = false;
                    state.open_dialog_queue.push("hosts_history_drawer");
                }
                if ui
                    .button(t_pub(MsgKey::HostsBtnTrash))
                    .outline()
                    .small()
                    .icon(IconName::Trash)
                    .clicked()
                {
                    state.hosts.trash_drawer_open = true;
                    state.hosts.trash_drawer_closing = false;
                    state.open_dialog_queue.push("hosts_trash_drawer");
                }
            });

            // Right: Primary "New Profile" + rightmost anchored Refresh icon button
            ui.row().items_center().gap(6.0).body(|ui| {
                if ui
                    .button(t_pub(MsgKey::HostsBtnAdd))
                    .primary()
                    .small()
                    .icon(IconName::Plus)
                    .clicked()
                {
                    state.hosts.preset_drawer =
                        Some(HostsPresetDrawer::new_empty(HostsSourceKind::Local));
                    state.open_dialog_queue.push("hosts_preset_drawer");
                }

                if state.hosts.refreshing {
                    let spin_resp = ui
                        .row()
                        .w(28.0)
                        .h(28.0)
                        .rounded(R_CTRL)
                        .bg(if p.dark { p.l2 } else { p.l1 })
                        .border(1.0, p.outline)
                        .items_center()
                        .justify_center()
                        .body_with_response(|ui| {
                            ui.spinner().size(14.0);
                        });
                    ui.tooltip_with(&spin_resp, t_pub(MsgKey::HostsBtnRefreshAll));
                } else {
                    let disabled = state.hosts.op_busy;
                    if outline_icon_btn(
                        ui,
                        IconName::Refresh,
                        crate::t_str(MsgKey::HostsBtnRefreshAll),
                        disabled,
                    ) && !disabled
                    {
                        spawn_refresh(state, None);
                    }
                }
            });
        });
}

// ============================================================================
// Dual-pane workbench body (owns viewport scroll)
// ============================================================================

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    ensure_loaded(state);
    let hosts_cfg = cfg_map(|c| c.hosts.clone());
    poll_external_hosts_change(state, &hosts_cfg.custom_hosts_path, false);

    // Flush debounced auto-apply for local edits in direct-write mode.
    if let Some(deadline) = state.hosts.auto_apply_deadline {
        let now = Instant::now();
        if now >= deadline {
            state.hosts.auto_apply_deadline = None;
            let has_enabled_err = state.hosts.draft.iter().any(|item| {
                item.meta.source == HostsSourceKind::Local
                    && item.meta.enabled
                    && !core_hosts::validate_hosts_text(&item.content)
                        .errors
                        .is_empty()
            });
            if !has_enabled_err
                && core_hosts::count_draft_changes(&state.hosts.committed, &state.hosts.draft) > 0
            {
                apply_immediately_if_direct(state);
            }
        } else {
            ui.request_repaint_after(deadline.saturating_duration_since(now));
        }
    }

    let pending_cnt = state.hosts.pending_count();
    let (merged, mapping_counts, dirty_flags) = get_or_compute_hosts_frame(state, &hosts_cfg);

    ui.row().w_fill().h(Sizing::FILL).gap(12.0).body(|ui| {
        // Left 224px L1 card: Current Hosts + grouped presets list
        ui.column().w(224.0).h(Sizing::FILL).body(|ui| {
            l1_card_fill(ui, p, |ui| {
                render_left_list(
                    ui,
                    p,
                    state,
                    pending_cnt,
                    &merged,
                    &mapping_counts,
                    &dirty_flags,
                );
            });
        });

        // Right flex L1 card: merged preview or selected preset detail/editor
        ui.column().w(Sizing::FILL).h(Sizing::FILL).body(|ui| {
            l1_card_fill(ui, p, |ui| {
                if state.hosts.selected_id.is_none() {
                    render_merged_pane(ui, p, state, &hosts_cfg, pending_cnt, &merged);
                } else {
                    render_preset_pane(ui, p, state, &hosts_cfg);
                }
            });
        });
    });
}

fn render_left_list(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    pending_cnt: usize,
    merged: &core_hosts::MergeResult,
    mapping_counts: &[usize],
    dirty_flags: &[bool],
) {
    let is_merged_sel = state.hosts.selected_id.is_none();
    let enabled_custom_count = state
        .hosts
        .draft
        .iter()
        .filter(|item| item.meta.source != HostsSourceKind::SystemBase && item.meta.enabled)
        .count();
    let meta_text = if pending_cnt > 0 {
        t_args(
            MsgKey::HostsPendingMeta,
            &[&merged.total_mappings.to_string()],
        )
    } else if enabled_custom_count == 0 {
        if merged.total_mappings == 0 {
            t_pub(MsgKey::HostsCurrentNoneMeta)
        } else {
            t_args(
                MsgKey::HostsCurrentBaseOnlyMeta,
                &[&merged.total_mappings.to_string()],
            )
        }
    } else {
        t_args(
            MsgKey::HostsCurrentMeta,
            &[
                &enabled_custom_count.to_string(),
                &merged.total_mappings.to_string(),
            ],
        )
    };

    // Pinned "Current Hosts" row
    ui.column().w_fill().p(3.0).body(|ui| {
        let mut row = ui
            .row()
            .w_fill()
            .px(8.0)
            .py(7.0)
            .rounded(R_ROW)
            .items_center()
            .justify_between()
            .gap(6.0);
        if is_merged_sel {
            row = row.bg(p.primary_container);
        } else {
            row = row.row_interactive(p);
        }
        let resp = row.body_with_response(|ui| {
            ui.row().w(Sizing::FILL).items_center().gap(7.0).body(|ui| {
                ui.icon(IconName::FileText)
                    .size(14.0)
                    .text_color(if is_merged_sel {
                        p.on_primary_container
                    } else {
                        p.primary
                    });
                ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                    ui.text(crate::t_str(MsgKey::HostsCurrentNav))
                        .text_size(FS_BODY)
                        .font_semibold()
                        .text_color(if is_merged_sel {
                            p.on_primary_container
                        } else {
                            p.text1
                        })
                        .truncate();
                    ui.text(&meta_text)
                        .text_size(FS_META)
                        .tabular_nums(true)
                        .text_color(if is_merged_sel {
                            p.on_primary_container
                        } else {
                            p.text3
                        })
                        .truncate();
                });
            });
            if pending_cnt > 0 {
                ui.row()
                    .w(6.0)
                    .h(6.0)
                    .rounded(99.0)
                    .bg(p.warning)
                    .body(|_| {});
            }
        });
        if resp.clicked() {
            state.hosts.selected_id = None;
        }
    });

    row_divider(ui, p);

    // Scrollable presets list grouped by Base / Env / Addon (empty groups hidden)
    let mut select_req: Option<String> = None;
    let mut toggle_req: Option<String> = None;

    ui.scroll().w_fill().h(Sizing::FILL).body(|ui| {
        ui.column().w_fill().p(3.0).gap(2.0).body(|ui| {
            let groups = [
                (HostsGroupKind::Env, MsgKey::HostsGroupEnv),
                (HostsGroupKind::Addon, MsgKey::HostsGroupAddon),
            ];
            let mut rendered_groups = 0usize;
            for (kind, label_key) in groups {
                let indices: Vec<usize> = state
                    .hosts
                    .draft
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| {
                        item.meta.group == kind && item.meta.source != HostsSourceKind::SystemBase
                    })
                    .map(|(i, _)| i)
                    .collect();
                if indices.is_empty() {
                    continue;
                }
                let top_pad = if rendered_groups == 0 { 4.0 } else { 10.0 };
                rendered_groups += 1;
                ui.row().w_fill().pt(top_pad).pb(3.0).px(8.0).body(|ui| {
                    ui.text(t_pub(label_key))
                        .text_size(FS_META)
                        .font_semibold()
                        .text_color(p.text3);
                });

                for idx in indices {
                    let item = &state.hosts.draft[idx];
                    let id = item.meta.id.clone();
                    let is_sel = state.hosts.selected_id.as_deref() == Some(id.as_str());
                    let is_dirty = dirty_flags.get(idx).copied().unwrap_or(false);
                    let icon = match item.meta.source {
                        HostsSourceKind::SystemBase => IconName::Lock,
                        HostsSourceKind::Local => IconName::FileText,
                        HostsSourceKind::RemoteUrl => IconName::Globe,
                        HostsSourceKind::DohDomains => IconName::Server,
                    };
                    let mapping_cnt = mapping_counts.get(idx).copied().unwrap_or(0);
                    let sub = match item.meta.source {
                        HostsSourceKind::DohDomains => {
                            format!("{} · DoH", item.meta.domains.len())
                        }
                        _ => t_args(MsgKey::HostsRowEntries, &[&mapping_cnt.to_string()]),
                    };
                    let mut enabled = item.meta.enabled;

                    let mut row = ui
                        .row()
                        .w_fill()
                        .px(7.0)
                        .py(6.0)
                        .rounded(R_ROW)
                        .items_center()
                        .justify_between()
                        .gap(5.0);
                    if is_sel {
                        row = row.bg(p.primary_container);
                    } else {
                        row = row.row_interactive(p);
                    }
                    let mut sw_changed = false;
                    let row_resp = row.body_with_response(|ui| {
                        ui.row().w(Sizing::FILL).items_center().gap(6.0).body(|ui| {
                            ui.icon(icon).size(13.0).text_color(if is_sel {
                                p.on_primary_container
                            } else {
                                p.text3
                            });
                            ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                                ui.text(&item.meta.title)
                                    .w_fill()
                                    .text_size(FS_CTRL)
                                    .font_medium()
                                    .text_color(if is_sel {
                                        p.on_primary_container
                                    } else {
                                        p.text1
                                    })
                                    .truncate();
                                ui.text(&sub)
                                    .text_size(10.5)
                                    .tabular_nums(true)
                                    .text_color(if item.meta.last_error.is_some() {
                                        p.warning
                                    } else if is_sel {
                                        p.on_primary_container
                                    } else {
                                        p.text3
                                    })
                                    .truncate();
                            });
                        });

                        if is_dirty {
                            ui.row()
                                .w(6.0)
                                .h(6.0)
                                .rounded(99.0)
                                .bg(p.warning)
                                .body(|_| {});
                        }

                        ui.row().w(1.0).h(16.0).bg(p.divider).body(|_| {});

                        if ui.switch(&mut enabled, "").changed() {
                            sw_changed = true;
                            toggle_req = Some(id.clone());
                        }
                    });
                    if row_resp.clicked() && !sw_changed {
                        select_req = Some(id);
                    }
                }
            }
            if rendered_groups == 0 {
                ui.column()
                    .w_fill()
                    .px(12.0)
                    .py(28.0)
                    .items_center()
                    .body(|ui| {
                        ui.text(crate::t_str(MsgKey::HostsListEmpty))
                            .text_size(FS_META)
                            .text_color(p.text3);
                    });
            }
        });
    });

    if let Some(id) = select_req {
        state.hosts.selected_id = Some(id);
    }
    if let Some(id) = toggle_req {
        core_hosts::toggle_preset_in_list(&mut state.hosts.draft, &id);
        apply_immediately_if_direct(state);
    }
}

fn render_merged_pane(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    cfg: &candykit_core::schema::HostsSection,
    pending_cnt: usize,
    merged: &core_hosts::MergeResult,
) {
    let title = t_pub(if pending_cnt > 0 {
        MsgKey::HostsPendingTitle
    } else {
        MsgKey::HostsCurrentTitle
    });
    let active_tag = t_args(
        MsgKey::HostsBadgeActiveCnt,
        &[&merged.total_mappings.to_string()],
    );

    // Header
    ui.row()
        .w_fill()
        .px(14.0)
        .py(9.0)
        .items_center()
        .justify_between()
        .gap(8.0)
        .body(|ui| {
            ui.row().items_center().gap(6.0).body(|ui| {
                ui.text(&title)
                    .text_size(FS_CARD)
                    .font_semibold()
                    .text_color(p.text1);
                pill_tag(ui, p, &active_tag, TagTone::Neutral);
                if merged.duplicate_count > 0 {
                    let dup_key = if cfg.remove_duplicate {
                        MsgKey::HostsBadgeDupCommented
                    } else {
                        MsgKey::HostsBadgeDupOverride
                    };
                    let dup_lbl = t_args(dup_key, &[&merged.duplicate_count.to_string()]);
                    pill_tag(ui, p, &dup_lbl, TagTone::Warning);
                }
            });
            if ui
                .button(crate::t_str(MsgKey::HostsCopyAll))
                .small()
                .clicked()
            {
                crate::startup::copy_text_to_clipboard(&merged.managed_text);
                state.toast(ToastKind::Info, t_pub(MsgKey::HostsCopied));
            }
        });

    row_divider(ui, p);

    // Compact status subbar: write mode + precedence on left, permission state on right
    let mode_short = t_pub(match cfg.write_mode {
        HostsWriteMode::Append => MsgKey::HostsSettingsAppend,
        HostsWriteMode::Overwrite => MsgKey::HostsSettingsOverwrite,
    });
    let perm_short = t_pub(if state.hosts.can_write_directly {
        MsgKey::HostsFooterPermDirect
    } else {
        MsgKey::HostsFooterPermUac
    });
    ui.row()
        .w_fill()
        .px(14.0)
        .py(6.0)
        .items_center()
        .justify_between()
        .gap(8.0)
        .body(|ui| {
            ui.text(format!(
                "{mode_short} · {}",
                t_pub(MsgKey::HostsPrecedenceHint)
            ))
            .text_size(FS_META)
            .text_color(p.text2)
            .truncate();
            ui.text(&perm_short)
                .text_size(FS_META)
                .text_color(p.text3)
                .truncate();
        });

    row_divider(ui, p);

    // Native selectable read-only merged preview
    let has_custom = state.hosts.has_custom_presets();
    let mut open_new_kind: Option<HostsSourceKind> = None;

    render_readonly_lines(ui, p, &merged.managed_text);

    // Empty-state onboarding docked cleanly below when 0 custom presets exist
    if !has_custom {
        row_divider(ui, p);
        ui.column().w_fill().p(12.0).body(|ui| {
            ui.column()
                .w_fill()
                .p(14.0)
                .rounded(R_ROW)
                .bg(p.l0)
                .border(1.0, p.outline)
                .items_center()
                .gap(6.0)
                .body(|ui| {
                    ui.text(crate::t_str(MsgKey::HostsEmptyTitle))
                        .text_size(FS_BODY)
                        .font_semibold()
                        .text_color(p.text1);
                    ui.text(crate::t_str(MsgKey::HostsEmptyDesc))
                        .text_size(FS_SUB)
                        .text_color(p.text3);
                    ui.row().pt(4.0).gap(8.0).body(|ui| {
                        if ui
                            .button(t_pub(MsgKey::HostsEmptyAddLocal))
                            .small()
                            .clicked()
                        {
                            open_new_kind = Some(HostsSourceKind::Local);
                        }
                        if ui
                            .button(t_pub(MsgKey::HostsEmptyAddRemote))
                            .small()
                            .clicked()
                        {
                            open_new_kind = Some(HostsSourceKind::RemoteUrl);
                        }
                    });
                });
        });
    }

    if let Some(kind) = open_new_kind {
        state.hosts.preset_drawer = Some(HostsPresetDrawer::new_empty(kind));
        state.open_dialog_queue.push("hosts_preset_drawer");
    }
}

fn render_preset_pane(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    cfg: &candykit_core::schema::HostsSection,
) {
    let Some(sel_id) = state.hosts.selected_id.clone() else {
        return;
    };
    let Some(idx) = state
        .hosts
        .draft
        .iter()
        .position(|item| item.meta.id == sel_id)
    else {
        state.hosts.selected_id = None;
        return;
    };

    let preset_meta = state.hosts.draft[idx].meta.clone();
    if preset_meta.source == HostsSourceKind::SystemBase {
        state.hosts.selected_id = None;
        return;
    }
    let peers: Vec<usize> = state
        .hosts
        .draft
        .iter()
        .enumerate()
        .filter(|(_, x)| {
            x.meta.group == preset_meta.group && x.meta.source != HostsSourceKind::SystemBase
        })
        .map(|(i, _)| i)
        .collect();
    let peer_pos = peers.iter().position(|&i| i == idx).unwrap_or(0);
    let can_up = peer_pos > 0;
    let can_down = peer_pos + 1 < peers.len();

    let group_badge = t_pub(match preset_meta.group {
        HostsGroupKind::Env => MsgKey::HostsBadgeEnv,
        HostsGroupKind::Addon | HostsGroupKind::Base => MsgKey::HostsBadgeAddon,
    });

    let local_validation = (preset_meta.source == HostsSourceKind::Local)
        .then(|| core_hosts::validate_hosts_text(&state.hosts.draft[idx].content));

    let mut do_move: Option<isize> = None;
    let mut do_edit = false;
    let mut do_delete = false;
    let mut do_sync = false;
    let mut do_ext_edit = false;

    // Header
    ui.row()
        .w_fill()
        .px(14.0)
        .py(9.0)
        .items_center()
        .justify_between()
        .gap(8.0)
        .body(|ui| {
            ui.row().w(Sizing::FILL).items_center().gap(6.0).body(|ui| {
                ui.text(&preset_meta.title)
                    .text_size(FS_CARD)
                    .font_semibold()
                    .text_color(p.text1)
                    .truncate();
                pill_tag(ui, p, &group_badge, TagTone::Neutral);
                if let Some(ref val) = local_validation {
                    let stat_lbl = if !val.errors.is_empty() {
                        t_args(MsgKey::HostsLocalErrCnt, &[&val.errors.len().to_string()])
                    } else {
                        t_args(
                            MsgKey::HostsLocalValidCnt,
                            &[&val.mapping_count.to_string()],
                        )
                    };
                    ui.text(&stat_lbl)
                        .text_size(FS_META)
                        .tabular_nums(true)
                        .text_color(if val.errors.is_empty() {
                            p.text3
                        } else {
                            p.error
                        });
                }
            });

            ui.row().items_center().gap(4.0).body(|ui| {
                match preset_meta.source {
                    HostsSourceKind::RemoteUrl => {
                        if ui
                            .button(t_pub(MsgKey::HostsBtnSyncOne))
                            .small()
                            .disabled(state.hosts.refreshing)
                            .clicked()
                        {
                            do_sync = true;
                        }
                    }
                    HostsSourceKind::DohDomains => {
                        if ui
                            .button(t_pub(MsgKey::HostsBtnResolveDoh))
                            .small()
                            .disabled(state.hosts.refreshing)
                            .clicked()
                        {
                            do_sync = true;
                        }
                    }
                    HostsSourceKind::Local => {
                        if ui
                            .button(crate::t_str(MsgKey::HostsBtnExtEdit))
                            .small()
                            .clicked()
                        {
                            do_ext_edit = true;
                        }
                    }
                    HostsSourceKind::SystemBase => {}
                }

                {
                    if ui
                        .button("")
                        .ghost()
                        .small()
                        .icon(IconName::ChevronUp)
                        .icon_only()
                        .tooltip(crate::t_str(MsgKey::HostsBtnMoveUp))
                        .disabled(!can_up)
                        .clicked()
                        && can_up
                    {
                        do_move = Some(-1);
                    }

                    if ui
                        .button("")
                        .ghost()
                        .small()
                        .icon(IconName::ChevronDown)
                        .icon_only()
                        .tooltip(crate::t_str(MsgKey::HostsBtnMoveDown))
                        .disabled(!can_down)
                        .clicked()
                        && can_down
                    {
                        do_move = Some(1);
                    }

                    if ui
                        .button("")
                        .ghost()
                        .small()
                        .icon(IconName::Edit)
                        .icon_only()
                        .tooltip(crate::t_str(MsgKey::HostsBtnEditInfo))
                        .clicked()
                    {
                        do_edit = true;
                    }

                    if ui
                        .button("")
                        .ghost()
                        .small()
                        .icon(IconName::Trash)
                        .icon_only()
                        .tooltip(crate::t_str(MsgKey::HostsBtnDelete))
                        .clicked()
                    {
                        do_delete = true;
                    }
                }
            });
        });

    row_divider(ui, p);

    // Body by source kind
    match preset_meta.source {
        HostsSourceKind::Local => {
            // Native cpui monospace unframed multiline textarea with subtle IP / error highlights
            let ip_bg = ip_highlight_bg(p);
            let err_bg = err_highlight_bg(p);
            let (ip_ranges, err_ranges) = collect_hosts_highlights(&state.hosts.draft[idx].content);
            let mut local_edited = false;
            ui.column()
                .w_fill()
                .h(Sizing::FILL)
                .px(8.0)
                .py(6.0)
                .body(|ui| {
                    let mut ta = ui
                        .textarea(&mut state.hosts.draft[idx].content)
                        .mono()
                        .no_wrap()
                        .unframed()
                        .w_fill()
                        .h_fill()
                        .placeholder("# 127.0.0.1  example.local");
                    for r in ip_ranges {
                        ta = ta.highlight(r, ip_bg);
                    }
                    for r in err_ranges {
                        ta = ta.highlight(r, err_bg);
                    }
                    if ta.changed() {
                        local_edited = true;
                    }
                });
            if local_edited && state.hosts.can_write_directly {
                state.hosts.auto_apply_deadline = Some(Instant::now() + Duration::from_millis(700));
            }

            if let Some(first_err) = local_validation.as_ref().and_then(|v| v.errors.first()) {
                row_divider(ui, p);
                ui.row()
                    .w_fill()
                    .px(14.0)
                    .py(6.0)
                    .items_center()
                    .body(|ui| {
                        ui.text(t_args(
                            MsgKey::HostsLocalErrFooter,
                            &[&first_err.line_no.to_string()],
                        ))
                        .text_size(FS_META)
                        .text_color(p.error)
                        .truncate();
                    });
            }
        }
        HostsSourceKind::RemoteUrl => {
            ui.row()
                .w_fill()
                .px(14.0)
                .py(6.0)
                .items_center()
                .justify_between()
                .gap(8.0)
                .body(|ui| {
                    ui.text(&preset_meta.url)
                        .mono()
                        .text_size(FS_META)
                        .text_color(p.text2)
                        .truncate();
                });
            row_divider(ui, p);

            if let Some(ref err_msg) = preset_meta.last_error {
                ui.row()
                    .w_fill()
                    .px(14.0)
                    .py(6.0)
                    .bg(p.warning_bg)
                    .items_center()
                    .justify_between()
                    .gap(8.0)
                    .body(|ui| {
                        ui.text(err_msg)
                            .w(Sizing::FILL)
                            .text_size(FS_META)
                            .text_color(p.warning)
                            .truncate();
                        if ui
                            .button(t_pub(MsgKey::HostsRetry))
                            .outline()
                            .small()
                            .clicked()
                        {
                            do_sync = true;
                        }
                    });
                row_divider(ui, p);
            }

            render_readonly_lines(ui, p, &state.hosts.draft[idx].content);
        }
        HostsSourceKind::DohDomains => {
            let prov_lbl = doh_provider_spec(cfg.doh_provider)
                .map(|s| s.label)
                .unwrap_or("Custom DoH");
            ui.row()
                .w_fill()
                .px(14.0)
                .py(6.0)
                .items_center()
                .justify_between()
                .gap(8.0)
                .body(|ui| {
                    let _ = segmented_choice(
                        ui,
                        p,
                        &mut state.hosts.doh_view_text,
                        &[
                            (false, crate::t_str(MsgKey::HostsDohTabStatus)),
                            (true, crate::t_str(MsgKey::HostsDohTabText)),
                        ],
                    );
                    ui.text(prov_lbl)
                        .text_size(FS_META)
                        .text_color(p.text3)
                        .truncate();
                });
            row_divider(ui, p);

            if state.hosts.doh_view_text {
                render_readonly_lines(ui, p, &state.hosts.draft[idx].content);
            } else {
                ui.scroll().w_fill().h(Sizing::FILL).body(|ui| {
                    ui.column().w_fill().p(12.0).gap(6.0).body(|ui| {
                        for item in &state.hosts.draft[idx].meta.domains {
                            let (tone, st_lbl) = match item.status {
                                DomainResolveStatus::Resolved => {
                                    (TagTone::Success, t_pub(MsgKey::HostsDohResolved))
                                }
                                DomainResolveStatus::Stale => {
                                    (TagTone::Warning, t_pub(MsgKey::HostsDohStale))
                                }
                                DomainResolveStatus::Failed => {
                                    (TagTone::Error, t_pub(MsgKey::HostsDohFailed))
                                }
                            };
                            ui.row()
                                .w_fill()
                                .px(10.0)
                                .py(8.0)
                                .rounded(R_ROW)
                                .bg(p.l0)
                                .border(1.0, p.outline)
                                .items_center()
                                .justify_between()
                                .gap(8.0)
                                .body(|ui| {
                                    ui.column().w(Sizing::FILL).gap(2.0).body(|ui| {
                                        ui.text(&item.domain)
                                            .mono()
                                            .text_size(FS_CTRL)
                                            .font_medium()
                                            .text_color(p.text1)
                                            .truncate();
                                        if !item.ip.is_empty() {
                                            ui.text(&item.ip)
                                                .mono()
                                                .text_size(FS_META)
                                                .text_color(p.primary_variant)
                                                .truncate();
                                        }
                                    });
                                    pill_tag(ui, p, &st_lbl, tone);
                                });
                        }
                    });
                });
            }
        }
        HostsSourceKind::SystemBase => {}
    }

    // Apply deferred actions
    if let Some(delta) = do_move {
        core_hosts::move_preset_in_group(&mut state.hosts.draft, &sel_id, delta);
        apply_immediately_if_direct(state);
    }
    if do_edit {
        let preset_clone = state.hosts.draft[idx].clone();
        state.hosts.preset_drawer = Some(HostsPresetDrawer::from_preset(&preset_clone));
        state.open_dialog_queue.push("hosts_preset_drawer");
    }
    if do_delete {
        move_preset_to_trash(state, &sel_id);
    }
    if do_sync {
        spawn_refresh(state, Some(sel_id));
    }
    if do_ext_edit {
        let preset_clone = state.hosts.draft[idx].clone();
        if let Err(err) = svc::open_preset_external(&preset_clone) {
            state.toast(ToastKind::Error, err);
        }
    }
}

fn ip_highlight_bg(p: &CandyPalette) -> cpui::Color {
    p.primary.alpha(if p.dark { 0.16 } else { 0.11 })
}

fn err_highlight_bg(p: &CandyPalette) -> cpui::Color {
    p.error.alpha(if p.dark { 0.20 } else { 0.14 })
}

/// Computes UTF-8 byte ranges for valid IP tokens and invalid lines in a hosts
/// buffer so `cpui::textarea::highlight` and read-only views share one visual style.
fn collect_hosts_highlights(
    text: &str,
) -> (Vec<std::ops::Range<usize>>, Vec<std::ops::Range<usize>>) {
    let mut ip_ranges = Vec::new();
    let mut err_ranges = Vec::new();
    let mut offset = 0usize;

    for raw_line in text.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let line_len = line.len();
        let before_comment = match line.find('#') {
            Some(pos) => &line[..pos],
            None => line,
        };
        let trimmed_start_len = before_comment.len() - before_comment.trim_start().len();
        let trimmed = before_comment.trim();
        if !trimmed.is_empty() {
            let mut parts = trimmed.split_whitespace();
            if let Some(ip) = parts.next() {
                let has_host = parts.next().is_some();
                if has_host && core_hosts::parse_ip_version(ip).is_some() {
                    let ip_start = offset + trimmed_start_len;
                    ip_ranges.push(ip_start..ip_start + ip.len());
                } else {
                    let err_start = offset + trimmed_start_len;
                    err_ranges.push(err_start..offset + line_len);
                }
            }
        }
        offset += raw_line.len();
    }
    (ip_ranges, err_ranges)
}

fn render_readonly_lines(ui: &mut Ui<'_>, p: &CandyPalette, content: &str) {
    let err_bg = err_highlight_bg(p);
    let push_line = |t: &mut cpui::RichTextUi<'_, '_, ()>, raw_line: &str| {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        if trimmed.starts_with("# ===") && trimmed.ends_with("===") {
            t.bold(line).mono().text_color(p.text2);
        } else if trimmed.starts_with("# repeated:") {
            t.text(line).mono().text_color(p.warning);
        } else if trimmed.starts_with('#') {
            t.text(line).mono().text_color(p.text3);
        } else {
            let (before_hash, hash_part) = match line.find('#') {
                Some(pos) => (&line[..pos], Some(&line[pos..])),
                None => (line, None),
            };
            let lead_len = before_hash.len() - before_hash.trim_start().len();
            let after_lead = &before_hash[lead_len..];
            let mut parts = after_lead.split_whitespace();
            let valid_ip_len = parts.next().and_then(|ip| {
                let has_host = parts.next().is_some();
                (has_host && core_hosts::parse_ip_version(ip).is_some()).then_some(ip.len())
            });
            if let Some(ip_len) = valid_ip_len {
                if lead_len > 0 {
                    t.text(&before_hash[..lead_len]).mono().text_color(p.text1);
                }
                let ip_slice = &after_lead[..ip_len];
                let hosts_slice = &after_lead[ip_len..];
                t.text(ip_slice).mono().text_color(p.primary_variant);
                if !hosts_slice.is_empty() {
                    t.text(hosts_slice).mono().text_color(p.text1);
                }
                if let Some(comment) = hash_part {
                    t.text(comment).mono().text_color(p.text3);
                }
            } else {
                t.text(line).mono().text_color(p.error).bg(err_bg);
            }
        }
    };

    // Virtualize large hosts files (e.g. 10k+ line adblock/GitHub lists) so only
    // the ~25 visible rows are highlighted per frame.
    const VIRTUAL_LINE_THRESHOLD: usize = 400;
    let lines_vec: Vec<&str> = content.lines().collect();
    if lines_vec.len() > VIRTUAL_LINE_THRESHOLD {
        ui.column()
            .w_fill()
            .h(Sizing::FILL)
            .px(14.0)
            .py(6.0)
            .body(|ui| {
                ui.list(lines_vec.len())
                    .row_height(19.0)
                    .h_fill()
                    .show(|ui, idx| {
                        let raw_line = lines_vec[idx];
                        ui.row().w_fill().h(19.0).items_center().body(|ui| {
                            ui.rich_text::<()>(|t| push_line(t, raw_line))
                                .text_size(FS_SUB)
                                .line_height(19.0)
                                .tabular_nums(true)
                                .w_fill()
                                .selectable();
                        });
                    });
            });
        return;
    }

    ui.scroll().w_fill().h(Sizing::FILL).body(|ui| {
        ui.column().w_fill().px(14.0).py(10.0).body(|ui| {
            ui.rich_text::<()>(|t| {
                let mut first = true;
                for raw_line in &lines_vec {
                    if !first {
                        t.text("\n").mono();
                    }
                    first = false;
                    push_line(t, raw_line);
                }
            })
            .text_size(FS_SUB)
            .line_height(19.0)
            .tabular_nums(true)
            .w_fill()
            .selectable();
        });
    });
}

/// Renders all Hosts drawers and modals (wired via `PAGES` table).
pub fn render_overlays(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    drawers::render_settings_drawer(ui, p, state);
    drawers::render_history_drawer(ui, p, state);
    drawers::render_trash_drawer(ui, p, state);
    drawers::render_preset_drawer(ui, p, state);
    drawers::render_apply_modal(ui, p, state);
    drawers::render_empty_trash_modal(ui, p, state);
}

pub fn overlay_open(state: &UiState) -> bool {
    state.hosts.settings_drawer_open
        || state.hosts.history_drawer_open
        || state.hosts.trash_drawer_open
        || state.hosts.preset_drawer.is_some()
        || state.hosts.apply_modal_open
        || state.hosts.empty_trash_modal_open
}
