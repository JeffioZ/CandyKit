//! Startup Manager feature module — split by tab and drawer responsibility:
//! - `apps_tab`: Registry/folder startup apps list & filters
//! - `tasks_tab`: Windows Task Scheduler entries
//! - `services_tab`: Windows services list & controls
//! - `drawers`: Detail inspection drawer & add-startup-item drawer

mod apps_tab;
mod drawers;
mod services_tab;
mod tasks_tab;

pub use drawers::{render_add_drawer, render_detail_drawer};

use apps_tab::render_apps_tab;
use services_tab::render_services_tab;
use std::time::{Duration, Instant};
use tasks_tab::render_tasks_tab;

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
    ghost_icon_btn, l1_card, loading_state, outline_icon_btn, pill_tag, render_app_icon,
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

                let refresh_disabled = state.startup.scanning || busy;
                if outline_icon_btn(
                    ui,
                    IconName::Refresh,
                    &t_pub("ctxm_rescan"),
                    refresh_disabled,
                ) && !refresh_disabled
                {
                    start_async_scan(state, false);
                }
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
