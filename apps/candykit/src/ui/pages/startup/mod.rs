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
use crate::ui::tokens::{CandyPalette, FS_BODY, FS_CTRL, FS_SUB, R_CTRL, R_ROW, W_CTRL_SM};
use crate::ui::widgets::{
    AppIconStyle, ContainerDynExt, EmptyDynExt, MONO_PATH_COLS_CARD, SheetDynExt, TagTone,
    UiDynExt, chip_button, drawer_error_dock, drawer_header, drawer_kv_group, drawer_kv_pill_row,
    drawer_kv_row, ghost_accent_btn, l1_card, l1_virtual_list, loading_state, outline_icon_btn,
    pill_tag, render_app_icon, render_mono_path_box, row_divider, segmented_theme, select_index,
    sheet_canvas_theme, sheet_card, sheet_inner_theme, text_display_cols, vertical_row_divider,
};
use crate::{t_args, t_pub};

pub(crate) const SLOT_STARTUP_SCAN: &str = "startup.scan";
pub(crate) const SLOT_STARTUP_OP: &str = "startup.op";

pub(crate) fn start_async_scan(state: &mut UiState, show_toast: bool) {
    if state.startup.scanning {
        return;
    }
    state.startup.scanning = true;
    let lang = state.lang;
    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_STARTUP_SCAN, move |_token| {
            (crate::startup::scan_all(lang), show_toast)
        });
}

pub(crate) fn on_scan_finished(state: &mut UiState, snap: crate::startup::StartupSnapshot) {
    state.startup.snapshot = snap;
    state.startup.snapshot_version = state.startup.snapshot_version.wrapping_add(1);
    state.startup.svc_cache.valid = false;
    state.startup.loaded = true;
    state.startup.scanning = false;
}

pub(crate) fn on_op_finished(state: &mut UiState, res: StartupOpResult) {
    state.startup.op_busy = false;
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
    state.startup.op_busy = true;
    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_STARTUP_OP, move |_token| {
            let result = crate::startup::apply_pending_batch(&ops);
            StartupOpResult::AppliedBatch { count, result }
        });
}

pub fn render_header(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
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
