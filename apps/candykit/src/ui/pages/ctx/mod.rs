//! Context Menu feature module — split by sub-tab and dialog responsibility:
//! - `manage_tab`: Explorer static context menu scanner & editor
//! - `new_menu_tab`: ShellNew ("New") menu manager
//! - `sendto_tab`: Send To menu manager
//! - `enhance_tab`: Built-in context menu enhancements & options drawer
//! - `rules_tab`: Custom context menu rules & editor drawer
//! - `dialogs`: Shared restore-defaults confirmation modal
//! - dialogs: Shared restore-defaults confirmation modal

mod dialogs;
mod enhance_tab;
mod manage_tab;
mod new_menu_tab;
mod rules_tab;
mod sendto_tab;

pub use enhance_tab::render_options_drawer;
pub use manage_tab::{render_manager_drawer, restore_all_managed};
pub use new_menu_tab::{render_add_new_menu_drawer, render_restore_new_menu_modal};
pub use rules_tab::render_drawer;
pub use sendto_tab::{render_add_sendto_drawer, render_restore_sendto_modal};

use candykit_core::ctx_catalog::{DisplayMode, EntryKind, SceneFilter};
use candykit_core::ctx_menu as core_ctx;
use cpui::{Align, FileDialog, IconName, Side, Sizing, Ui};
use dialogs::{RestoreDefaultsDialogSpec, render_restore_defaults_dialog};
use enhance_tab::render_enhance_tab;
use manage_tab::{
    apply_or_queue_entry, count_modified_entries, effective_entry_state, render_entry_icon_well,
    render_explorer_refresh_banner, render_manage_tab, spawn_explorer_refresh,
};
use new_menu_tab::render_new_menu_tab;
use rules_tab::render_rules_list;
use sendto_tab::render_sendto_tab;

use crate::ctx::manager::{ManagedEntry, PendingHklmPatch};
use crate::ui::state::{
    AddNewMenuDrawer, AddSendToDrawer, ConfirmModal, CtxDrawer, CtxSubTab, CtxViewFilter,
    NewMenuFilter, ToastKind, UiState, UndoPayload,
};
use crate::ui::tokens::{
    CandyPalette, FS_BODY, FS_CTRL, FS_META, FS_MODAL, FS_SUB, R_ROW, R_SHEET_CARD, W_CTRL_SM,
};
use crate::ui::widgets::{
    AppIconStyle, ContainerDynExt, SheetDynExt, TagTone, UiDynExt, chip_button, ghost_accent_btn,
    ghost_icon_btn, l1_card, loading_state, outline_icon_btn, pill_tag, render_app_icon,
    render_mono_path_box, row_divider, section_label, section_label_first, segmented_theme,
    select_index, setting_row, setting_switch_row, sheet_canvas_theme, sheet_card,
    sheet_inner_theme, vertical_row_divider, wrap_win_path,
};
use crate::{cfg_map, t_args, t_pub};

const SCOPES: [(&str, &str); 5] = [
    (core_ctx::SCOPE_FILE, "ctx_scope_file"),
    (core_ctx::SCOPE_DIR, "ctx_scope_dir"),
    (core_ctx::SCOPE_FILE_DIR, "ctx_scope_file_dir"),
    (core_ctx::SCOPE_BACKGROUND, "ctx_scope_background"),
    (core_ctx::SCOPE_ALL, "ctx_scope_all"),
];

pub(crate) fn start_async_scan(state: &mut UiState, show_toast: bool) {
    if state.ctx_mgr.scanning {
        return;
    }
    state.ctx_mgr.scanning = true;
    let chinese = state.chinese;
    let (tx, rx) = std::sync::mpsc::channel();
    state.ctx_mgr.scan_rx = Some(rx);
    let _ = std::thread::Builder::new()
        .name("ctx-scan".into())
        .spawn(move || {
            let items = crate::ctx::manager::scan_all(chinese);
            let _ = tx.send((items, show_toast));
            crate::ui::notify_refresh();
        });
}

fn poll_async_scan(state: &mut UiState) {
    let received = match state.ctx_mgr.scan_rx.as_ref().map(|rx| rx.try_recv()) {
        Some(Ok(v)) => Some(v),
        Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
            state.ctx_mgr.scanning = false;
            state.ctx_mgr.scan_rx = None;
            return;
        }
        _ => None,
    };
    if let Some((items, show_toast)) = received {
        let count = items.len();
        state.ctx_mgr.items = items;
        // Prune stale queued HKLM patches if the entry vanished externally or
        // already matches the target state on disk.
        state.ctx_mgr.pending_hklm.retain(|patch| {
            state
                .ctx_mgr
                .items
                .iter()
                .find(|e| e.id == patch.id)
                .is_some_and(|e| e.mode != patch.mode || e.title != patch.title)
        });
        state.ctx_mgr.loaded = true;
        state.ctx_mgr.scanning = false;
        state.ctx_mgr.scan_rx = None;
        if show_toast {
            state.toast(
                ToastKind::Info,
                t_args("ctxm_refreshed_toast", &[&count.to_string()]),
            );
        }
    }
}

pub(crate) fn start_async_ext_scan(state: &mut UiState, raw_ext: &str) {
    let Some(ext) = crate::ctx::manager::normalize_extension(raw_ext) else {
        state.toast(ToastKind::Warning, t_pub("ctxm_ext_invalid"));
        return;
    };
    state.ctx_mgr.ext_query = ext.clone();
    state.ctx_mgr.ext_scanning = true;
    let chinese = state.chinese;
    let (tx, rx) = std::sync::mpsc::channel();
    state.ctx_mgr.ext_scan_rx = Some(rx);
    let _ = std::thread::Builder::new()
        .name("ctx-ext-scan".into())
        .spawn(move || {
            let items = crate::ctx::manager::scan_extension(&ext, chinese);
            let _ = tx.send((ext, items));
            crate::ui::notify_refresh();
        });
}

fn poll_async_ext_scan(state: &mut UiState) {
    let received = match state.ctx_mgr.ext_scan_rx.as_ref().map(|rx| rx.try_recv()) {
        Some(Ok(v)) => Some(v),
        Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
            state.ctx_mgr.ext_scanning = false;
            state.ctx_mgr.ext_scan_rx = None;
            return;
        }
        _ => None,
    };
    if let Some((ext, items)) = received {
        state.ctx_mgr.ext_scanned_for = ext;
        state.ctx_mgr.ext_items = items;
        state.ctx_mgr.ext_scanning = false;
        state.ctx_mgr.ext_scan_rx = None;
    }
}

pub fn render_header(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    poll_async_scan(state);
    poll_async_ext_scan(state);
    let ctx_enabled = cfg_map(|c| c.ctx_menu_enabled);
    let master_disabled = !ctx_enabled;

    // ---- Sub-toolbar: 4 Segmented tabs + contextual actions + Options + Refresh ----
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .body(|ui| {
            let seg_th = segmented_theme(ui, p);
            ui.with_theme_body(seg_th, |ui| {
                if ui.segmented(&mut state.ctx_tab).small().children(|g| {
                    g.item(CtxSubTab::Manage, t_pub("ctx_tab_manage"));
                    g.item(CtxSubTab::NewMenu, t_pub("ctx_tab_new_menu"));
                    g.item(CtxSubTab::SendTo, t_pub("ctx_tab_sendto"));
                    g.item(CtxSubTab::Enhance, t_pub("ctx_tab_enhance"));
                    g.item(CtxSubTab::Rules, t_pub("ctx_tab_rules"));
                }) {
                    state.reset_scroll = true;
                }
            });

            let busy = state.ctx_mgr.op_busy;
            ui.row().items_center().gap(6.0).body(|ui| {
                match state.ctx_tab {
                    CtxSubTab::Manage => {
                        let modified_count = count_modified_entries(state);
                        if modified_count > 0 {
                            let mut restore_btn = ui
                                .button(t_args("ctxm_restore_all", &[&modified_count.to_string()]))
                                .outline()
                                .small();
                            if busy {
                                restore_btn = restore_btn.disabled(true);
                            }
                            if restore_btn.clicked() && !busy {
                                state.open_confirm(ConfirmModal::RestoreAllManaged);
                            }
                        }
                    }
                    CtxSubTab::NewMenu => {
                        let mut add_btn = ui
                            .button(t_pub("ctx_new_add_btn"))
                            .primary()
                            .small()
                            .icon(IconName::Plus);
                        if busy {
                            add_btn = add_btn.disabled(true);
                        }
                        if add_btn.clicked() && !busy {
                            state.ctx_mgr.add_new_drawer = Some(AddNewMenuDrawer::default());
                            state.open_dialog_queue.push("add_new_menu_drawer");
                        }
                    }
                    CtxSubTab::SendTo => {
                        let mut add_btn = ui
                            .button(t_pub("ctx_sendto_add_btn"))
                            .primary()
                            .small()
                            .icon(IconName::Plus);
                        if busy {
                            add_btn = add_btn.disabled(true);
                        }
                        if add_btn.clicked() && !busy {
                            state.ctx_mgr.add_sendto_drawer = Some(AddSendToDrawer::default());
                            state.open_dialog_queue.push("add_sendto_drawer");
                        }
                    }
                    CtxSubTab::Enhance => {}
                    CtxSubTab::Rules => {
                        let mut actions = ui.row().items_center().gap(6.0);
                        if master_disabled {
                            actions = actions.disabled(true);
                        }
                        actions.body(|ui| {
                            let btn = ui
                                .button(t_pub("ctx_add"))
                                .primary()
                                .small()
                                .icon(IconName::Plus)
                                .icon_end(IconName::ChevronDown)
                                .response();
                            ui.dropdown_menu(&btn)
                                .side(Side::Bottom)
                                .align(Align::End)
                                .children(|ui| {
                                    if ui.menu_item(t_pub("ctx_preset_open_with")).clicked() {
                                        state.open_ctx_drawer(None, crate::ctx::preset_rule(0));
                                    }
                                    if ui.menu_item(t_pub("ctx_preset_terminal")).clicked() {
                                        state.open_ctx_drawer(None, crate::ctx::preset_rule(1));
                                    }
                                    if ui.menu_item(t_pub("ctx_preset_blank")).clicked() {
                                        state.open_ctx_drawer(None, crate::ctx::preset_rule(2));
                                    }
                                    ui.menu_separator();
                                    if ui.menu_item(t_pub("ctx_add_separator")).clicked() {
                                        let base =
                                            crate::runtime::lock(&crate::ctx::exec::CTX_RULES)
                                                .clone();
                                        if base.len() >= core_ctx::MAX_CTX_RULES {
                                            state.toast(
                                                ToastKind::Error,
                                                t_args(
                                                    "ctx_issue_limit",
                                                    &[&core_ctx::MAX_CTX_RULES.to_string()],
                                                ),
                                            );
                                        } else {
                                            let mut next = base.clone();
                                            next.push(crate::ctx::new_separator());
                                            if let Err(err) =
                                                crate::runtime::save_ctx_rules(&base, &next)
                                            {
                                                state.toast(ToastKind::Error, err.message());
                                            }
                                        }
                                    }
                                });
                        });
                    }
                }

                // Options drawer icon button (fixed 28x28 square so flex never squashes it)
                if outline_icon_btn(ui, IconName::Settings, &t_pub("ctx_tab_options"), false) {
                    state.ctx_mgr.options_drawer_open = true;
                    state.open_dialog_queue.push("ctx_options_drawer");
                }

                // Permanently right-anchored Refresh button (fixed 28x28 square)
                let refresh_disabled = state.ctx_mgr.scanning || busy;
                if outline_icon_btn(
                    ui,
                    IconName::Refresh,
                    &t_pub("ctxm_rescan"),
                    refresh_disabled,
                ) && !refresh_disabled
                {
                    start_async_scan(state, true);
                    if state.ctx_tab == CtxSubTab::Manage
                        && state.ctx_mgr.scene == SceneFilter::ByExtension
                        && !state.ctx_mgr.ext_scanned_for.is_empty()
                    {
                        let ext = state.ctx_mgr.ext_scanned_for.clone();
                        start_async_ext_scan(state, &ext);
                    }
                }
            });
        });
}

fn render_paused_banner(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let hc = crate::theme::contrast::active();
    let (bg, border, fg) = if hc {
        (p.l0, p.primary, p.text1)
    } else if p.dark {
        (
            p.l1.mix(p.warning, 0.14),
            p.l1.mix(p.warning, 0.34),
            p.warning,
        )
    } else {
        (p.warning_bg, p.warning_bg.mix(p.warning, 0.24), p.warning)
    };
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(8.0)
        .bg(bg)
        .border(1.0, border)
        .rounded(R_ROW)
        .px(12.0)
        .py(8.0)
        .mb(10.0)
        .body(|ui| {
            ui.text(t_pub("ctx_manager_disabled"))
                .text_size(FS_SUB)
                .text_color(fg);
            if ui
                .button(t_pub("ctx_quick_enable"))
                .primary()
                .small()
                .clicked()
            {
                if let Err(err) = crate::edit_config(|c| c.ctx_menu_enabled = true) {
                    state.toast(ToastKind::Error, err);
                } else {
                    crate::ctx::menu::sync("quick-enable");
                    crate::refresh_status();
                }
            }
        });
}

fn render_win11_classic_hint(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !crate::system::is_windows_11() {
        return;
    }
    let classic_on = matches!(
        crate::ctx::menu::classic_state(),
        crate::ctx::menu::ClassicState::ByUs | crate::ctx::menu::ClassicState::ByOther
    );
    if classic_on {
        return;
    }
    let hc = crate::theme::contrast::active();
    let (bg, border, fg) = if hc {
        (p.l0, p.primary, p.text1)
    } else if p.dark {
        (
            p.l1.mix(p.primary, 0.14),
            p.l1.mix(p.primary, 0.34),
            p.on_primary_container,
        )
    } else {
        (
            p.primary_container,
            p.primary_container.mix(p.primary, 0.24),
            p.on_primary_container,
        )
    };
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(8.0)
        .bg(bg)
        .border(1.0, border)
        .rounded(R_ROW)
        .px(12.0)
        .py(7.0)
        .mb(10.0)
        .body(|ui| {
            ui.text(t_pub("ctx_win11_more_options_hint"))
                .w(Sizing::FILL)
                .text_size(FS_SUB)
                .text_color(fg);
            if ghost_accent_btn(ui, p, &t_pub("ctx_win11_open_options"), None) {
                state.ctx_mgr.options_drawer_open = true;
                state.open_dialog_queue.push("ctx_options_drawer");
            }
        });
}

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let cfg = cfg_map(Clone::clone);
    let master_disabled = !cfg.ctx_menu_enabled;

    ui.column().w_fill().body(|ui| match state.ctx_tab {
        CtxSubTab::Manage => render_manage_tab(ui, p, state),
        CtxSubTab::NewMenu => render_new_menu_tab(ui, p, state),
        CtxSubTab::SendTo => render_sendto_tab(ui, p, state),
        CtxSubTab::Enhance => render_enhance_tab(ui, p, state, &cfg, master_disabled),
        CtxSubTab::Rules => {
            if master_disabled {
                render_paused_banner(ui, p, state);
            } else {
                render_win11_classic_hint(ui, p, state);
            }

            let conflict = crate::ctx::conflict_text();
            let blocked = crate::ctx::menu::registration_blocked();
            if cfg.ctx_menu_enabled && (blocked || !conflict.is_empty()) {
                let msg = if blocked {
                    t_pub("ctx_config_blocked")
                } else {
                    conflict
                };
                ui.column().w_fill().mb(10.0).body(|ui| {
                    ui.alert(&msg).warning();
                });
            }

            let mut wrap = ui.column().w_fill();
            if master_disabled {
                wrap = wrap.disabled(true);
            }
            wrap.body(|ui| {
                render_rules_list(ui, p, state, master_disabled);
            });
        }
    });
}
