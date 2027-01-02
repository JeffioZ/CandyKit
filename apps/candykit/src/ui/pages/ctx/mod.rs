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
use candykit_core::i18n::MsgKey;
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
    CandyPalette, FS_BODY, FS_CTRL, FS_META, FS_MODAL, FS_SUB, R_CTRL, R_ROW, R_SHEET_CARD,
    W_CTRL_SM,
};
use crate::ui::widgets::{
    AppIconStyle, ContainerDynExt, DialogDynExt, DropdownMenuDynExt, EmptyDynExt, TagTone,
    chip_button, drawer_error_dock, drawer_header, drawer_kv_group, drawer_kv_row,
    empty_filter_card, ghost_accent_btn, ghost_icon_btn, l1_card, l1_virtual_list, loading_state,
    outline_icon_btn, pill_tag, render_app_icon, render_mono_path_box, row_divider, section_label,
    section_label_first, segmented_choice, select_index, setting_row, setting_switch_row,
    sheet_card, sheet_list_card, text_display_cols, truncated_text, vertical_row_divider,
};
use crate::{cfg_map, t_args, t_pub};

const SCOPES: [(&str, MsgKey); 5] = [
    (core_ctx::SCOPE_FILE, MsgKey::CtxScopeFile),
    (core_ctx::SCOPE_DIR, MsgKey::CtxScopeDir),
    (core_ctx::SCOPE_FILE_DIR, MsgKey::CtxScopeFileDir),
    (core_ctx::SCOPE_BACKGROUND, MsgKey::CtxScopeBackground),
    (core_ctx::SCOPE_ALL, MsgKey::CtxScopeAll),
];

pub(crate) const SLOT_CTX_SCAN: &str = "ctx.scan";
pub(crate) const SLOT_CTX_EXT_SCAN: &str = "ctx.ext_scan";
pub(crate) const SLOT_CTX_OP: &str = "ctx.op";

pub(crate) fn start_async_scan(state: &mut UiState, show_toast: bool) {
    if state.ctx_mgr.scanning {
        return;
    }
    state.ctx_mgr.scanning = true;
    let lang = state.lang;
    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_CTX_SCAN, move |_token| {
            (crate::ctx::manager::scan_all(lang), show_toast)
        });
}

pub(crate) fn on_scan_finished(state: &mut UiState, items: Vec<ManagedEntry>, show_toast: bool) {
    let count = items.len();
    state.ctx_mgr.items = items;
    state.ctx_mgr.items_version = state.ctx_mgr.items_version.wrapping_add(1);
    // Prune stale queued HKLM patches if the entry vanished externally or
    // already matches the target state on disk (check both main and by-extension lists).
    state.ctx_mgr.pending_hklm.retain(|patch| {
        state
            .ctx_mgr
            .items
            .iter()
            .chain(state.ctx_mgr.ext_items.iter())
            .find(|e| e.id == patch.id)
            .is_some_and(|e| e.mode != patch.mode || e.title != patch.title)
    });
    state.ctx_mgr.loaded = true;
    state.ctx_mgr.scanning = false;
    if show_toast {
        state.toast(
            ToastKind::Info,
            t_args(MsgKey::CtxmRefreshedToast, &[&count.to_string()]),
        );
    }
}

pub(crate) fn start_async_ext_scan(state: &mut UiState, raw_ext: &str) {
    let Some(ext) = crate::ctx::manager::normalize_extension(raw_ext) else {
        state.toast(ToastKind::Warning, t_pub(MsgKey::CtxmExtInvalid));
        return;
    };
    state.ctx_mgr.ext_query = ext.clone();
    state.ctx_mgr.ext_scanning = true;
    let lang = state.lang;
    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_CTX_EXT_SCAN, move |_token| {
            let items = crate::ctx::manager::scan_extension(&ext, lang);
            (ext, items)
        });
}

pub(crate) fn on_ext_scan_finished(state: &mut UiState, ext: String, items: Vec<ManagedEntry>) {
    state.ctx_mgr.ext_scanned_for = ext;
    state.ctx_mgr.ext_items = items;
    state.ctx_mgr.items_version = state.ctx_mgr.items_version.wrapping_add(1);
    state.ctx_mgr.ext_scanning = false;
}

pub fn render_header(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let ctx_enabled = cfg_map(|c| c.ctx.enabled);
    let master_disabled = !ctx_enabled;

    // ---- Sub-toolbar: 5 Segmented tabs + contextual actions + Options + Refresh ----
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .body(|ui| {
            if segmented_choice(
                ui,
                p,
                &mut state.ctx_tab,
                &[
                    (CtxSubTab::Manage, crate::t_str(MsgKey::CtxTabManage)),
                    (CtxSubTab::NewMenu, crate::t_str(MsgKey::CtxTabNewMenu)),
                    (CtxSubTab::SendTo, crate::t_str(MsgKey::CtxTabSendto)),
                    (CtxSubTab::Enhance, crate::t_str(MsgKey::CtxTabEnhance)),
                    (CtxSubTab::Rules, crate::t_str(MsgKey::CtxTabRules)),
                ],
            ) {
                state.reset_scroll = true;
            }

            let busy = state.ctx_mgr.op_busy;
            ui.row().items_center().gap(6.0).body(|ui| {
                match state.ctx_tab {
                    CtxSubTab::Manage => {
                        let modified_count = count_modified_entries(state);
                        if modified_count > 0 {
                            let mut restore_btn = ui
                                .button(t_args(
                                    MsgKey::CtxmRestoreAll,
                                    &[&modified_count.to_string()],
                                ))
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
                            .button(t_pub(MsgKey::CtxNewAddBtn))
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
                            .button(t_pub(MsgKey::CtxSendtoAddBtn))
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
                                .button(t_pub(MsgKey::CtxAdd))
                                .primary()
                                .small()
                                .icon(IconName::Plus)
                                .icon_end(IconName::ChevronDown)
                                .response();
                            ui.dropdown_menu(&btn)
                                .side(Side::Bottom)
                                .align(Align::End)
                                .body(|ui| {
                                    if ui.menu_item(t_pub(MsgKey::CtxPresetOpenWith)).clicked() {
                                        state.open_ctx_drawer(None, crate::ctx::preset_rule(0));
                                    }
                                    if ui.menu_item(t_pub(MsgKey::CtxPresetTerminal)).clicked() {
                                        state.open_ctx_drawer(None, crate::ctx::preset_rule(1));
                                    }
                                    if ui.menu_item(t_pub(MsgKey::CtxPresetBlank)).clicked() {
                                        state.open_ctx_drawer(None, crate::ctx::preset_rule(2));
                                    }
                                    ui.menu_separator();
                                    if ui.menu_item(t_pub(MsgKey::CtxAddSeparator)).clicked() {
                                        let base =
                                            crate::runtime::lock(&crate::ctx::exec::CTX_RULES)
                                                .clone();
                                        if base.len() >= core_ctx::MAX_CTX_RULES {
                                            state.toast(
                                                ToastKind::Error,
                                                t_args(
                                                    MsgKey::CtxIssueLimit,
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
                if outline_icon_btn(
                    ui,
                    IconName::Settings,
                    crate::t_str(MsgKey::FeatureSettings),
                    false,
                ) {
                    state.ctx_mgr.options_drawer_open = true;
                    state.open_dialog_queue.push("ctx_options_drawer");
                }

                // Permanently right-anchored Refresh button (fixed 28x28 square)
                let refresh_disabled = state.ctx_mgr.scanning || busy;
                if outline_icon_btn(
                    ui,
                    IconName::Refresh,
                    crate::t_str(MsgKey::CtxmRescan),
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
            ui.text(crate::t_str(MsgKey::CtxManagerDisabled))
                .text_size(FS_SUB)
                .text_color(fg);
            if ui
                .button(t_pub(MsgKey::CtxQuickEnable))
                .primary()
                .small()
                .clicked()
            {
                if let Err(err) = crate::edit_config(|c| c.ctx.enabled = true) {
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
            ui.text(crate::t_str(MsgKey::CtxWin11MoreOptionsHint))
                .w(Sizing::FILL)
                .text_size(FS_SUB)
                .text_color(fg);
            if ghost_accent_btn(ui, p, crate::t_str(MsgKey::CtxWin11OpenOptions), None) {
                state.ctx_mgr.options_drawer_open = true;
                state.open_dialog_queue.push("ctx_options_drawer");
            }
        });
}

pub(crate) fn clear_frame_caches() {
    manage_tab::clear_frame_cache();
    new_menu_tab::clear_frame_cache();
    sendto_tab::clear_frame_cache();
}

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let cfg = crate::runtime::cfg_snapshot();
    let master_disabled = !cfg.ctx.enabled;

    let mut root_col = ui.column().w_fill();
    if matches!(
        state.ctx_tab,
        CtxSubTab::Manage | CtxSubTab::NewMenu | CtxSubTab::SendTo
    ) {
        root_col = root_col.h_fill();
    }
    root_col.body(|ui| match state.ctx_tab {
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
            if cfg.ctx.enabled && (blocked || !conflict.is_empty()) {
                let msg = if blocked {
                    t_pub(MsgKey::CtxConfigBlocked)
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
