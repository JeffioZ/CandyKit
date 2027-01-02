//! Confirm modals, update modal, toast host, and undo dispatch.

use super::*;
use crate::ui::widgets::{DialogDynExt, l3_semantic_pill};
use candykit_core::i18n::MsgKey;
use cpui::IconName;

pub(super) fn render_confirm_dialog(ui: &mut Ui<'_>, state: &mut UiState) {
    let Some(kind) = state.confirm_modal else {
        return;
    };
    let (title, body, cancel_lbl, ok_lbl, danger) = match kind {
        ConfirmModal::RestoreDefaultAppearance => (
            t_pub(MsgKey::SettingsRestoreDefaultConfirmTitle),
            t_pub(MsgKey::SettingsRestoreDefaultConfirm),
            t_pub(MsgKey::CommonCancel),
            t_pub(MsgKey::BtnRestoreDefault),
            true,
        ),
        ConfirmModal::ResetSettings => (
            t_pub(MsgKey::SettingsResetConfirmTitle),
            t_pub(MsgKey::SettingsResetConfirmBody),
            t_pub(MsgKey::CommonCancel),
            t_pub(MsgKey::SettingsResetBtn),
            true,
        ),
        ConfirmModal::Win11ClassicToggle(enable) => (
            t_pub(MsgKey::CtxWin11Switch),
            t_pub(if enable {
                MsgKey::CtxWin11ConfirmOn
            } else {
                MsgKey::CtxWin11ConfirmOff
            }),
            t_pub(MsgKey::CommonCancel),
            t_pub(MsgKey::BtnContinueRestart),
            false,
        ),
        ConfirmModal::DiscardAutoDrawer
        | ConfirmModal::DiscardCtxDrawer
        | ConfirmModal::DiscardCtxMgrDrawer
        | ConfirmModal::DiscardAddNewMenuDrawer
        | ConfirmModal::DiscardAddSendToDrawer
        | ConfirmModal::DiscardAddStartupDrawer
        | ConfirmModal::DiscardMonitorAddDrawer => (
            t_pub(MsgKey::DrawerDiscardTitle),
            t_pub(MsgKey::DrawerDiscardBody),
            t_pub(MsgKey::BtnKeepEditing),
            t_pub(MsgKey::BtnDiscard),
            true,
        ),
        ConfirmModal::ApplyPendingHklm => {
            let has_startup = !state.startup.pending_ops.is_empty();
            let total = state.ctx_mgr.pending_hklm.len() + state.startup.pending_ops.len();
            (
                t_pub(if has_startup {
                    MsgKey::SystemUacTitle
                } else {
                    MsgKey::CtxmUacTitle
                }),
                t_args(
                    if has_startup {
                        MsgKey::SystemUacDesc
                    } else {
                        MsgKey::CtxmUacDesc
                    },
                    &[&total.to_string()],
                ),
                t_pub(MsgKey::CommonCancel),
                t_pub(MsgKey::CtxmUacConfirm),
                false,
            )
        }
        ConfirmModal::ApplyPendingStartup => (
            t_pub(MsgKey::SystemUacTitle),
            t_args(
                MsgKey::StartupUacDesc,
                &[&state.startup.pending_ops.len().to_string()],
            ),
            t_pub(MsgKey::CommonCancel),
            t_pub(MsgKey::CtxmUacConfirm),
            false,
        ),
        ConfirmModal::RestoreAllManaged => (
            t_pub(MsgKey::CtxmRestoreConfirmTitle),
            t_pub(MsgKey::CtxmRestoreConfirmBody),
            t_pub(MsgKey::CommonCancel),
            t_pub(MsgKey::CtxmRestoreConfirmBtn),
            true,
        ),
        ConfirmModal::DeleteManagedEntry => {
            let name = state
                .ctx_mgr
                .pending_delete_id
                .as_ref()
                .and_then(|id| state.ctx_mgr.find_entry(id))
                .map(|e| e.title.clone())
                .unwrap_or_default();
            (
                t_pub(MsgKey::CtxmDeleteTitle),
                t_args(MsgKey::CtxmDeleteDesc, &[&name]),
                t_pub(MsgKey::CommonCancel),
                t_pub(MsgKey::CtxmDeleteConfirm),
                true,
            )
        }
        ConfirmModal::DeleteCustomNewMenu => {
            let ext = state
                .ctx_mgr
                .pending_delete_custom
                .as_ref()
                .map(|(_, e, _)| e.clone())
                .unwrap_or_default();
            (
                t_args(MsgKey::CtxNewDelTitle, &[&ext]),
                t_pub(MsgKey::CtxNewDelDesc),
                t_pub(MsgKey::CommonCancel),
                t_pub(MsgKey::CtxNewDelConfirm),
                true,
            )
        }
        ConfirmModal::DeleteCustomSendTo => {
            let title = state
                .ctx_mgr
                .pending_delete_custom_sendto
                .as_ref()
                .map(|(_, t)| t.clone())
                .unwrap_or_default();
            (
                t_args(MsgKey::CtxSendtoDelTitle, &[&title]),
                t_pub(MsgKey::CtxSendtoDelDesc),
                t_pub(MsgKey::CommonCancel),
                t_pub(MsgKey::CtxSendtoDelConfirm),
                true,
            )
        }
        ConfirmModal::DeleteStartupApp => {
            let name = state
                .startup
                .pending_delete_app_id
                .as_ref()
                .and_then(|id| state.startup.snapshot.apps.iter().find(|a| &a.id == id))
                .map(|a| a.name.clone())
                .unwrap_or_default();
            (
                t_args(MsgKey::StartupDelAppTitle, &[&name]),
                t_pub(MsgKey::StartupDelAppDesc),
                t_pub(MsgKey::CommonCancel),
                t_pub(MsgKey::StartupDelAppBtn),
                true,
            )
        }
        ConfirmModal::ConfirmMsServiceOp => {
            let (t, d) = state
                .startup
                .pending_ms_svc_op
                .as_ref()
                .map(|(t, d, _)| (t.clone(), d.clone()))
                .unwrap_or_default();
            (
                t,
                d,
                t_pub(MsgKey::CommonCancel),
                t_pub(MsgKey::StartupStageConfirmBtn),
                true,
            )
        }
        ConfirmModal::ClearMonitorDownloads => {
            let (dir_str, count_str, size_str, is_shared_custom) = state
                .monitor
                .pending_clear_dl_dir
                .as_ref()
                .map(|(dir, count, bytes)| {
                    let is_custom =
                        crate::cfg_map(|c| !c.github.accel.download_dir.trim().is_empty());
                    let is_candykit_dir = dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.to_ascii_lowercase().contains("candykit"));
                    (
                        dir.to_string_lossy().to_string(),
                        count.to_string(),
                        pages::monitor::format_bytes(*bytes),
                        is_custom && !is_candykit_dir,
                    )
                })
                .unwrap_or_default();
            let mut desc = t_args(
                MsgKey::MonitorNetDlClearDesc,
                &[&count_str, &size_str, &dir_str],
            );
            if is_shared_custom {
                desc.push_str("\n\n");
                desc.push_str(crate::t_str(MsgKey::MonitorNetDlClearCustomWarn));
            }
            (
                t_pub(MsgKey::MonitorNetDlClearTitle),
                desc,
                t_pub(MsgKey::CommonCancel),
                t_pub(MsgKey::MonitorNetDlClearConfirm),
                true,
            )
        }
    };

    let mut dlg = ui
        .alert_dialog("confirm_modal", title)
        .description(body)
        .cancel(cancel_lbl)
        .confirm(ok_lbl);
    if danger {
        dlg = dlg.danger();
    }
    let confirmed = dlg.confirmed();
    if confirmed {
        state.confirm_modal = None;
        match kind {
            ConfirmModal::RestoreDefaultAppearance => {
                if crate::theme::engine::restore_appearance(true, 2) {
                    state.toast(ToastKind::Info, t_pub(MsgKey::SettingsRestoreStarted));
                }
            }
            ConfirmModal::ResetSettings => match crate::runtime::reset_settings() {
                Ok(()) => {
                    crate::clear_timed_nosleep();
                    crate::clear_theme_snooze();
                    crate::warning::cancel_warning("settings reset");
                    crate::popups::cancel_action();

                    state.pinned = false;
                    apply_window_pinned(ui, state);
                    crate::automation::save_window_pinned(false);

                    let autostart_failed = crate::system::autostart_is_enabled()
                        && !crate::system::autostart_disable();
                    state.autostart_enabled = Some(autostart_failed);

                    crate::apply_language("auto");
                    state.lang = crate::current_lang();
                    state.main_locale_synced = None;
                    state.tray_locale_synced = None;
                    state.idle_countdown_locale_synced = None;
                    state.action_countdown_locale_synced = None;
                    crate::system::unregister_all();
                    crate::popups::hide_key_hud();
                    crate::find_mouse::hide();
                    crate::ctx::menu::sync("reset");
                    crate::refresh_battery();
                    crate::apply_stay_awake();
                    crate::refresh_status();
                    crate::request_update_refresh();
                    crate::theme::apply_to_all();

                    if autostart_failed {
                        state.toast(
                            ToastKind::Warning,
                            t_pub(MsgKey::SettingsResetAutostartWarn),
                        );
                    } else {
                        state.toast(ToastKind::Success, t_pub(MsgKey::SettingsResetDone));
                    }
                }
                Err(err) => {
                    state.toast(ToastKind::Error, err);
                }
            },
            ConfirmModal::Win11ClassicToggle(enable) => {
                if let Err(err) = crate::ctx::start_classic_toggle(enable) {
                    state.toast(ToastKind::Error, err);
                }
            }
            ConfirmModal::DiscardAutoDrawer => {
                if let Some(target) = state.pending_nav.take() {
                    state.force_navigate_to(target);
                } else {
                    if let Some(d) = state.auto_drawer.as_mut() {
                        d.closing = true;
                    }
                    ui.close_dialog("auto_drawer");
                }
            }
            ConfirmModal::DiscardCtxDrawer => {
                if let Some(target) = state.pending_nav.take() {
                    state.force_navigate_to(target);
                } else {
                    if let Some(d) = state.ctx_drawer.as_mut() {
                        d.closing = true;
                    }
                    ui.close_dialog("ctx_drawer");
                }
            }
            ConfirmModal::DiscardCtxMgrDrawer => {
                if let Some(target) = state.pending_nav.take() {
                    state.force_navigate_to(target);
                } else {
                    state.ctx_mgr.sheet_closing = true;
                    ui.close_dialog("ctx_mgr_drawer");
                }
            }
            ConfirmModal::DiscardAddNewMenuDrawer => {
                if let Some(target) = state.pending_nav.take() {
                    state.force_navigate_to(target);
                } else {
                    if let Some(d) = state.ctx_mgr.add_new_drawer.as_mut() {
                        d.closing = true;
                    }
                    ui.close_dialog("add_new_menu_drawer");
                }
            }
            ConfirmModal::DiscardAddSendToDrawer => {
                if let Some(target) = state.pending_nav.take() {
                    state.force_navigate_to(target);
                } else {
                    if let Some(d) = state.ctx_mgr.add_sendto_drawer.as_mut() {
                        d.closing = true;
                    }
                    ui.close_dialog("add_sendto_drawer");
                }
            }
            ConfirmModal::DiscardAddStartupDrawer => {
                if let Some(target) = state.pending_nav.take() {
                    state.force_navigate_to(target);
                } else {
                    if let Some(d) = state.startup.add_drawer.as_mut() {
                        d.closing = true;
                    }
                    ui.close_dialog("startup_add_drawer");
                }
            }
            ConfirmModal::DiscardMonitorAddDrawer => {
                if let Some(target) = state.pending_nav.take() {
                    state.force_navigate_to(target);
                } else {
                    if let Some(d) = state.monitor.add_drawer.as_mut() {
                        d.closing = true;
                    }
                    ui.close_dialog("monitor_add_drawer");
                }
            }
            ConfirmModal::RestoreAllManaged => {
                pages::ctx_page::restore_all_managed(state);
            }
            ConfirmModal::ApplyPendingHklm => {
                if !state.ctx_mgr.op_busy && !state.startup.op_busy {
                    let patches = state.ctx_mgr.pending_hklm.clone();
                    let startup_keys: Vec<String> =
                        state.startup.pending_ops.keys().cloned().collect();
                    let startup_ops: Vec<crate::startup::PendingStartupOp> =
                        state.startup.pending_ops.values().cloned().collect();
                    let has_startup = !startup_ops.is_empty();
                    state.ctx_mgr.op_busy = true;
                    if has_startup {
                        state.startup.op_busy = true;
                    }
                    crate::app::AppRuntime::global().tasks().spawn_latest(
                        pages::ctx::SLOT_CTX_OP,
                        move |_token| {
                            let result = if !has_startup {
                                crate::ctx::manager::apply_hklm_batch(&patches)
                            } else {
                                let mut script = crate::ctx::manager::hklm_batch_script(&patches);
                                for op in &startup_ops {
                                    script.push_str(&op.to_script_line());
                                }
                                let r = crate::ctx::manager::run_elevated_script(&script);
                                if r.is_ok() {
                                    crate::ctx::manager::post_apply_hklm_patches(&patches);
                                }
                                r
                            };
                            state::CtxMgrOpResult::AppliedHklm {
                                patches,
                                startup_keys,
                                result,
                            }
                        },
                    );
                }
            }
            ConfirmModal::DeleteManagedEntry => {
                if !state.ctx_mgr.op_busy
                    && let Some(id) = state.ctx_mgr.pending_delete_id.take()
                    && let Some(entry) = state.ctx_mgr.find_entry(&id).cloned()
                {
                    let title = entry.title.clone();
                    state.ctx_mgr.op_busy = true;
                    crate::app::AppRuntime::global().tasks().spawn_latest(
                        pages::ctx::SLOT_CTX_OP,
                        move |_token| {
                            let result = crate::ctx::manager::delete_entry(&entry);
                            state::CtxMgrOpResult::DeletedEntry { id, title, result }
                        },
                    );
                }
            }
            ConfirmModal::ApplyPendingStartup => {
                pages::startup_page::spawn_apply_pending(state);
            }
            ConfirmModal::DeleteStartupApp => {
                if let Some(id) = state.startup.pending_delete_app_id.take()
                    && let Some(item) = state
                        .startup
                        .snapshot
                        .apps
                        .iter()
                        .find(|a| a.id == id)
                        .cloned()
                {
                    state.startup.detail_closing = true;
                    ui.close_dialog("startup_detail_drawer");
                    if item.requires_admin {
                        state
                            .startup
                            .pending_ops
                            .remove(&format!("app_toggle:{}", item.id));
                        let op = crate::startup::PendingStartupOp::DeleteApp {
                            id: item.id,
                            location: item.location,
                            key_id: item.key_id,
                            is_wow64: item.is_wow64,
                        };
                        state.startup.pending_ops.insert(op.dedup_key(), op);
                    } else {
                        match crate::startup::apps::delete_startup_app(
                            item.location,
                            &item.key_id,
                            item.is_wow64,
                        ) {
                            Ok(()) => {
                                pages::startup_page::start_async_scan(state, false);
                                state.toast(
                                    ToastKind::Success,
                                    t_args(MsgKey::StartupDelAppDone, &[&item.name]),
                                );
                            }
                            Err(err) => {
                                state.toast(ToastKind::Error, err);
                            }
                        }
                    }
                }
            }
            ConfirmModal::ConfirmMsServiceOp => {
                if let Some((_, _, op)) = state.startup.pending_ms_svc_op.take() {
                    state.startup.pending_ops.insert(op.dedup_key(), op);
                    state.startup.detail_closing = true;
                    ui.close_dialog("startup_detail_drawer");
                }
            }
            ConfirmModal::DeleteCustomNewMenu => {
                if !state.ctx_mgr.op_busy
                    && let Some((parent_rel, ext, is_hklm)) =
                        state.ctx_mgr.pending_delete_custom.take()
                {
                    if !is_hklm {
                        match crate::ctx::manager::delete_custom_shellnew(&parent_rel, false) {
                            Ok(()) => {
                                pages::ctx_page::start_async_scan(state, false);
                                state.toast(
                                    ToastKind::Success,
                                    t_args(MsgKey::CtxNewDelDone, &[&ext]),
                                );
                            }
                            Err(err) => {
                                state.toast(ToastKind::Error, err);
                            }
                        }
                    } else {
                        state.ctx_mgr.op_busy = true;
                        crate::app::AppRuntime::global().tasks().spawn_latest(
                            pages::ctx::SLOT_CTX_OP,
                            move |_token| {
                                let result =
                                    crate::ctx::manager::delete_custom_shellnew(&parent_rel, true);
                                state::CtxMgrOpResult::DeletedCustomNewMenu { ext, result }
                            },
                        );
                    }
                }
            }
            ConfirmModal::DeleteCustomSendTo => {
                if let Some((filename, title)) = state.ctx_mgr.pending_delete_custom_sendto.take() {
                    match crate::ctx::manager::delete_custom_sendto(&filename) {
                        Ok(()) => {
                            pages::ctx_page::start_async_scan(state, false);
                            state.toast(
                                ToastKind::Success,
                                t_args(MsgKey::CtxSendtoDelDone, &[&title]),
                            );
                        }
                        Err(err) => {
                            state.toast(ToastKind::Error, err);
                        }
                    }
                }
            }
            ConfirmModal::ClearMonitorDownloads => {
                if let Some((dir, _, _)) = state.monitor.pending_clear_dl_dir.take() {
                    let (deleted, failed) = crate::monitor::service::clear_download_dir(&dir);
                    if deleted > 0 {
                        state
                            .monitor
                            .completed_downloads
                            .retain(|_, (path, _)| path.exists());
                    }
                    if failed > 0 {
                        state.toast(
                            ToastKind::Warning,
                            t_args(
                                MsgKey::MonitorNetDlClearPartial,
                                &[&deleted.to_string(), &failed.to_string()],
                            ),
                        );
                    } else if deleted > 0 {
                        state.toast(
                            ToastKind::Success,
                            t_args(MsgKey::MonitorNetDlClearDone, &[&deleted.to_string()]),
                        );
                    } else {
                        state.toast(ToastKind::Info, t_pub(MsgKey::MonitorNetDlDirEmpty));
                    }
                }
            }
        }
    } else if ui.dialog_dismissed("confirm_modal") {
        state.confirm_modal = None;
        state.pending_nav = None;
        state.ctx_mgr.pending_tab = None;
        state.ctx_mgr.pending_delete_id = None;
        state.ctx_mgr.pending_delete_custom = None;
        state.ctx_mgr.pending_delete_custom_sendto = None;
        state.startup.pending_delete_app_id = None;
        state.startup.pending_ms_svc_op = None;
        state.monitor.pending_clear_dl_dir = None;
    }
}

pub(crate) fn on_ctx_mgr_op_finished(state: &mut UiState, res: state::CtxMgrOpResult) {
    state.ctx_mgr.op_busy = false;
    match res {
        state::CtxMgrOpResult::AppliedHklm {
            patches,
            startup_keys,
            result,
        } => {
            if !startup_keys.is_empty() {
                state.startup.op_busy = false;
            }
            match result {
                Ok(()) => {
                    let startup_cnt = startup_keys.len();
                    let count = patches.len() + startup_cnt;
                    for patch in &patches {
                        if let Some((entry_id, entry_mode, entry_title)) = state
                            .ctx_mgr
                            .find_entry(&patch.id)
                            .map(|e| (e.id.clone(), e.mode, e.title.clone()))
                        {
                            let orig = state
                                .ctx_mgr
                                .modified_originals
                                .entry(entry_id.clone())
                                .or_insert_with(|| (entry_mode, entry_title))
                                .clone();
                            if patch.mode == orig.0 && patch.title == orig.1 {
                                state.ctx_mgr.modified_originals.remove(&entry_id);
                            }
                        }
                    }
                    state.ctx_mgr.pending_hklm.retain(|p| {
                        !patches
                            .iter()
                            .any(|a| a.id == p.id && a.mode == p.mode && a.title == p.title)
                    });
                    if patches.iter().any(|p| p.is_shell_new) {
                        state.ctx_mgr.needs_explorer_refresh = true;
                    }
                    pages::ctx_page::start_async_scan(state, false);
                    if !state.ctx_mgr.ext_scanned_for.is_empty() {
                        let ext = state.ctx_mgr.ext_scanned_for.clone();
                        pages::ctx_page::start_async_ext_scan(state, &ext);
                    }
                    if startup_cnt > 0 {
                        for k in &startup_keys {
                            state.startup.pending_ops.remove(k);
                        }
                        pages::startup_page::start_async_scan(state, false);
                    }
                    state.toast(
                        ToastKind::Success,
                        t_args(
                            if startup_cnt > 0 {
                                MsgKey::StartupUacDone
                            } else {
                                MsgKey::CtxmUacDone
                            },
                            &[&count.to_string()],
                        ),
                    );
                    if let Some(next_tab) = state.ctx_mgr.pending_tab.take() {
                        state.ctx_tab = next_tab;
                        state.reset_scroll = true;
                    }
                    if let Some(next_page) = state.pending_nav.take() {
                        state.force_navigate_to(next_page);
                    }
                }
                Err(err) => {
                    state.ctx_mgr.pending_tab = None;
                    state.pending_nav = None;
                    state.toast(ToastKind::Warning, err);
                }
            }
        }
        state::CtxMgrOpResult::DeletedEntry { id, title, result } => match result {
            Ok(need_refresh) => {
                state.ctx_mgr.pending_hklm.retain(|p| p.id != id);
                state.ctx_mgr.modified_originals.remove(&id);
                state.ctx_mgr.sheet_closing = true;
                state.ctx_mgr.pending_close_drawer = true;
                pages::ctx_page::start_async_scan(state, false);
                if !state.ctx_mgr.ext_scanned_for.is_empty() {
                    let ext = state.ctx_mgr.ext_scanned_for.clone();
                    pages::ctx_page::start_async_ext_scan(state, &ext);
                }
                if need_refresh {
                    state.ctx_mgr.needs_explorer_refresh = true;
                }
                state.toast(
                    ToastKind::Success,
                    t_args(MsgKey::CtxmDeleteDone, &[&title]),
                );
            }
            Err(err) => {
                state.toast(ToastKind::Warning, err);
            }
        },
        state::CtxMgrOpResult::RestoredDefaultNewMenu { result } => match result {
            Ok(()) => {
                state.ctx_mgr.pending_hklm.retain(|p| !p.is_shell_new);
                state
                    .ctx_mgr
                    .modified_originals
                    .retain(|id, _| !id.starts_with("shellnew:"));
                state.ctx_mgr.needs_explorer_refresh = true;
                pages::ctx_page::start_async_scan(state, false);
                state.toast(ToastKind::Success, t_pub(MsgKey::CtxNewRestoreDone));
            }
            Err(err) => {
                state.toast(ToastKind::Warning, err);
            }
        },
        state::CtxMgrOpResult::DeletedCustomNewMenu { ext, result } => match result {
            Ok(()) => {
                pages::ctx_page::start_async_scan(state, false);
                state.toast(ToastKind::Success, t_args(MsgKey::CtxNewDelDone, &[&ext]));
            }
            Err(err) => {
                state.toast(ToastKind::Warning, err);
            }
        },
    }
}

pub(super) fn render_update_modal(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if ui.dialog_dismissed("update_modal")
        && let Some(m) = state.update_modal.as_mut()
        && !m.closing
    {
        if !m.prerelease && !matches!(crate::selfupdate::phase(), Phase::Downloading { .. }) {
            state.show_stable_update_pill = true;
        }
        m.closing = true;
    }
    let Some(modal) = state.update_modal.clone() else {
        return;
    };

    let mut dismiss = false;
    let mut start_update = false;
    let mut drawn = false;
    let phase = crate::selfupdate::phase();
    let downloading_pct = match phase {
        Phase::Downloading { percent, .. } => Some(percent),
        _ => None,
    };

    ui.dialog("update_modal").body(|ui| {
        drawn = true;
        ui.column().w_fill().gap(14.0).body(|ui| {
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .gap(8.0)
                .body(|ui| {
                    ui.text(crate::t_str(MsgKey::UpdateDialogTitle))
                        .text_size(FS_MODAL)
                        .font_semibold()
                        .text_color(p.text1);
                    let badge_text = if modal.prerelease {
                        t_args(MsgKey::UpdateBadgePrerelease, &[&modal.version])
                    } else {
                        t_args(MsgKey::UpdateBadgeStable, &[&modal.version])
                    };
                    let (tone_fg, tone_bg) = if modal.prerelease {
                        (p.warning, p.warning_bg)
                    } else {
                        (p.primary, p.primary_container)
                    };
                    let hc = crate::theme::contrast::active();
                    let (badge_bg, badge_border, badge_fg) = if hc {
                        (p.primary, p.primary, p.on_primary)
                    } else if p.dark {
                        (
                            p.l3.mix(tone_fg, 0.16),
                            p.l3.mix(tone_fg, 0.36),
                            if modal.prerelease {
                                p.warning
                            } else {
                                p.on_primary_container
                            },
                        )
                    } else {
                        (
                            tone_bg,
                            tone_bg.mix(tone_fg, 0.24),
                            if modal.prerelease {
                                p.warning
                            } else {
                                p.on_primary_container
                            },
                        )
                    };
                    l3_semantic_pill(ui, &badge_text, badge_bg, badge_border, badge_fg);
                });

            let sub = t_args(
                if modal.prerelease {
                    MsgKey::UpdateConfirmPrereleaseBody
                } else {
                    MsgKey::UpdateConfirmBody
                },
                &[crate::APP_VERSION, &modal.version],
            );
            ui.text(&sub)
                .text_size(FS_CTRL)
                .tabular_nums(true)
                .text_color(p.text2);

            let note_bg = if p.dark { p.l1 } else { p.l0 };
            ui.column()
                .w_fill()
                .bg(note_bg)
                .border(1.0, p.outline)
                .rounded(R_MENU)
                .px(14.0)
                .py(12.0)
                .gap(10.0)
                .body(|ui| {
                    let hint = t_pub(if modal.prerelease {
                        MsgKey::UpdateNotesHintPre
                    } else {
                        MsgKey::UpdateNotesHintStable
                    });
                    ui.text(&hint).text_size(FS_CTRL).text_color(p.text2);
                    if let Some(pct) = downloading_pct {
                        let fraction = (pct > 0).then(|| (pct as f64 / 100.0).clamp(0.0, 1.0));
                        ui.progress(fraction).w_fill();
                    }
                });

            ui.separator();

            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .gap(8.0)
                .body(|ui| {
                    if ghost_accent_btn(
                        ui,
                        p,
                        crate::t_str(MsgKey::UpdateViewNotes),
                        Some(IconName::ArrowUpRight),
                    ) {
                        let url = format!(
                            "https://github.com/{}/releases/tag/v{}",
                            crate::selfupdate::source_repo(),
                            modal.version
                        );
                        pages::settings_page::open_shell_target(&url);
                    }

                    ui.row().items_center().gap(8.0).body(|ui| {
                        let later_lbl = if downloading_pct.is_some() {
                            t_pub(MsgKey::UpdateBackground)
                        } else {
                            t_pub(MsgKey::UpdateLater)
                        };
                        let later_resp = ui.button(later_lbl).small().response();
                        if later_resp.clicked() {
                            dismiss = true;
                        }
                        let ok_lbl = if let Some(pct) = downloading_pct {
                            t_args(MsgKey::PanelUpdateDownloading, &[&pct.to_string()])
                        } else if modal.prerelease {
                            t_pub(MsgKey::UpdateNowPrerelease)
                        } else {
                            t_pub(MsgKey::UpdateNow)
                        };
                        let ok_resp = ui
                            .button(&ok_lbl)
                            .primary()
                            .small()
                            .disabled(downloading_pct.is_some())
                            .response();
                        if ok_resp.clicked() {
                            start_update = true;
                        }
                        ui.focus_on_open(if downloading_pct.is_some() {
                            &later_resp
                        } else {
                            &ok_resp
                        });
                    });
                });
        });
    });

    if !modal.closing && start_update {
        let ver = modal.version.clone();
        if let Some(offer) = modal.offer {
            crate::selfupdate::begin_update_offer(offer);
        } else {
            crate::selfupdate::begin_update(ver.clone());
        }
        state.show_stable_update_pill = false;
        state.toast(
            ToastKind::Info,
            t_args(MsgKey::ToastDownloadingUpdate, &[&ver]),
        );
    } else if !modal.closing && dismiss {
        if !modal.prerelease && downloading_pct.is_none() {
            state.show_stable_update_pill = true;
        }
        if let Some(m) = state.update_modal.as_mut() {
            m.closing = true;
        }
        ui.close_dialog("update_modal");
    } else if modal.closing && !drawn {
        state.update_modal = None;
    }
}

pub(super) fn flush_toasts(ui: &mut Ui<'_>, state: &mut UiState) {
    let pending = std::mem::take(&mut state.toasts);
    for item in pending {
        let mut toast = ui.toast(&item.message);
        toast = match item.kind {
            ToastKind::Info => toast.primary().icon(IconName::Info),
            ToastKind::Success => toast.success().icon(IconName::Success),
            ToastKind::Warning => toast.warning().icon(IconName::Warning),
            ToastKind::Error => toast.danger().icon(IconName::Error),
        };
        if let Some(undo) = item.undo {
            if state.undo_stack.len() >= 8 {
                state.undo_stack.remove(0);
            }
            state.undo_stack.push((undo, Instant::now()));
            toast = toast
                .action(t_pub(MsgKey::BtnUndo), AppAction::Undo)
                .duration(Duration::from_millis(4500));
        } else {
            toast = toast.duration(Duration::from_millis(2600));
        }
        drop(toast);
    }
}

pub(super) fn execute_undo(state: &mut UiState, payload: UndoPayload) {
    match payload {
        UndoPayload::RestoreAutoRule { index, rule } => {
            let base = crate::runtime::lock(&crate::automation::RULES).clone();
            if base.iter().any(|r| r.id == rule.id) {
                return;
            }
            let mut next = base.clone();
            let pos = index.min(next.len());
            next.insert(pos, rule);
            if let Err(err) = crate::automation::rules::save_rules_to_config(&base, next) {
                state.toast(ToastKind::Error, err);
            } else {
                crate::apply_stay_awake();
                crate::refresh_status();
            }
        }
        UndoPayload::RestoreCtxRule { index, rule } => {
            let base = crate::runtime::lock(&crate::ctx::exec::CTX_RULES).clone();
            if base.iter().any(|r| r.id == rule.id) {
                return;
            }
            let mut next = base.clone();
            let pos = index.min(next.len());
            next.insert(pos, rule);
            if let Err(err) = crate::runtime::save_ctx_rules(&base, &next) {
                state.toast(ToastKind::Error, err.message());
            }
        }
        UndoPayload::RestoreHostsPreset { trash_id, preset } => {
            state.hosts.trash.retain(|t| t.trash_id != trash_id);
            let id = preset.meta.id.clone();
            if !state.hosts.draft.iter().any(|p| p.meta.id == id) {
                state.hosts.draft.push(preset);
            }
            state.hosts.selected_id = Some(id);
            crate::ui::pages::hosts::apply_immediately_if_direct(state);
        }
        UndoPayload::RestoreWallpaper {
            path,
            light_was,
            dark_was,
        } => {
            let mut restore_light = false;
            let mut restore_dark = false;
            if let Err(err) = crate::edit_config(|c| {
                if !c
                    .theme
                    .wallpapers
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(&path))
                {
                    c.theme.wallpapers.push(path.clone());
                }
                if light_was && c.theme.light_wallpaper.is_empty() {
                    c.theme.light_wallpaper = path.clone();
                    restore_light = true;
                }
                if dark_was && c.theme.dark_wallpaper.is_empty() {
                    c.theme.dark_wallpaper = path.clone();
                    restore_dark = true;
                }
            }) {
                state.toast(ToastKind::Error, err);
            } else if restore_light || restore_dark {
                let mut ch = crate::theme::AppearanceChanges::default();
                ch.wallpaper[0] = restore_light;
                ch.wallpaper[1] = restore_dark;
                crate::theme::engine::apply_current_side(ch);
            }
        }
        UndoPayload::RestoreTrackedRepo {
            index,
            repo,
            snapshot,
        } => {
            if !state.monitor.store.repos.iter().any(|r| r.id == repo.id) {
                let pos = index.min(state.monitor.store.repos.len());
                let repo_id = repo.id.clone();
                state.monitor.store.repos.insert(pos, *repo);
                if let Some(snap) = snapshot {
                    state.monitor.store.snapshots.insert(repo_id, *snap);
                }
                state.monitor.frozen_order = None;
                if let Err(err) = crate::ui::pages::monitor::save_ui_store(state) {
                    state.toast(ToastKind::Error, err);
                }
            }
        }
    }
}
