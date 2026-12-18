//! Page: Startup & Services — Startup Apps, Scheduled Tasks, and Windows Services.
//!
//! Design discipline:
//! - Staged admin edits stay in `state.startup.pending_ops` without mutating the
//!   live OS snapshot, showing clear pending badges and applying in one single UAC prompt.
//! - Windows Services list is read-only for scanability & safety; all start/stop/type
//!   mutations live in the `404px` right inspector Sheet with PPL read-only detection
//!   and explicit confirmation for Microsoft system services.

use std::time::{Duration, Instant};

use cpui::{FileDialog, IconName, Side, Sizing, Ui};

use crate::startup::{
    PendingStartupOp, ServiceAction, ServiceItem, ServiceStartType, StartupLocation, TaskRunState,
    TaskTriggerKind,
};
use crate::ui::state::{
    AddStartupDrawer, ConfirmModal, StartupDetailTarget, StartupOpResult, StartupSubTab, ToastKind,
    UiState,
};
use crate::ui::tokens::{
    CandyPalette, FS_BODY, FS_CTRL, FS_MODAL, FS_SUB, R_CTRL, R_ROW, W_CTRL_SM,
};
use crate::ui::widgets::{
    AppIconStyle, ContainerDynExt, SheetDynExt, TagTone, UiDynExt, chip_button, ghost_accent_btn,
    ghost_icon_btn, l1_card, loading_state, page_header, pill_tag, render_app_icon,
    render_mono_path_box, row_divider, segmented_theme, select_index, sheet_canvas_theme,
    sheet_card, sheet_inner_theme, vertical_row_divider, wrap_win_path,
};
use crate::{t_args, t_pub};

pub(crate) fn start_async_scan(state: &mut UiState, show_toast: bool) {
    if state.startup.scanning {
        return;
    }
    state.startup.scanning = true;
    let chinese = state.chinese;
    let (tx, rx) = std::sync::mpsc::channel();
    state.startup.scan_rx = Some(rx);
    let _ = std::thread::Builder::new()
        .name("startup-scan".into())
        .spawn(move || {
            let snap = crate::startup::scan_all(chinese);
            let _ = tx.send((snap, show_toast));
            crate::ui::notify_refresh();
        });
}

fn poll_async_scan(state: &mut UiState) {
    match state.startup.scan_rx.as_ref().map(|rx| rx.try_recv()) {
        Some(Ok((snap, _show_toast))) => {
            state.startup.snapshot = snap;
            state.startup.loaded = true;
            state.startup.scanning = false;
            state.startup.scan_rx = None;
        }
        Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
            state.startup.scanning = false;
            state.startup.scan_rx = None;
        }
        _ => {}
    }
}

pub(crate) fn poll_startup_op(state: &mut UiState) {
    let res = match state.startup.op_rx.as_ref().map(|rx| rx.try_recv()) {
        Some(Ok(r)) => r,
        Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
            state.startup.op_busy = false;
            state.startup.op_rx = None;
            return;
        }
        _ => return,
    };
    state.startup.op_busy = false;
    state.startup.op_rx = None;
    match res {
        StartupOpResult::AppliedBatch { count, result } => match result {
            Ok(()) => {
                state.startup.pending_ops.clear();
                start_async_scan(state, false);
                state.toast(
                    ToastKind::Success,
                    t_args("startup_uac_done", &[&count.to_string()]),
                );
            }
            Err(err) => {
                state.toast(ToastKind::Warning, err);
            }
        },
        StartupOpResult::RunTaskNow { name, result } => match result {
            Ok(()) => {
                start_async_scan(state, false);
                state.toast(ToastKind::Success, t_args("startup_task_ran", &[&name]));
            }
            Err(err) => {
                state.toast(ToastKind::Error, err);
            }
        },
    }
}

pub(crate) fn spawn_apply_pending(state: &mut UiState) {
    if state.startup.op_busy || state.startup.pending_ops.is_empty() {
        return;
    }
    let ops: Vec<PendingStartupOp> = state.startup.pending_ops.values().cloned().collect();
    let count = ops.len();
    let (tx, rx) = std::sync::mpsc::channel();
    if std::thread::Builder::new()
        .name("startup-uac-apply".into())
        .spawn(move || {
            let result = crate::startup::apply_pending_batch(&ops);
            let _ = tx.send(StartupOpResult::AppliedBatch { count, result });
            crate::ui::notify_refresh();
        })
        .is_ok()
    {
        state.startup.op_busy = true;
        state.startup.op_rx = Some(rx);
    } else {
        state.toast(ToastKind::Warning, t_pub("ctxm_uac_failed"));
    }
}

pub fn render_header(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    poll_async_scan(state);
    if !state.startup.loaded && !state.startup.scanning {
        start_async_scan(state, false);
    }

    ui.column().w_fill().gap(10.0).body(|ui| {
        page_header(ui, p, &t_pub("page_startup"), |_| {});

        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .body(|ui| {
                let seg_th = segmented_theme(ui, p);
                ui.with_theme_body(seg_th, |ui| {
                    if ui.segmented(&mut state.startup.tab).small().children(|g| {
                        g.item(StartupSubTab::Apps, t_pub("startup_tab_apps"));
                        g.item(StartupSubTab::Tasks, t_pub("startup_tab_tasks"));
                        g.item(StartupSubTab::Services, t_pub("startup_tab_services"));
                    }) {
                        state.reset_scroll = true;
                    }
                });

                let busy = state.startup.op_busy;
                ui.row().items_center().gap(6.0).body(|ui| {
                    if state.startup.tab == StartupSubTab::Apps {
                        let mut add_btn = ui
                            .button(t_pub("startup_add_btn"))
                            .primary()
                            .small()
                            .icon(IconName::Plus);
                        if busy {
                            add_btn = add_btn.disabled(true);
                        }
                        if add_btn.clicked() && !busy {
                            state.startup.add_drawer = Some(AddStartupDrawer::default());
                            state.open_dialog_queue.push("startup_add_drawer");
                        }
                    }

                    let mut refresh_btn = ui
                        .button(t_pub("ctxm_rescan"))
                        .outline()
                        .small()
                        .w(28.0)
                        .icon(IconName::Refresh)
                        .icon_only()
                        .tooltip(t_pub("ctxm_rescan"))
                        .focusable_when_disabled(true);
                    if state.startup.scanning || busy {
                        refresh_btn = refresh_btn.disabled(true);
                    }
                    if refresh_btn.clicked() && !state.startup.scanning && !busy {
                        start_async_scan(state, false);
                    }
                });
            });
    });
}

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if state.startup.scanning && !state.startup.loaded {
        l1_card(ui, p, |ui| {
            loading_state(ui, p, &t_pub("startup_scanning"));
        });
        return;
    }

    match state.startup.tab {
        StartupSubTab::Apps => render_apps_tab(ui, p, state),
        StartupSubTab::Tasks => render_tasks_tab(ui, p, state),
        StartupSubTab::Services => render_services_tab(ui, p, state),
    }
}

fn loc_label(loc: StartupLocation) -> String {
    match loc {
        StartupLocation::HkcuRun => t_pub("startup_loc_hkcu"),
        StartupLocation::HklmRun => t_pub("startup_loc_hklm"),
        StartupLocation::StartupFolder => t_pub("startup_loc_folder"),
        StartupLocation::Uwp => t_pub("startup_loc_uwp"),
    }
}

fn start_type_label(st: ServiceStartType) -> String {
    match st {
        ServiceStartType::Auto => t_pub("startup_svc_auto"),
        ServiceStartType::DelayedAuto => t_pub("startup_svc_delayed"),
        ServiceStartType::Manual => t_pub("startup_svc_manual"),
        ServiceStartType::Disabled => t_pub("startup_svc_disabled"),
    }
}

// ============================================================================
// Tab 1: Startup Apps
// ============================================================================

fn render_apps_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let loc_labels = [
        t_pub("startup_loc_all"),
        t_pub("startup_loc_hkcu"),
        t_pub("startup_loc_hklm"),
        t_pub("startup_loc_folder"),
        t_pub("startup_loc_uwp"),
    ];
    let loc_refs: Vec<&str> = loc_labels.iter().map(String::as_str).collect();

    ui.row()
        .w_fill()
        .items_center()
        .gap(8.0)
        .mb(8.0)
        .body(|ui| {
            ui.text_input(&mut state.startup.app_query)
                .placeholder(t_pub("startup_apps_search_ph"))
                .small()
                .w(Sizing::FILL);
            if let Some(next) = select_index(
                ui,
                state.startup.app_loc_idx,
                &loc_refs,
                Sizing::Fixed(W_CTRL_SM),
                false,
                None,
            ) {
                state.startup.app_loc_idx = next;
            }
        });

    let q_low = state.startup.app_query.trim().to_lowercase();
    let scoped: Vec<usize> = state
        .startup
        .snapshot
        .apps
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            match state.startup.app_loc_idx {
                1 if item.location != StartupLocation::HkcuRun => return false,
                2 if item.location != StartupLocation::HklmRun => return false,
                3 if item.location != StartupLocation::StartupFolder => return false,
                4 if item.location != StartupLocation::Uwp => return false,
                _ => {}
            }
            if !q_low.is_empty() {
                let hit = item.name.to_lowercase().contains(&q_low)
                    || item.publisher.to_lowercase().contains(&q_low)
                    || item.command.to_lowercase().contains(&q_low);
                if !hit {
                    return false;
                }
            }
            true
        })
        .map(|(i, _)| i)
        .collect();

    let total_cnt = scoped.len();
    let enabled_cnt = scoped
        .iter()
        .filter(|&&i| state.startup.snapshot.apps[i].enabled)
        .count();
    let disabled_cnt = total_cnt.saturating_sub(enabled_cnt);
    let broken_cnt = scoped
        .iter()
        .filter(|&&i| state.startup.snapshot.apps[i].broken)
        .count();

    ui.row()
        .w_fill()
        .items_center()
        .gap(5.0)
        .mb(10.0)
        .body(|ui| {
            let chips = [
                (
                    0usize,
                    format!("{} {total_cnt}", t_pub("ctxm_filter_all")),
                    true,
                ),
                (
                    1,
                    format!("{} {enabled_cnt}", t_pub("startup_status_enabled")),
                    true,
                ),
                (
                    2,
                    format!("{} {disabled_cnt}", t_pub("startup_status_disabled")),
                    true,
                ),
                (
                    3,
                    format!("{} {broken_cnt}", t_pub("startup_status_broken")),
                    broken_cnt > 0 || state.startup.app_status_idx == 3,
                ),
            ];
            for (idx, lbl, show) in chips {
                if show
                    && chip_button(
                        ui,
                        ("app_st", idx),
                        p,
                        &lbl,
                        state.startup.app_status_idx == idx,
                        None,
                        false,
                        state.reduced_motion,
                    )
                {
                    state.startup.app_status_idx = idx;
                }
            }
        });

    let filtered: Vec<usize> = scoped
        .into_iter()
        .filter(|&i| {
            let item = &state.startup.snapshot.apps[i];
            match state.startup.app_status_idx {
                1 => item.enabled,
                2 => !item.enabled,
                3 => item.broken,
                _ => true,
            }
        })
        .collect();

    if filtered.is_empty() {
        l1_card(ui, p, |ui| {
            let has_flt = !state.startup.app_query.is_empty()
                || state.startup.app_loc_idx != 0
                || state.startup.app_status_idx != 0;
            let mut clear = false;
            ui.empty(t_pub("startup_apps_empty"))
                .icon(IconName::Power)
                .children(|ui| {
                    if has_flt && ui.button(t_pub("btn_clear_filters")).small().clicked() {
                        clear = true;
                    }
                });
            if clear {
                state.startup.app_query.clear();
                state.startup.app_loc_idx = 0;
                state.startup.app_status_idx = 0;
            }
        });
        return;
    }

    let mut open_id: Option<String> = None;
    let mut toggle_req: Option<usize> = None;

    const ROW_H: f32 = 52.0;
    let uac_h = if !state.ctx_mgr.pending_hklm.is_empty() || !state.startup.pending_ops.is_empty() {
        48.0
    } else {
        0.0
    };
    let max_h = (state.last_window_h - 226.0 - uac_h).max(160.0);
    let list_h = (filtered.len() as f32 * ROW_H).min(max_h);

    l1_card(ui, p, |ui| {
        ui.list(filtered.len())
            .row_height(ROW_H)
            .h(list_h)
            .show(|ui, pos| {
                let idx = filtered[pos];
                let item = &state.startup.snapshot.apps[idx];
                let toggle_key = format!("app_toggle:{}", item.id);
                let del_key = format!("app_del:{}", item.id);
                let pending_toggle = state.startup.pending_ops.get(&toggle_key);
                let pending_del = state.startup.pending_ops.contains_key(&del_key);
                let shown_on = match pending_toggle {
                    Some(PendingStartupOp::ToggleApp { enable, .. }) => *enable,
                    _ => item.enabled,
                };

                ui.column().w_fill().h(ROW_H).body(|ui| {
                    if pos > 0 {
                        row_divider(ui, p);
                    }
                    ui.row()
                        .w_fill()
                        .h(Sizing::FILL)
                        .items_center()
                        .gap(4.0)
                        .px(3.0)
                        .py(2.0)
                        .body(|ui| {
                            let row_resp = ui
                                .row()
                                .w(Sizing::FILL)
                                .items_center()
                                .gap(10.0)
                                .px(9.0)
                                .py(6.0)
                                .rounded(R_ROW)
                                .hover(move |s| s.bg(p.row_hover))
                                .active(move |s| s.bg(p.row_active))
                                .body_with_response(|ui| {
                                    let icon_bg = if item.broken {
                                        p.warning_bg
                                    } else if item.location == StartupLocation::Uwp {
                                        p.primary_container
                                    } else {
                                        p.l2
                                    };
                                    let icon_fg = if item.broken {
                                        p.warning
                                    } else if item.location == StartupLocation::Uwp {
                                        p.on_primary_container
                                    } else {
                                        p.text2
                                    };
                                    let ic = if item.broken {
                                        IconName::Warning
                                    } else if item.location == StartupLocation::Uwp {
                                        IconName::Modules
                                    } else {
                                        IconName::Power
                                    };
                                    render_app_icon(
                                        ui,
                                        p,
                                        item.icon.as_ref(),
                                        item.icon_light_glyph,
                                        item.icon_dark_glyph,
                                        AppIconStyle::filled(ic, icon_bg, icon_fg),
                                    );

                                    let mut text_col = ui.column().w(Sizing::FILL).gap(1.0);
                                    if !item.enabled {
                                        text_col = text_col.opacity(0.54);
                                    }
                                    text_col.body(|ui| {
                                        ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                            ui.text(&item.name)
                                                .text_size(FS_BODY)
                                                .font_medium()
                                                .text_color(p.text1)
                                                .truncate();
                                            pill_tag(
                                                ui,
                                                p,
                                                &loc_label(item.location),
                                                TagTone::Neutral,
                                            );
                                            if item.broken {
                                                pill_tag(
                                                    ui,
                                                    p,
                                                    &t_pub("startup_status_broken"),
                                                    TagTone::Warning,
                                                );
                                            }
                                            if pending_del {
                                                pill_tag(
                                                    ui,
                                                    p,
                                                    &t_pub("stage_pending_delete"),
                                                    TagTone::Warning,
                                                );
                                            } else if pending_toggle.is_some() {
                                                let badge = if shown_on {
                                                    t_pub("stage_pending_enable")
                                                } else {
                                                    t_pub("stage_pending_disable")
                                                };
                                                pill_tag(ui, p, &badge, TagTone::Warning);
                                            }
                                        });
                                        let sub = format!("{} · {}", item.publisher, item.command);
                                        ui.text(sub)
                                            .text_size(FS_SUB)
                                            .text_color(p.text3)
                                            .truncate();
                                    });
                                });
                            if row_resp.clicked() {
                                open_id = Some(item.id.clone());
                            }

                            ui.row().items_center().gap(6.0).pr(9.0).body(|ui| {
                                vertical_row_divider(ui, p);
                                let mut on = shown_on;
                                let mut sw = ui.switch(&mut on, "").min_h(28.0);
                                if state.startup.op_busy || pending_del {
                                    sw = sw.disabled(true);
                                }
                                if sw.changed() && !state.startup.op_busy && !pending_del {
                                    toggle_req = Some(idx);
                                }
                            });
                        });
                });
            });
    });

    if let Some(id) = open_id {
        state.startup.detail = Some(StartupDetailTarget::App(id));
        state.startup.detail_closing = false;
        state.open_dialog_queue.push("startup_detail_drawer");
    }
    if let Some(idx) = toggle_req {
        let item = state.startup.snapshot.apps[idx].clone();
        if !item.requires_admin {
            let next = !item.enabled;
            match crate::startup::apps::set_startup_enabled(
                item.location,
                &item.key_id,
                item.is_wow64,
                next,
            ) {
                Ok(()) => {
                    state.startup.snapshot.apps[idx].enabled = next;
                }
                Err(err) => {
                    state.toast(ToastKind::Error, err);
                }
            }
        } else {
            let key = format!("app_toggle:{}", item.id);
            match state.startup.pending_ops.entry(key) {
                std::collections::btree_map::Entry::Occupied(e) => {
                    e.remove();
                }
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(PendingStartupOp::ToggleApp {
                        id: item.id,
                        location: item.location,
                        key_id: item.key_id,
                        is_wow64: item.is_wow64,
                        enable: !item.enabled,
                    });
                }
            }
        }
    }
}

// ============================================================================
// Tab 2: Scheduled Tasks
// ============================================================================

fn render_tasks_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let trig_labels = [
        t_pub("startup_trig_all"),
        t_pub("startup_trig_logon"),
        t_pub("startup_trig_boot"),
        t_pub("startup_trig_schedule"),
    ];
    let trig_refs: Vec<&str> = trig_labels.iter().map(String::as_str).collect();

    ui.row()
        .w_fill()
        .items_center()
        .gap(8.0)
        .mb(8.0)
        .body(|ui| {
            ui.text_input(&mut state.startup.task_query)
                .placeholder(t_pub("startup_tasks_search_ph"))
                .small()
                .w(Sizing::FILL);
            if let Some(next) = select_index(
                ui,
                state.startup.task_trigger_idx,
                &trig_refs,
                Sizing::Fixed(W_CTRL_SM),
                false,
                None,
            ) {
                state.startup.task_trigger_idx = next;
            }
        });

    let q_low = state.startup.task_query.trim().to_lowercase();
    let scoped: Vec<usize> = state
        .startup
        .snapshot
        .tasks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            if state.startup.task_hide_ms && t.is_microsoft {
                return false;
            }
            match state.startup.task_trigger_idx {
                1 if t.trigger_kind != TaskTriggerKind::Logon => return false,
                2 if t.trigger_kind != TaskTriggerKind::Boot => return false,
                3 if t.trigger_kind != TaskTriggerKind::Schedule => return false,
                _ => {}
            }
            if !q_low.is_empty() {
                let hit = t.name.to_lowercase().contains(&q_low)
                    || t.folder.to_lowercase().contains(&q_low)
                    || t.author.to_lowercase().contains(&q_low)
                    || t.command.to_lowercase().contains(&q_low);
                if !hit {
                    return false;
                }
            }
            true
        })
        .map(|(i, _)| i)
        .collect();

    let total_cnt = scoped.len();
    let run_cnt = scoped
        .iter()
        .filter(|&&i| state.startup.snapshot.tasks[i].state == TaskRunState::Running)
        .count();
    let ready_cnt = scoped
        .iter()
        .filter(|&&i| state.startup.snapshot.tasks[i].state == TaskRunState::Ready)
        .count();
    let dis_cnt = scoped
        .iter()
        .filter(|&&i| state.startup.snapshot.tasks[i].state == TaskRunState::Disabled)
        .count();

    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(8.0)
        .mb(10.0)
        .body(|ui| {
            ui.row().items_center().gap(5.0).body(|ui| {
                let chips = [
                    (
                        0usize,
                        format!("{} {total_cnt}", t_pub("ctxm_filter_all")),
                        true,
                    ),
                    (
                        1,
                        format!("{} {run_cnt}", t_pub("startup_state_running")),
                        run_cnt > 0 || state.startup.task_status_idx == 1,
                    ),
                    (
                        2,
                        format!("{} {ready_cnt}", t_pub("startup_state_ready")),
                        true,
                    ),
                    (
                        3,
                        format!("{} {dis_cnt}", t_pub("startup_status_disabled")),
                        dis_cnt > 0 || state.startup.task_status_idx == 3,
                    ),
                ];
                for (idx, lbl, show) in chips {
                    if show
                        && chip_button(
                            ui,
                            ("task_st", idx),
                            p,
                            &lbl,
                            state.startup.task_status_idx == idx,
                            None,
                            false,
                            state.reduced_motion,
                        )
                    {
                        state.startup.task_status_idx = idx;
                    }
                }
            });
            ui.checkbox(
                &mut state.startup.task_hide_ms,
                t_pub("startup_hide_ms_tasks"),
            );
        });

    let filtered: Vec<usize> = scoped
        .into_iter()
        .filter(|&i| {
            let t = &state.startup.snapshot.tasks[i];
            match state.startup.task_status_idx {
                1 => t.state == TaskRunState::Running,
                2 => t.state == TaskRunState::Ready,
                3 => t.state == TaskRunState::Disabled,
                _ => true,
            }
        })
        .collect();

    if filtered.is_empty() {
        l1_card(ui, p, |ui| {
            let has_flt = !state.startup.task_query.is_empty()
                || state.startup.task_trigger_idx != 0
                || state.startup.task_status_idx != 0;
            let mut clear = false;
            ui.empty(t_pub("startup_tasks_empty"))
                .icon(IconName::Clock)
                .children(|ui| {
                    if has_flt && ui.button(t_pub("btn_clear_filters")).small().clicked() {
                        clear = true;
                    }
                });
            if clear {
                state.startup.task_query.clear();
                state.startup.task_trigger_idx = 0;
                state.startup.task_status_idx = 0;
            }
        });
        return;
    }

    let mut open_id: Option<String> = None;
    let mut toggle_req: Option<usize> = None;

    const ROW_H: f32 = 52.0;
    let uac_h = if !state.ctx_mgr.pending_hklm.is_empty() || !state.startup.pending_ops.is_empty() {
        48.0
    } else {
        0.0
    };
    let max_h = (state.last_window_h - 226.0 - uac_h).max(160.0);
    let list_h = (filtered.len() as f32 * ROW_H).min(max_h);

    l1_card(ui, p, |ui| {
        ui.list(filtered.len())
            .row_height(ROW_H)
            .h(list_h)
            .show(|ui, pos| {
                let idx = filtered[pos];
                let t = &state.startup.snapshot.tasks[idx];
                let key = format!("task_toggle:{}", t.id);
                let pending = state.startup.pending_ops.get(&key);
                let shown_on = match pending {
                    Some(PendingStartupOp::ToggleTask { enable, .. }) => *enable,
                    _ => t.enabled,
                };

                ui.column().w_fill().h(ROW_H).body(|ui| {
                    if pos > 0 {
                        row_divider(ui, p);
                    }
                    ui.row()
                        .w_fill()
                        .h(Sizing::FILL)
                        .items_center()
                        .gap(4.0)
                        .px(3.0)
                        .py(2.0)
                        .body(|ui| {
                            let row_resp = ui
                                .row()
                                .w(Sizing::FILL)
                                .items_center()
                                .gap(10.0)
                                .px(9.0)
                                .py(6.0)
                                .rounded(R_ROW)
                                .hover(move |s| s.bg(p.row_hover))
                                .active(move |s| s.bg(p.row_active))
                                .body_with_response(|ui| {
                                    let icon_bg = if t.is_microsoft {
                                        p.l2
                                    } else {
                                        p.primary_container
                                    };
                                    let icon_fg = if t.is_microsoft {
                                        p.text2
                                    } else {
                                        p.on_primary_container
                                    };
                                    render_app_icon(
                                        ui,
                                        p,
                                        t.icon.as_ref(),
                                        t.icon_light_glyph,
                                        t.icon_dark_glyph,
                                        AppIconStyle::filled(IconName::Clock, icon_bg, icon_fg),
                                    );

                                    let mut text_col = ui.column().w(Sizing::FILL).gap(1.0);
                                    if !t.enabled {
                                        text_col = text_col.opacity(0.54);
                                    }
                                    text_col.body(|ui| {
                                        ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                            ui.text(&t.name)
                                                .text_size(FS_BODY)
                                                .font_medium()
                                                .text_color(p.text1)
                                                .truncate();
                                            let (st_lbl, st_tone) = match t.state {
                                                TaskRunState::Running => (
                                                    t_pub("startup_state_running"),
                                                    TagTone::Success,
                                                ),
                                                TaskRunState::Ready => {
                                                    (t_pub("startup_state_ready"), TagTone::Neutral)
                                                }
                                                TaskRunState::Disabled => (
                                                    t_pub("startup_status_disabled"),
                                                    TagTone::Neutral,
                                                ),
                                            };
                                            pill_tag(ui, p, &st_lbl, st_tone);
                                            if t.is_microsoft {
                                                pill_tag(
                                                    ui,
                                                    p,
                                                    &t_pub("startup_badge_system"),
                                                    TagTone::Neutral,
                                                );
                                            }
                                            if pending.is_some() {
                                                let b = if shown_on {
                                                    t_pub("stage_pending_enable")
                                                } else {
                                                    t_pub("stage_pending_disable")
                                                };
                                                pill_tag(ui, p, &b, TagTone::Warning);
                                            }
                                        });
                                        let sub = format!(
                                            "{} · {} {}",
                                            t.trigger_text,
                                            t_pub("startup_last_run_prefix"),
                                            t.last_run
                                        );
                                        ui.text(sub)
                                            .text_size(FS_SUB)
                                            .tabular_nums(true)
                                            .text_color(p.text3)
                                            .truncate();
                                    });
                                });
                            if row_resp.clicked() {
                                open_id = Some(t.id.clone());
                            }

                            ui.row().items_center().gap(6.0).pr(9.0).body(|ui| {
                                vertical_row_divider(ui, p);
                                let mut on = shown_on;
                                let mut sw = ui.switch(&mut on, "").min_h(28.0);
                                if state.startup.op_busy {
                                    sw = sw.disabled(true);
                                }
                                if sw.changed() && !state.startup.op_busy {
                                    toggle_req = Some(idx);
                                }
                            });
                        });
                });
            });
    });

    if let Some(id) = open_id {
        state.startup.detail = Some(StartupDetailTarget::Task(id));
        state.startup.detail_closing = false;
        state.open_dialog_queue.push("startup_detail_drawer");
    }
    if let Some(idx) = toggle_req {
        let t = state.startup.snapshot.tasks[idx].clone();
        let next = !t.enabled;
        if !t.requires_admin && crate::startup::tasks::set_task_enabled(&t.full_path, next).is_ok()
        {
            state.startup.snapshot.tasks[idx].enabled = next;
            state.startup.snapshot.tasks[idx].state = if next {
                TaskRunState::Ready
            } else {
                TaskRunState::Disabled
            };
        } else {
            let key = format!("task_toggle:{}", t.id);
            match state.startup.pending_ops.entry(key) {
                std::collections::btree_map::Entry::Occupied(e) => {
                    e.remove();
                }
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(PendingStartupOp::ToggleTask {
                        id: t.id,
                        full_path: t.full_path,
                        enable: next,
                    });
                }
            }
        }
    }
}

// ============================================================================
// Tab 3: Windows Services (Read-only list; mutations safely inside Sheet)
// ============================================================================

fn render_services_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let type_labels = [
        t_pub("startup_svc_type_all"),
        t_pub("startup_svc_auto"),
        t_pub("startup_svc_delayed"),
        t_pub("startup_svc_manual"),
        t_pub("startup_svc_disabled"),
    ];
    let type_refs: Vec<&str> = type_labels.iter().map(String::as_str).collect();

    ui.row()
        .w_fill()
        .items_center()
        .gap(8.0)
        .mb(8.0)
        .body(|ui| {
            ui.text_input(&mut state.startup.svc_query)
                .placeholder(t_pub("startup_svc_search_ph"))
                .small()
                .w(Sizing::FILL);
            if let Some(next) = select_index(
                ui,
                state.startup.svc_start_type_idx,
                &type_refs,
                Sizing::Fixed(W_CTRL_SM),
                false,
                None,
            ) {
                state.startup.svc_start_type_idx = next;
            }
        });

    let q_low = state.startup.svc_query.trim().to_lowercase();
    let scoped: Vec<usize> = state
        .startup
        .snapshot
        .services
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            if state.startup.svc_hide_ms && s.is_microsoft {
                return false;
            }
            match state.startup.svc_start_type_idx {
                1 if s.start_type != ServiceStartType::Auto => return false,
                2 if s.start_type != ServiceStartType::DelayedAuto => return false,
                3 if s.start_type != ServiceStartType::Manual => return false,
                4 if s.start_type != ServiceStartType::Disabled => return false,
                _ => {}
            }
            if !q_low.is_empty() {
                let hit = s.display_name.to_lowercase().contains(&q_low)
                    || s.service_name.to_lowercase().contains(&q_low)
                    || s.publisher.to_lowercase().contains(&q_low)
                    || s.description.to_lowercase().contains(&q_low);
                if !hit {
                    return false;
                }
            }
            true
        })
        .map(|(i, _)| i)
        .collect();

    let total_cnt = scoped.len();
    let run_cnt = scoped
        .iter()
        .filter(|&&i| state.startup.snapshot.services[i].running)
        .count();
    let stop_cnt = total_cnt.saturating_sub(run_cnt);

    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(8.0)
        .mb(10.0)
        .body(|ui| {
            ui.row().items_center().gap(5.0).body(|ui| {
                for (idx, lbl) in [
                    (0usize, format!("{} {total_cnt}", t_pub("ctxm_filter_all"))),
                    (1, format!("{} {run_cnt}", t_pub("startup_state_running"))),
                    (2, format!("{} {stop_cnt}", t_pub("startup_state_stopped"))),
                ] {
                    if chip_button(
                        ui,
                        ("svc_st", idx),
                        p,
                        &lbl,
                        state.startup.svc_state_idx == idx,
                        None,
                        false,
                        state.reduced_motion,
                    ) {
                        state.startup.svc_state_idx = idx;
                    }
                }
            });
            ui.checkbox(
                &mut state.startup.svc_hide_ms,
                t_pub("startup_hide_ms_svcs"),
            );
        });

    let filtered: Vec<usize> = scoped
        .into_iter()
        .filter(|&i| {
            let s = &state.startup.snapshot.services[i];
            match state.startup.svc_state_idx {
                1 => s.running,
                2 => !s.running,
                _ => true,
            }
        })
        .collect();

    if filtered.is_empty() {
        l1_card(ui, p, |ui| {
            let has_flt = !state.startup.svc_query.is_empty()
                || state.startup.svc_state_idx != 0
                || state.startup.svc_start_type_idx != 0;
            let mut clear = false;
            ui.empty(t_pub("startup_svc_empty"))
                .icon(IconName::Settings)
                .children(|ui| {
                    if has_flt && ui.button(t_pub("btn_clear_filters")).small().clicked() {
                        clear = true;
                    }
                });
            if clear {
                state.startup.svc_query.clear();
                state.startup.svc_state_idx = 0;
                state.startup.svc_start_type_idx = 0;
            }
        });
        return;
    }

    let mut open_id: Option<String> = None;

    const ROW_H: f32 = 52.0;
    let uac_h = if !state.ctx_mgr.pending_hklm.is_empty() || !state.startup.pending_ops.is_empty() {
        48.0
    } else {
        0.0
    };
    let max_h = (state.last_window_h - 226.0 - uac_h).max(160.0);
    let list_h = (filtered.len() as f32 * ROW_H).min(max_h);

    l1_card(ui, p, |ui| {
        ui.list(filtered.len())
            .row_height(ROW_H)
            .h(list_h)
            .show(|ui, pos| {
                let idx = filtered[pos];
                let s = &state.startup.snapshot.services[idx];
                let pending_run = state.startup.pending_ops.get(&format!("svc_ctrl:{}", s.id));
                let pending_type = state.startup.pending_ops.get(&format!("svc_type:{}", s.id));

                ui.column().w_fill().h(ROW_H).body(|ui| {
                    if pos > 0 {
                        row_divider(ui, p);
                    }
                    ui.row()
                        .w_fill()
                        .h(Sizing::FILL)
                        .px(3.0)
                        .py(2.0)
                        .body(|ui| {
                            let row_resp = ui
                                .row()
                                .w_fill()
                                .items_center()
                                .gap(10.0)
                                .px(9.0)
                                .py(6.0)
                                .rounded(R_ROW)
                                .hover(move |st| st.bg(p.row_hover))
                                .active(move |st| st.bg(p.row_active))
                                .body_with_response(|ui| {
                                    let (icon_bg, icon_fg) = if s.running {
                                        (p.success_bg, p.success)
                                    } else {
                                        (p.l2, p.text3)
                                    };
                                    render_app_icon(
                                        ui,
                                        p,
                                        s.icon.as_ref(),
                                        s.icon_light_glyph,
                                        s.icon_dark_glyph,
                                        AppIconStyle::filled(IconName::Settings, icon_bg, icon_fg),
                                    );

                                    ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                                        ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                            ui.text(&s.display_name)
                                                .text_size(FS_BODY)
                                                .font_medium()
                                                .text_color(p.text1)
                                                .truncate();
                                            if s.is_protected {
                                                pill_tag(
                                                    ui,
                                                    p,
                                                    &t_pub("startup_badge_protected"),
                                                    TagTone::Warning,
                                                );
                                            } else if s.is_microsoft {
                                                pill_tag(
                                                    ui,
                                                    p,
                                                    &t_pub("startup_badge_system"),
                                                    TagTone::Warning,
                                                );
                                            }
                                            if let Some(PendingStartupOp::ServiceControl {
                                                action,
                                                ..
                                            }) = pending_run
                                            {
                                                let b = match action {
                                                    ServiceAction::Start => {
                                                        t_pub("stage_pending_start")
                                                    }
                                                    ServiceAction::Stop => {
                                                        t_pub("stage_pending_stop")
                                                    }
                                                    ServiceAction::Restart => {
                                                        t_pub("stage_pending_restart")
                                                    }
                                                };
                                                pill_tag(ui, p, &b, TagTone::Warning);
                                            }
                                            if let Some(PendingStartupOp::ServiceStartType {
                                                start_type,
                                                ..
                                            }) = pending_type
                                            {
                                                let b = t_args(
                                                    "stage_pending_type",
                                                    &[&start_type_label(*start_type)],
                                                );
                                                pill_tag(ui, p, &b, TagTone::Warning);
                                            }
                                        });
                                        let sub = if let Some(pid) = s.pid {
                                            format!(
                                                "{} · {} · PID {pid}",
                                                s.service_name, s.publisher
                                            )
                                        } else {
                                            format!("{} · {}", s.service_name, s.publisher)
                                        };
                                        ui.text(sub)
                                            .text_size(FS_SUB)
                                            .tabular_nums(true)
                                            .text_color(p.text3)
                                            .truncate();
                                    });

                                    ui.row().items_center().gap(6.0).body(|ui| {
                                        let (run_lbl, run_tone) = if s.running {
                                            (t_pub("startup_state_running"), TagTone::Success)
                                        } else {
                                            (t_pub("startup_state_stopped"), TagTone::Neutral)
                                        };
                                        pill_tag(ui, p, &run_lbl, run_tone);
                                        pill_tag(
                                            ui,
                                            p,
                                            &start_type_label(s.start_type),
                                            TagTone::Neutral,
                                        );
                                    });
                                });
                            if row_resp.clicked() {
                                open_id = Some(s.id.clone());
                            }
                        });
                });
            });
    });

    if let Some(id) = open_id {
        state.startup.detail = Some(StartupDetailTarget::Service(id));
        state.startup.detail_closing = false;
        state.open_dialog_queue.push("startup_detail_drawer");
    }
}

// ============================================================================
// Right Inspector Detail Drawer (404px Sheet)
// ============================================================================

fn kv_row(ui: &mut Ui<'_>, p: &CandyPalette, k: &str, v: &str) {
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(10.0)
        .py(4.0)
        .body(|ui| {
            ui.text(k).text_size(FS_CTRL).text_color(p.text3);
            ui.text(v)
                .text_size(FS_CTRL)
                .tabular_nums(true)
                .text_color(p.text1)
                .truncate();
        });
}

fn code_box(ui: &mut Ui<'_>, p: &CandyPalette, text: &str) {
    let wrapped = wrap_win_path(text, 40);
    render_mono_path_box(ui, p, &wrapped, R_CTRL);
}

fn kv_pill_row(ui: &mut Ui<'_>, p: &CandyPalette, k: &str, v: &str, tone: TagTone) {
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(10.0)
        .py(4.0)
        .body(|ui| {
            ui.text(k).text_size(FS_CTRL).text_color(p.text3);
            pill_tag(ui, p, v, tone);
        });
}

pub fn render_detail_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let Some(target) = state.startup.detail.clone() else {
        return;
    };
    if ui.dialog_dismissed("startup_detail_drawer") {
        state.startup.detail_closing = true;
    }

    let mut request_close = false;
    let mut open_file_req: Option<String> = None;
    let mut open_reg_req: Option<String> = None;
    let mut open_sched_req = false;
    let mut copy_req: Option<String> = None;
    let mut delete_app_req: Option<String> = None;
    let mut run_task_req: Option<(String, String)> = None;
    let mut svc_type_req: Option<(ServiceItem, ServiceStartType)> = None;
    let mut svc_ctrl_req: Option<(ServiceItem, ServiceAction)> = None;

    let copied_active = state
        .startup
        .copied_until
        .is_some_and(|until| Instant::now() < until);

    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);

    let mut drawn = false;
    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui
            .sheet("startup_detail_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                ui.with_theme_body(inner_th, |ui| match &target {
                    StartupDetailTarget::App(id) => {
                        let Some(item) = state
                            .startup
                            .snapshot
                            .apps
                            .iter()
                            .find(|a| &a.id == id)
                            .cloned()
                        else {
                            request_close = true;
                            return;
                        };
                        ui.column().fill().px(16.0).py(14.0).body(|ui| {
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .pb(10.0)
                                .body(|ui| {
                                    ui.text(&item.name)
                                        .w(Sizing::FILL)
                                        .text_size(FS_MODAL)
                                        .font_semibold()
                                        .text_color(p.text1)
                                        .truncate();
                                    if ghost_icon_btn(
                                        ui,
                                        p,
                                        IconName::Close,
                                        &t_pub("btn_close"),
                                        false,
                                        false,
                                    ) {
                                        request_close = true;
                                    }
                                });
                            ui.separator();
                            ui.scroll()
                                .w_fill()
                                .h(Sizing::FILL)
                                .pt(12.0)
                                .pr(8.0)
                                .body(|ui| {
                                    ui.column().w_fill().gap(10.0).body(|ui| {
                                        sheet_card(ui, p, "", |ui| {
                                            kv_row(
                                                ui,
                                                p,
                                                &t_pub("startup_kv_publisher"),
                                                &item.publisher,
                                            );
                                            row_divider(ui, p);
                                            let loc_s = if item.requires_admin {
                                                format!(
                                                    "{} ({})",
                                                    loc_label(item.location),
                                                    t_pub("startup_needs_admin")
                                                )
                                            } else {
                                                loc_label(item.location)
                                            };
                                            kv_row(ui, p, &t_pub("startup_kv_location"), &loc_s);
                                            row_divider(ui, p);
                                            kv_pill_row(
                                                ui,
                                                p,
                                                &t_pub("startup_kv_sig"),
                                                &t_pub(if item.signed {
                                                    "startup_signed"
                                                } else {
                                                    "startup_unsigned"
                                                }),
                                                if item.signed {
                                                    TagTone::Success
                                                } else {
                                                    TagTone::Neutral
                                                },
                                            );
                                            row_divider(ui, p);
                                            let (st_s, st_tone) = if item.broken {
                                                (t_pub("startup_status_broken"), TagTone::Warning)
                                            } else if item.enabled {
                                                (t_pub("startup_status_enabled"), TagTone::Success)
                                            } else {
                                                (t_pub("startup_status_disabled"), TagTone::Neutral)
                                            };
                                            kv_pill_row(
                                                ui,
                                                p,
                                                &t_pub("startup_kv_state"),
                                                &st_s,
                                                st_tone,
                                            );
                                        });
                                        sheet_card(ui, p, &t_pub("startup_kv_cmd"), |ui| {
                                            ui.column().w_fill().gap(8.0).body(|ui| {
                                                code_box(ui, p, &item.command);
                                                ui.row().w_fill().gap(6.0).body(|ui| {
                                                    if !item.target_path.is_empty()
                                                        && !item.broken
                                                        && ghost_accent_btn(
                                                            ui,
                                                            p,
                                                            &t_pub("ctxm_open_file_loc"),
                                                            None,
                                                        )
                                                    {
                                                        open_file_req =
                                                            Some(item.target_path.clone());
                                                    }
                                                    let copy_lbl = if copied_active {
                                                        t_pub("startup_copied")
                                                    } else {
                                                        t_pub("startup_copy_cmd")
                                                    };
                                                    if ghost_accent_btn(ui, p, &copy_lbl, None) {
                                                        copy_req = Some(item.command.clone());
                                                    }
                                                });
                                                ui.text(t_pub("startup_kv_source"))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                code_box(ui, p, &item.reg_source);
                                                if item.reg_source.starts_with("HK") {
                                                    ui.row().w_fill().gap(6.0).body(|ui| {
                                                        if ghost_accent_btn(
                                                            ui,
                                                            p,
                                                            &t_pub("ctxm_open_reg"),
                                                            None,
                                                        ) {
                                                            open_reg_req =
                                                                Some(item.reg_source.clone());
                                                        }
                                                    });
                                                }
                                            });
                                        });
                                    });
                                });
                            ui.separator();
                            let pending_del = state
                                .startup
                                .pending_ops
                                .contains_key(&format!("app_del:{}", item.id));
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .pt(10.0)
                                .body(|ui| {
                                    if item.location != StartupLocation::Uwp {
                                        if ui
                                            .button(t_pub("startup_del_app_btn"))
                                            .danger()
                                            .small()
                                            .disabled(state.startup.op_busy || pending_del)
                                            .clicked()
                                        {
                                            delete_app_req = Some(item.id.clone());
                                        }
                                    } else {
                                        ui.spacer();
                                    }
                                    if ui.button(t_pub("btn_close")).outline().small().clicked() {
                                        request_close = true;
                                    }
                                });
                        });
                    }
                    StartupDetailTarget::Task(id) => {
                        let Some(t) = state
                            .startup
                            .snapshot
                            .tasks
                            .iter()
                            .find(|x| &x.id == id)
                            .cloned()
                        else {
                            request_close = true;
                            return;
                        };
                        ui.column().fill().px(16.0).py(14.0).body(|ui| {
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .pb(10.0)
                                .body(|ui| {
                                    ui.text(&t.name)
                                        .w(Sizing::FILL)
                                        .text_size(FS_MODAL)
                                        .font_semibold()
                                        .text_color(p.text1)
                                        .truncate();
                                    if ghost_icon_btn(
                                        ui,
                                        p,
                                        IconName::Close,
                                        &t_pub("btn_close"),
                                        false,
                                        false,
                                    ) {
                                        request_close = true;
                                    }
                                });
                            ui.separator();
                            ui.scroll()
                                .w_fill()
                                .h(Sizing::FILL)
                                .pt(12.0)
                                .pr(8.0)
                                .body(|ui| {
                                    ui.column().w_fill().gap(10.0).body(|ui| {
                                        sheet_card(ui, p, "", |ui| {
                                            kv_row(ui, p, &t_pub("startup_task_path"), &t.folder);
                                            row_divider(ui, p);
                                            kv_row(ui, p, &t_pub("startup_task_author"), &t.author);
                                            row_divider(ui, p);
                                            kv_row(
                                                ui,
                                                p,
                                                &t_pub("startup_task_trigger"),
                                                &t.trigger_text,
                                            );
                                            row_divider(ui, p);
                                            let res_s = format!(
                                                "{} · {}",
                                                t.last_run,
                                                crate::startup::tasks::format_result_code(
                                                    t.last_result_code,
                                                    state.chinese
                                                )
                                            );
                                            kv_row(ui, p, &t_pub("startup_task_last"), &res_s);
                                            row_divider(ui, p);
                                            kv_row(ui, p, &t_pub("startup_task_next"), &t.next_run);
                                        });
                                        sheet_card(ui, p, &t_pub("startup_task_exec"), |ui| {
                                            ui.column().w_fill().gap(8.0).body(|ui| {
                                                let cmd_s = if t.command.is_empty() {
                                                    "—"
                                                } else {
                                                    &t.command
                                                };
                                                code_box(ui, p, cmd_s);
                                                ui.row().w_fill().gap(6.0).pt(2.0).body(|ui| {
                                                    if !t.target_path.is_empty()
                                                        && ghost_accent_btn(
                                                            ui,
                                                            p,
                                                            &t_pub("ctxm_open_file_loc"),
                                                            None,
                                                        )
                                                    {
                                                        open_file_req = Some(t.target_path.clone());
                                                    }
                                                    if ghost_accent_btn(
                                                        ui,
                                                        p,
                                                        &t_pub("startup_open_taskschd"),
                                                        None,
                                                    ) {
                                                        open_sched_req = true;
                                                    }
                                                });
                                            });
                                        });
                                    });
                                });
                            ui.separator();
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .pt(10.0)
                                .body(|ui| {
                                    let mut run_btn =
                                        ui.button(t_pub("startup_task_run_now")).outline().small();
                                    if state.startup.op_busy {
                                        run_btn = run_btn.disabled(true);
                                    }
                                    if run_btn.clicked() && !state.startup.op_busy {
                                        run_task_req = Some((t.full_path.clone(), t.name.clone()));
                                    }
                                    if ui.button(t_pub("btn_close")).outline().small().clicked() {
                                        request_close = true;
                                    }
                                });
                        });
                    }
                    StartupDetailTarget::Service(id) => {
                        let Some(s) = state
                            .startup
                            .snapshot
                            .services
                            .iter()
                            .find(|x| &x.id == id)
                            .cloned()
                        else {
                            request_close = true;
                            return;
                        };
                        let pending_type = state
                            .startup
                            .pending_ops
                            .get(&format!("svc_type:{}", s.id))
                            .and_then(|op| match op {
                                PendingStartupOp::ServiceStartType { start_type, .. } => {
                                    Some(*start_type)
                                }
                                _ => None,
                            });
                        let cur_type = pending_type.unwrap_or(s.start_type);
                        let type_idx = match cur_type {
                            ServiceStartType::Auto => 0,
                            ServiceStartType::DelayedAuto => 1,
                            ServiceStartType::Manual => 2,
                            ServiceStartType::Disabled => 3,
                        };

                        ui.column().fill().px(16.0).py(14.0).body(|ui| {
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .pb(10.0)
                                .body(|ui| {
                                    ui.text(&s.display_name)
                                        .w(Sizing::FILL)
                                        .text_size(FS_MODAL)
                                        .font_semibold()
                                        .text_color(p.text1)
                                        .truncate();
                                    if ghost_icon_btn(
                                        ui,
                                        p,
                                        IconName::Close,
                                        &t_pub("btn_close"),
                                        false,
                                        false,
                                    ) {
                                        request_close = true;
                                    }
                                });
                            ui.separator();
                            ui.scroll()
                                .w_fill()
                                .h(Sizing::FILL)
                                .pt(12.0)
                                .pr(8.0)
                                .body(|ui| {
                                    ui.column().w_fill().gap(10.0).body(|ui| {
                                        if s.is_protected {
                                            ui.alert(t_pub("startup_svc_protected_alert"))
                                                .warning();
                                        } else if s.is_microsoft {
                                            ui.alert(t_pub("startup_svc_ms_alert")).warning();
                                        }

                                        sheet_card(ui, p, "", |ui| {
                                            kv_row(
                                                ui,
                                                p,
                                                &t_pub("startup_svc_id"),
                                                &s.service_name,
                                            );
                                            row_divider(ui, p);
                                            let run_s = if let Some(pid) = s.pid {
                                                format!(
                                                    "{} (PID {pid})",
                                                    t_pub("startup_state_running")
                                                )
                                            } else {
                                                t_pub("startup_state_stopped")
                                            };
                                            kv_row(ui, p, &t_pub("startup_kv_state"), &run_s);
                                            row_divider(ui, p);
                                            ui.row()
                                                .w_fill()
                                                .justify_between()
                                                .items_center()
                                                .py(4.0)
                                                .body(|ui| {
                                                    ui.text(t_pub("startup_svc_start_type"))
                                                        .text_size(FS_CTRL)
                                                        .text_color(p.text3);
                                                    let labels = [
                                                        t_pub("startup_svc_auto"),
                                                        t_pub("startup_svc_delayed"),
                                                        t_pub("startup_svc_manual"),
                                                        t_pub("startup_svc_disabled"),
                                                    ];
                                                    let refs: Vec<&str> =
                                                        labels.iter().map(String::as_str).collect();
                                                    if let Some(next) = select_index(
                                                        ui,
                                                        type_idx,
                                                        &refs,
                                                        Sizing::Fixed(W_CTRL_SM),
                                                        s.is_protected || state.startup.op_busy,
                                                        None,
                                                    ) {
                                                        let next_st = match next {
                                                            0 => ServiceStartType::Auto,
                                                            1 => ServiceStartType::DelayedAuto,
                                                            2 => ServiceStartType::Manual,
                                                            _ => ServiceStartType::Disabled,
                                                        };
                                                        svc_type_req = Some((s.clone(), next_st));
                                                    }
                                                });
                                            row_divider(ui, p);
                                            kv_row(
                                                ui,
                                                p,
                                                &t_pub("startup_svc_account"),
                                                if s.account.is_empty() {
                                                    "—"
                                                } else {
                                                    &s.account
                                                },
                                            );
                                        });

                                        sheet_card(ui, p, &t_pub("startup_svc_desc_hdr"), |ui| {
                                            ui.column().w_fill().gap(8.0).body(|ui| {
                                                if !s.description.is_empty() {
                                                    ui.text(&s.description)
                                                        .text_size(FS_SUB)
                                                        .text_color(p.text2);
                                                }
                                                ui.text(t_pub("startup_svc_bin"))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                code_box(ui, p, &s.binary_path);
                                                if !s.target_path.is_empty()
                                                    && ghost_accent_btn(
                                                        ui,
                                                        p,
                                                        &t_pub("ctxm_open_file_loc"),
                                                        None,
                                                    )
                                                {
                                                    open_file_req = Some(s.target_path.clone());
                                                }
                                            });
                                        });
                                    });
                                });
                            ui.separator();
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .pt(10.0)
                                .body(|ui| {
                                    ui.row().items_center().gap(6.0).body(|ui| {
                                        let mut toggle_btn = ui
                                            .button(t_pub(if s.running {
                                                "startup_svc_stop_btn"
                                            } else {
                                                "startup_svc_start_btn"
                                            }))
                                            .outline()
                                            .small();
                                        if s.is_protected || state.startup.op_busy {
                                            toggle_btn = toggle_btn.disabled(true);
                                        }
                                        if toggle_btn.clicked()
                                            && !s.is_protected
                                            && !state.startup.op_busy
                                        {
                                            svc_ctrl_req = Some((
                                                s.clone(),
                                                if s.running {
                                                    ServiceAction::Stop
                                                } else {
                                                    ServiceAction::Start
                                                },
                                            ));
                                        }
                                        if s.running {
                                            let mut restart_btn = ui
                                                .button(t_pub("startup_svc_restart_btn"))
                                                .outline()
                                                .small();
                                            if s.is_protected || state.startup.op_busy {
                                                restart_btn = restart_btn.disabled(true);
                                            }
                                            if restart_btn.clicked()
                                                && !s.is_protected
                                                && !state.startup.op_busy
                                            {
                                                svc_ctrl_req =
                                                    Some((s.clone(), ServiceAction::Restart));
                                            }
                                        }
                                    });
                                    if ui.button(t_pub("btn_close")).outline().small().clicked() {
                                        request_close = true;
                                    }
                                });
                        });
                    }
                });
            });
    });

    if let Some(path) = open_file_req
        && let Err(err) = crate::startup::open_file_location(&path)
    {
        state.toast(ToastKind::Error, err);
    }
    if let Some(reg) = open_reg_req
        && let Err(err) = crate::startup::open_registry_key(&reg)
    {
        state.toast(ToastKind::Error, err);
    }
    if open_sched_req && let Err(err) = crate::startup::open_task_scheduler() {
        state.toast(ToastKind::Error, err);
    }
    if let Some(txt) = copy_req {
        crate::startup::copy_text_to_clipboard(&txt);
        state.startup.copied_until = Some(Instant::now() + Duration::from_millis(1400));
        let _ = std::thread::Builder::new()
            .name("copied-reset".into())
            .spawn(|| {
                std::thread::sleep(Duration::from_millis(1450));
                crate::ui::notify_refresh();
            });
    }
    if let Some(id) = delete_app_req {
        state.startup.pending_delete_app_id = Some(id);
        state.open_confirm(ConfirmModal::DeleteStartupApp);
    }
    if let Some((full_path, name)) = run_task_req {
        let (tx, rx) = std::sync::mpsc::channel();
        if std::thread::Builder::new()
            .name("startup-task-run".into())
            .spawn(move || {
                let result = crate::startup::tasks::run_task_now(&full_path);
                let _ = tx.send(StartupOpResult::RunTaskNow { name, result });
                crate::ui::notify_refresh();
            })
            .is_ok()
        {
            state.startup.op_busy = true;
            state.startup.op_rx = Some(rx);
        }
    }
    if let Some((s, next_st)) = svc_type_req {
        let key = format!("svc_type:{}", s.id);
        if next_st == s.start_type {
            state.startup.pending_ops.remove(&key);
        } else {
            let op = PendingStartupOp::ServiceStartType {
                id: s.id.clone(),
                service_name: s.service_name.clone(),
                start_type: next_st,
            };
            if s.is_microsoft && next_st == ServiceStartType::Disabled {
                state.startup.pending_ms_svc_op = Some((
                    t_args("startup_ms_svc_disable_title", &[&s.display_name]),
                    t_pub("startup_ms_svc_disable_desc"),
                    op,
                ));
                state.open_confirm(ConfirmModal::ConfirmMsServiceOp);
            } else {
                state.startup.pending_ops.insert(key, op);
            }
        }
    }
    if let Some((s, action)) = svc_ctrl_req {
        let op = PendingStartupOp::ServiceControl {
            id: s.id.clone(),
            service_name: s.service_name.clone(),
            action,
        };
        if s.is_microsoft && action == ServiceAction::Stop {
            state.startup.pending_ms_svc_op = Some((
                t_args("startup_ms_svc_stop_title", &[&s.display_name]),
                t_pub("startup_ms_svc_stop_desc"),
                op,
            ));
            state.open_confirm(ConfirmModal::ConfirmMsServiceOp);
        } else {
            let key = op.dedup_key();
            state.startup.pending_ops.insert(key, op);
            request_close = true;
        }
    }

    if request_close {
        state.startup.detail_closing = true;
        ui.close_dialog("startup_detail_drawer");
    } else if state.startup.detail_closing && !drawn {
        state.startup.detail = None;
        state.startup.detail_closing = false;
    }
}

// ============================================================================
// Add Startup App Drawer (404px Sheet)
// ============================================================================

pub fn render_add_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if state.startup.add_drawer.is_none() {
        return;
    }
    if let Some([path]) = ui.file_dialog_result("startup_browse_exe")
        && let Some(d) = state.startup.add_drawer.as_mut()
    {
        let p_str = path.to_string_lossy().into_owned();
        d.command = if p_str.contains(' ') {
            format!("\"{p_str}\"")
        } else {
            p_str
        };
        if d.name.trim().is_empty()
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            d.name = stem.to_string();
        }
        d.error = None;
    }

    if ui.dialog_dismissed("startup_add_drawer") {
        let dirty = state
            .startup
            .add_drawer
            .as_ref()
            .is_some_and(|d| !d.closing && d.is_dirty());
        if dirty {
            ui.open_dialog("startup_add_drawer");
            state.open_confirm(ConfirmModal::DiscardAddStartupDrawer);
        } else if let Some(d) = state.startup.add_drawer.as_mut() {
            d.closing = true;
        }
    }

    let mut request_close = false;
    let mut browse_req = false;
    let mut submit_req = false;
    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);

    let mut drawn = false;
    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui
            .sheet("startup_add_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                let Some(drawer) = state.startup.add_drawer.as_mut() else {
                    return;
                };
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().px(16.0).py(14.0).body(|ui| {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .pb(10.0)
                            .body(|ui| {
                                ui.text(t_pub("startup_add_title"))
                                    .text_size(FS_MODAL)
                                    .font_semibold()
                                    .text_color(p.text1);
                                if ghost_icon_btn(
                                    ui,
                                    p,
                                    IconName::Close,
                                    &t_pub("btn_close"),
                                    false,
                                    false,
                                ) {
                                    request_close = true;
                                }
                            });
                        ui.separator();

                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .pt(12.0)
                            .pr(8.0)
                            .body(|ui| {
                                sheet_card(ui, p, "", |ui| {
                                    ui.column().w_fill().gap(10.0).body(|ui| {
                                        ui.column().w_fill().gap(4.0).body(|ui| {
                                            ui.text(t_pub("startup_add_field_name"))
                                                .text_size(FS_SUB)
                                                .font_medium()
                                                .text_color(p.text2);
                                            if ui
                                                .text_input(&mut drawer.name)
                                                .placeholder(t_pub("startup_add_name_ph"))
                                                .small()
                                                .w_fill()
                                                .changed()
                                            {
                                                drawer.error = None;
                                            }
                                        });
                                        ui.column().w_fill().gap(4.0).body(|ui| {
                                            ui.text(t_pub("startup_add_field_cmd"))
                                                .text_size(FS_SUB)
                                                .font_medium()
                                                .text_color(p.text2);
                                            ui.row().w_fill().gap(6.0).body(|ui| {
                                                if ui
                                                    .text_input(&mut drawer.command)
                                                    .placeholder("C:\\Program Files\\...\\app.exe")
                                                    .small()
                                                    .w(Sizing::FILL)
                                                    .changed()
                                                {
                                                    drawer.error = None;
                                                }
                                                if ui
                                                    .button(t_pub("btn_browse"))
                                                    .outline()
                                                    .small()
                                                    .clicked()
                                                {
                                                    browse_req = true;
                                                }
                                            });
                                        });
                                        ui.column().w_fill().gap(4.0).body(|ui| {
                                            ui.text(t_pub("startup_add_field_scope"))
                                                .text_size(FS_SUB)
                                                .font_medium()
                                                .text_color(p.text2);
                                            let labels = [
                                                t_pub("startup_add_scope_hkcu"),
                                                t_pub("startup_add_scope_hklm"),
                                            ];
                                            let refs = [labels[0].as_str(), labels[1].as_str()];
                                            if let Some(next) = select_index(
                                                ui,
                                                drawer.loc_idx,
                                                &refs,
                                                Sizing::FILL,
                                                false,
                                                None,
                                            ) {
                                                drawer.loc_idx = next;
                                                drawer.error = None;
                                            }
                                        });
                                    });
                                });
                            });

                        if let Some(err) = drawer.error.as_deref() {
                            ui.column().w_fill().pb(8.0).body(|ui| {
                                ui.alert(err).danger();
                            });
                        }

                        ui.separator();
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .pt(10.0)
                            .body(|ui| {
                                if ui
                                    .button(t_pub("common_cancel"))
                                    .outline()
                                    .small()
                                    .clicked()
                                {
                                    request_close = true;
                                }
                                if ui
                                    .button(t_pub("startup_add_btn"))
                                    .primary()
                                    .small()
                                    .clicked()
                                {
                                    submit_req = true;
                                }
                            });
                    });
                });
            });
    });

    if browse_req {
        crate::ui::prepare_file_dialog(ui, state);
        let dlg = FileDialog::open_file()
            .title(t_pub("ctx_browse_title"))
            .filter(
                t_pub("ctx_filter_programs"),
                &["exe", "bat", "cmd", "lnk", "ps1"],
            );
        ui.show_file_dialog("startup_browse_exe", dlg);
    }

    if submit_req && let Some(d) = state.startup.add_drawer.as_mut() {
        let name = d.name.trim().to_string();
        let cmd = d.command.trim().to_string();
        let loc = if d.loc_idx == 1 {
            StartupLocation::HklmRun
        } else {
            StartupLocation::HkcuRun
        };
        let dup_existing = state
            .startup
            .snapshot
            .apps
            .iter()
            .any(|a| a.location == loc && a.key_id.eq_ignore_ascii_case(&name));
        let dup_pending = state.startup.pending_ops.values().any(|op| {
            matches!(
                op,
                PendingStartupOp::AddApp {
                    name: n,
                    location: l,
                    ..
                } if *l == loc && n.eq_ignore_ascii_case(&name)
            )
        });
        if name.is_empty() {
            d.error = Some(t_pub("startup_add_err_name"));
        } else if cmd.is_empty() {
            d.error = Some(t_pub("startup_add_err_cmd"));
        } else if dup_existing || dup_pending {
            d.error = Some(t_args("startup_add_err_dup", &[&name]));
        } else if loc == StartupLocation::HkcuRun {
            match crate::startup::apps::add_startup_app(loc, &name, &cmd) {
                Ok(()) => {
                    d.closing = true;
                    ui.close_dialog("startup_add_drawer");
                    start_async_scan(state, false);
                    state.toast(ToastKind::Success, t_args("startup_add_done", &[&name]));
                }
                Err(err) => {
                    d.error = Some(err);
                }
            }
        } else {
            d.closing = true;
            ui.close_dialog("startup_add_drawer");
            let op = PendingStartupOp::AddApp {
                name,
                command: cmd,
                location: loc,
            };
            state.startup.pending_ops.insert(op.dedup_key(), op);
        }
    }

    if request_close {
        let dirty = state
            .startup
            .add_drawer
            .as_ref()
            .is_some_and(|d| d.is_dirty());
        if dirty {
            state.open_confirm(ConfirmModal::DiscardAddStartupDrawer);
        } else {
            if let Some(d) = state.startup.add_drawer.as_mut() {
                d.closing = true;
            }
            ui.close_dialog("startup_add_drawer");
        }
    } else if state.startup.add_drawer.as_ref().is_some_and(|d| d.closing) && !drawn {
        state.startup.add_drawer = None;
    }
}
