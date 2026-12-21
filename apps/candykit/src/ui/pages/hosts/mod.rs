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
    HostsTrashEntry, HostsWriteMode, MAX_TRASH_ITEMS, MergedLine, SYSTEM_PRESET_ID,
    doh_provider_spec,
};
use cpui::{IconName, Sizing, Ui};

use crate::hosts as svc;
use crate::ui::state::{HostsPresetDrawer, ToastKind, UiState, UndoPayload};
use crate::ui::tokens::{CandyPalette, FS_BODY, FS_CARD, FS_CTRL, FS_META, FS_SUB, R_CTRL, R_ROW};
use crate::ui::widgets::{
    ContainerDynExt, TagTone, UiDynExt, l1_card_fill, outline_icon_btn, pill_tag, row_divider,
    segmented_theme,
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

pub fn spawn_apply(state: &mut UiState, grant_acl: bool, custom_label: Option<String>) {
    if state.hosts.op_busy {
        return;
    }
    state.hosts.op_busy = true;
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
            }
        });
}

pub fn on_apply_finished(state: &mut UiState, res: HostsApplyTaskResult) {
    state.hosts.op_busy = false;
    state.hosts.silent_applying = false;
    state.hosts.can_write_directly = res.can_write_directly;
    match res.outcome {
        Ok(outcome) => {
            state.hosts.committed = res.presets.clone();
            state.hosts.draft = res.presets;
            state.hosts.history = res.history;
            state.hosts.committed_trash = res.trash.clone();
            state.hosts.trash = res.trash;
            let custom_path = cfg_map(|c| c.hosts.custom_hosts_path.clone());
            poll_external_hosts_change(state, &custom_path, true);
            if outcome.unchanged {
                state.toast(ToastKind::Info, t_pub("hosts_toast_unchanged"));
            } else if let Some(cmd_err) = outcome.post_cmd_error {
                state.toast(
                    ToastKind::Warning,
                    format!("{} ({cmd_err})", t_pub("hosts_toast_applied")),
                );
            } else {
                state.toast(ToastKind::Success, t_pub("hosts_toast_applied"));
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
            last_err.unwrap_or_else(|| t_pub("hosts_doh_failed")),
        );
    } else {
        state.toast(ToastKind::Success, t_pub("hosts_toast_refreshed"));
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
                "hosts_toast_granted"
            } else {
                "hosts_toast_revoked"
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
        t_args("hosts_toast_trashed", &[&title]),
        UndoPayload::RestoreHostsPreset {
            trash_id,
            preset: removed,
        },
    );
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
                if ui
                    .button(t_pub("hosts_btn_settings"))
                    .outline()
                    .small()
                    .icon(IconName::Settings)
                    .clicked()
                {
                    state.hosts.settings_drawer_open = true;
                    state.hosts.settings_drawer_closing = false;
                    state.open_dialog_queue.push("hosts_settings_drawer");
                }
                if ui
                    .button(t_pub("hosts_btn_history"))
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
                    .button(t_pub("hosts_btn_trash"))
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
                    .button(t_pub("hosts_btn_add"))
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
                    ui.tooltip_with(&spin_resp, t_pub("hosts_btn_refresh_all"));
                } else {
                    let disabled = state.hosts.op_busy;
                    if outline_icon_btn(
                        ui,
                        IconName::Refresh,
                        &t_pub("hosts_btn_refresh_all"),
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
    let pending_cnt = state.hosts.pending_count();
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
                    live.meta.title = t_pub("hosts_live_system_title");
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
    let merged = core_hosts::merge_presets(&preview_presets, hosts_cfg.remove_duplicate);

    ui.row().w_fill().h(Sizing::FILL).gap(12.0).body(|ui| {
        // Left 224px L1 card: Current Hosts + grouped presets list
        ui.column().w(224.0).h(Sizing::FILL).body(|ui| {
            l1_card_fill(ui, p, |ui| {
                render_left_list(ui, p, state, pending_cnt, &merged);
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
) {
    let is_merged_sel = state.hosts.selected_id.is_none();
    let enabled_custom_count = state
        .hosts
        .draft
        .iter()
        .filter(|item| item.meta.source != HostsSourceKind::SystemBase && item.meta.enabled)
        .count();
    let meta_text = if pending_cnt > 0 {
        t_args("hosts_pending_meta", &[&merged.total_mappings.to_string()])
    } else if enabled_custom_count == 0 {
        t_args(
            "hosts_current_base_only_meta",
            &[&merged.total_mappings.to_string()],
        )
    } else {
        t_args(
            "hosts_current_meta",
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
                    ui.text(t_pub("hosts_current_nav"))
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
                (HostsGroupKind::Env, "hosts_group_env"),
                (HostsGroupKind::Addon, "hosts_group_addon"),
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
                    let is_dirty = state.hosts.is_preset_dirty(item);
                    let icon = match item.meta.source {
                        HostsSourceKind::SystemBase => IconName::Lock,
                        HostsSourceKind::Local => IconName::FileText,
                        HostsSourceKind::RemoteUrl => IconName::Globe,
                        HostsSourceKind::DohDomains => IconName::Server,
                    };
                    let mapping_cnt = core_hosts::validate_hosts_text(&item.content).mapping_count;
                    let sub = match item.meta.source {
                        HostsSourceKind::DohDomains => {
                            format!("{} · DoH", item.meta.domains.len())
                        }
                        _ => t_args("hosts_row_entries", &[&mapping_cnt.to_string()]),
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
                        ui.text(t_pub("hosts_list_empty"))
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
        "hosts_pending_title"
    } else {
        "hosts_current_title"
    });
    let active_tag = t_args(
        "hosts_badge_active_cnt",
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
                        "hosts_badge_dup_commented"
                    } else {
                        "hosts_badge_dup_override"
                    };
                    let dup_lbl = t_args(dup_key, &[&merged.duplicate_count.to_string()]);
                    pill_tag(ui, p, &dup_lbl, TagTone::Warning);
                }
            });
            if ui.button(t_pub("hosts_copy_all")).small().clicked() {
                crate::startup::copy_text_to_clipboard(&merged.managed_text);
                state.toast(ToastKind::Info, t_pub("hosts_copied"));
            }
        });

    row_divider(ui, p);

    // Subbar
    let mode_sub = t_pub(match cfg.write_mode {
        HostsWriteMode::Append => "hosts_mode_append_sub",
        HostsWriteMode::Overwrite => "hosts_mode_overwrite_sub",
    });
    ui.row()
        .w_fill()
        .px(14.0)
        .py(6.0)
        .bg(p.l0)
        .items_center()
        .justify_between()
        .gap(8.0)
        .body(|ui| {
            ui.text(&mode_sub)
                .text_size(FS_SUB)
                .text_color(p.text2)
                .truncate();
            ui.text(t_pub("hosts_precedence_hint"))
                .text_size(FS_META)
                .text_color(p.text3);
        });

    row_divider(ui, p);

    // Scrollable merged preview body
    let has_custom = state.hosts.has_custom_presets();
    let mut open_new_kind: Option<HostsSourceKind> = None;

    ui.scroll().w_fill().h(Sizing::FILL).body(|ui| {
        ui.column().w_fill().py(4.0).body(|ui| {
            let mut line_no = 1usize;
            for item in &merged.lines {
                match item {
                    MergedLine::PresetHeader { title, .. } => {
                        if line_no > 1 {
                            row_divider(ui, p);
                        }
                        ui.row().w_fill().px(12.0).py(4.0).bg(p.l0).body(|ui| {
                            ui.text(format!("# {title}"))
                                .text_size(FS_META)
                                .font_semibold()
                                .text_color(p.text2)
                                .truncate();
                        });
                        row_divider(ui, p);
                    }
                    MergedLine::Comment(txt) => {
                        ui.row().w_fill().px(12.0).py(1.5).gap(8.0).body(|ui| {
                            ui.text(format!("{line_no:>3}"))
                                .mono()
                                .text_size(FS_META)
                                .tabular_nums(true)
                                .text_color(p.text3);
                            ui.text(txt)
                                .mono()
                                .text_size(FS_SUB)
                                .text_color(p.text3)
                                .truncate();
                        });
                        line_no += 1;
                    }
                    MergedLine::Entry {
                        ip,
                        hosts,
                        comment,
                        duplicate_of,
                        commented_as_duplicate,
                        ..
                    } => {
                        let is_dup = duplicate_of.is_some();
                        let mut row = ui
                            .row()
                            .w_fill()
                            .px(12.0)
                            .py(2.0)
                            .items_center()
                            .justify_between()
                            .gap(8.0);
                        if is_dup {
                            row = row.bg(p.warning_bg);
                        }
                        row.body(|ui| {
                            ui.row().w(Sizing::FILL).items_center().gap(8.0).body(|ui| {
                                ui.text(format!("{line_no:>3}"))
                                    .mono()
                                    .text_size(FS_META)
                                    .tabular_nums(true)
                                    .text_color(p.text3);
                                if *commented_as_duplicate {
                                    ui.text(format!("# repeated: {ip} {hosts}"))
                                        .mono()
                                        .text_size(FS_SUB)
                                        .text_color(p.text3)
                                        .truncate();
                                } else {
                                    ui.row().w(128.0).items_center().body(|ui| {
                                        ui.row().px(4.0).rounded(3.0).bg(ip_highlight_bg(p)).body(
                                            |ui| {
                                                ui.text(ip)
                                                    .mono()
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text1);
                                            },
                                        );
                                    });
                                    let host_line = if comment.is_empty() {
                                        hosts.clone()
                                    } else {
                                        format!("{hosts}  # {comment}")
                                    };
                                    ui.text(host_line)
                                        .mono()
                                        .text_size(FS_SUB)
                                        .text_color(p.text1)
                                        .truncate();
                                }
                            });
                            if let Some(dup) = duplicate_of {
                                ui.text(&dup.preset_title)
                                    .text_size(10.5)
                                    .text_color(p.warning)
                                    .truncate();
                            }
                        });
                        line_no += 1;
                    }
                }
            }

            // Empty-state onboarding when 0 custom presets exist
            if !has_custom {
                ui.column().w_fill().p(14.0).body(|ui| {
                    ui.column()
                        .w_fill()
                        .p(16.0)
                        .rounded(R_ROW)
                        .bg(p.l0)
                        .border(1.0, p.outline)
                        .items_center()
                        .gap(8.0)
                        .body(|ui| {
                            ui.text(t_pub("hosts_empty_title"))
                                .text_size(FS_BODY)
                                .font_semibold()
                                .text_color(p.text1);
                            ui.text(t_pub("hosts_empty_desc"))
                                .text_size(FS_SUB)
                                .text_color(p.text3);
                            ui.row().pt(4.0).gap(8.0).body(|ui| {
                                if ui.button(t_pub("hosts_empty_add_local")).small().clicked() {
                                    open_new_kind = Some(HostsSourceKind::Local);
                                }
                                if ui.button(t_pub("hosts_empty_add_remote")).small().clicked() {
                                    open_new_kind = Some(HostsSourceKind::RemoteUrl);
                                }
                            });
                        });
                });
            }
        });
    });

    if let Some(kind) = open_new_kind {
        state.hosts.preset_drawer = Some(HostsPresetDrawer::new_empty(kind));
        state.open_dialog_queue.push("hosts_preset_drawer");
    }

    row_divider(ui, p);

    // Footer
    let perm_hint = t_pub(if state.hosts.can_write_directly {
        "hosts_footer_perm_direct"
    } else {
        "hosts_footer_perm_uac"
    });
    ui.row()
        .w_fill()
        .px(14.0)
        .py(6.0)
        .justify_between()
        .items_center()
        .gap(8.0)
        .body(|ui| {
            ui.text(t_pub("hosts_footer_ipv"))
                .text_size(FS_META)
                .text_color(p.text3)
                .truncate();
            ui.text(&perm_hint)
                .text_size(FS_META)
                .text_color(p.text3)
                .truncate();
        });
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
        HostsGroupKind::Env => "hosts_badge_env",
        HostsGroupKind::Addon | HostsGroupKind::Base => "hosts_badge_addon",
    });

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
            });

            ui.row().items_center().gap(4.0).body(|ui| {
                match preset_meta.source {
                    HostsSourceKind::RemoteUrl => {
                        if ui
                            .button(t_pub("hosts_btn_sync_one"))
                            .small()
                            .disabled(state.hosts.refreshing)
                            .clicked()
                        {
                            do_sync = true;
                        }
                    }
                    HostsSourceKind::DohDomains => {
                        if ui
                            .button(t_pub("hosts_btn_resolve_doh"))
                            .small()
                            .disabled(state.hosts.refreshing)
                            .clicked()
                        {
                            do_sync = true;
                        }
                    }
                    HostsSourceKind::Local => {
                        if ui.button(t_pub("hosts_btn_ext_edit")).small().clicked() {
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
                        .tooltip(t_pub("hosts_btn_move_up"))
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
                        .tooltip(t_pub("hosts_btn_move_down"))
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
                        .tooltip(t_pub("hosts_btn_edit_info"))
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
                        .tooltip(t_pub("hosts_btn_delete"))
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
            let validation = core_hosts::validate_hosts_text(&state.hosts.draft[idx].content);
            let stat_lbl = if !validation.errors.is_empty() {
                t_args(
                    "hosts_local_err_cnt",
                    &[&validation.errors.len().to_string()],
                )
            } else {
                t_args(
                    "hosts_local_valid_cnt",
                    &[&validation.mapping_count.to_string()],
                )
            };
            ui.row()
                .w_fill()
                .px(14.0)
                .py(6.0)
                .bg(p.l0)
                .items_center()
                .justify_between()
                .gap(8.0)
                .body(|ui| {
                    ui.text(t_pub("hosts_local_sub"))
                        .text_size(FS_SUB)
                        .text_color(p.text2)
                        .truncate();
                    ui.text(&stat_lbl)
                        .text_size(FS_META)
                        .tabular_nums(true)
                        .text_color(if validation.errors.is_empty() {
                            p.text3
                        } else {
                            p.error
                        });
                });
            row_divider(ui, p);

            // Native cpui monospace unframed multiline textarea with subtle IP / error highlights
            let ip_bg = ip_highlight_bg(p);
            let err_bg = err_highlight_bg(p);
            let (ip_ranges, err_ranges) = collect_hosts_highlights(&state.hosts.draft[idx].content);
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
                });

            row_divider(ui, p);
            ui.row()
                .w_fill()
                .px(14.0)
                .py(6.0)
                .justify_between()
                .items_center()
                .body(|ui| {
                    if let Some(first_err) = validation.errors.first() {
                        ui.text(t_args(
                            "hosts_local_err_footer",
                            &[&first_err.line_no.to_string()],
                        ))
                        .text_size(FS_META)
                        .text_color(p.error)
                        .truncate();
                    } else {
                        ui.text(t_pub("hosts_local_ok_footer"))
                            .text_size(FS_META)
                            .text_color(p.text3);
                    }
                });
        }
        HostsSourceKind::RemoteUrl => {
            ui.row()
                .w_fill()
                .px(14.0)
                .py(6.0)
                .bg(p.l0)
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
                        if ui.button(t_pub("hosts_retry")).outline().small().clicked() {
                            do_sync = true;
                        }
                    });
                row_divider(ui, p);
            }

            render_readonly_lines(ui, p, &state.hosts.draft[idx].content);
            row_divider(ui, p);
            ui.row().w_fill().px(14.0).py(6.0).body(|ui| {
                ui.text(t_pub("hosts_remote_footer"))
                    .text_size(FS_META)
                    .text_color(p.text3)
                    .truncate();
            });
        }
        HostsSourceKind::DohDomains => {
            let prov_lbl = doh_provider_spec(cfg.doh_provider)
                .map(|s| s.label)
                .unwrap_or("Custom DoH");
            ui.row()
                .w_fill()
                .px(14.0)
                .py(6.0)
                .bg(p.l0)
                .items_center()
                .justify_between()
                .gap(8.0)
                .body(|ui| {
                    let seg_th = segmented_theme(ui, p);
                    ui.with_theme_body(seg_th, |ui| {
                        ui.segmented(&mut state.hosts.doh_view_text)
                            .small()
                            .children(|g| {
                                g.item(false, t_pub("hosts_doh_tab_status"));
                                g.item(true, t_pub("hosts_doh_tab_text"));
                            });
                    });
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
                                    (TagTone::Success, t_pub("hosts_doh_resolved"))
                                }
                                DomainResolveStatus::Stale => {
                                    (TagTone::Warning, t_pub("hosts_doh_stale"))
                                }
                                DomainResolveStatus::Failed => {
                                    (TagTone::Error, t_pub("hosts_doh_failed"))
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

            row_divider(ui, p);
            ui.row().w_fill().px(14.0).py(6.0).body(|ui| {
                ui.text(t_pub("hosts_doh_footer"))
                    .text_size(FS_META)
                    .text_color(p.text3)
                    .truncate();
            });
        }
        HostsSourceKind::SystemBase => {}
    }

    // Apply deferred actions
    if let Some(delta) = do_move {
        core_hosts::move_preset_in_group(&mut state.hosts.draft, &sel_id, delta);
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
    let ip_bg = ip_highlight_bg(p);
    let err_bg = err_highlight_bg(p);
    ui.scroll().w_fill().h(Sizing::FILL).body(|ui| {
        ui.column().w_fill().py(6.0).body(|ui| {
            for (i, line) in content.lines().enumerate() {
                let trimmed = line.trim();
                let is_comment = trimmed.starts_with('#');
                ui.row()
                    .w_fill()
                    .px(12.0)
                    .py(1.5)
                    .items_center()
                    .gap(8.0)
                    .body(|ui| {
                        ui.text(format!("{:>3}", i + 1))
                            .mono()
                            .text_size(FS_META)
                            .tabular_nums(true)
                            .text_color(p.text3);
                        if trimmed.is_empty() || is_comment {
                            ui.text(line)
                                .mono()
                                .text_size(FS_SUB)
                                .text_color(p.text3)
                                .truncate();
                        } else {
                            let (before_comment, comment_part) = match line.split_once('#') {
                                Some((a, b)) => (a.trim(), Some(b.trim())),
                                None => (trimmed, None),
                            };
                            let mut parts = before_comment.split_whitespace();
                            if let Some(ip) = parts.next() {
                                let hosts: Vec<&str> = parts.collect();
                                if !hosts.is_empty() && core_hosts::parse_ip_version(ip).is_some() {
                                    ui.row().w(128.0).items_center().body(|ui| {
                                        ui.row().px(4.0).rounded(3.0).bg(ip_bg).body(|ui| {
                                            ui.text(ip)
                                                .mono()
                                                .text_size(FS_SUB)
                                                .text_color(p.text1);
                                        });
                                    });
                                    let rest = match comment_part {
                                        Some(c) if !c.is_empty() => {
                                            format!("{}  # {c}", hosts.join(" "))
                                        }
                                        _ => hosts.join(" "),
                                    };
                                    ui.text(rest)
                                        .mono()
                                        .text_size(FS_SUB)
                                        .text_color(p.text1)
                                        .truncate();
                                } else {
                                    ui.row().px(4.0).rounded(3.0).bg(err_bg).body(|ui| {
                                        ui.text(line)
                                            .mono()
                                            .text_size(FS_SUB)
                                            .text_color(p.text1)
                                            .truncate();
                                    });
                                }
                            }
                        }
                    });
            }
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
