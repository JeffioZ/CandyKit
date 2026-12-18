//! Page 5: Context Menu — Menu Manager (read-only static scanner, non-destructive
//! HKCU/SendTo toggles, single-shot HKLM batch elevation, safe delete), Custom Rules
//! (3 presets, separators, reordering, undoable delete), and Menu Options.

use candykit_core::ctx_catalog::{DisplayMode, EntryKind, SceneFilter};
use candykit_core::ctx_menu as core_ctx;
use cpui::{Align, FileDialog, IconName, Side, Sizing, Ui};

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
    ghost_icon_btn, l1_card, loading_state, pill_tag, render_app_icon, render_mono_path_box,
    row_divider, section_label, section_label_first, segmented_theme, select_index, setting_row,
    setting_switch_row, sheet_canvas_theme, sheet_card, sheet_inner_theme, vertical_row_divider,
    wrap_win_path,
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
                if ui
                    .button(t_pub("ctx_tab_options"))
                    .outline()
                    .small()
                    .w(28.0)
                    .icon(IconName::Gear)
                    .icon_only()
                    .tooltip(t_pub("ctx_tab_options"))
                    .clicked()
                {
                    state.ctx_mgr.options_drawer_open = true;
                    state.open_dialog_queue.push("ctx_options_drawer");
                }

                // Permanently right-anchored Refresh button (fixed 28x28 square)
                let mut refresh_btn = ui
                    .button(t_pub("ctxm_rescan"))
                    .outline()
                    .small()
                    .w(28.0)
                    .icon(IconName::Refresh)
                    .icon_only()
                    .tooltip(t_pub("ctxm_rescan"))
                    .focusable_when_disabled(true);
                if state.ctx_mgr.scanning || busy {
                    refresh_btn = refresh_btn.disabled(true);
                }
                if refresh_btn.clicked() && !state.ctx_mgr.scanning && !busy {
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

fn scope_label(scope: &str) -> String {
    SCOPES
        .iter()
        .find(|(k, _)| *k == scope)
        .map(|(_, lk)| t_pub(lk))
        .unwrap_or_else(|| scope.to_string())
}

fn render_rules_list(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    master_disabled: bool,
) {
    let rules = crate::runtime::lock(&crate::ctx::exec::CTX_RULES).clone();
    if !rules.is_empty() {
        let total_cnt = rules.len();
        let enabled_cnt = rules.iter().filter(|r| !r.separator && r.enabled).count();
        let disabled_cnt = rules.iter().filter(|r| !r.separator && !r.enabled).count();
        let sep_cnt = rules.iter().filter(|r| r.separator).count();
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
                        disabled_cnt > 0 || state.ctx_rules_filter_idx == 2,
                    ),
                    (
                        3,
                        format!("{} {sep_cnt}", t_pub("ctx_sep_badge")),
                        sep_cnt > 0 || state.ctx_rules_filter_idx == 3,
                    ),
                ];
                for (idx, lbl, show) in chips {
                    if show
                        && chip_button(
                            ui,
                            ("ctx_rules_flt", idx),
                            p,
                            &lbl,
                            state.ctx_rules_filter_idx == idx,
                            None,
                            false,
                            state.reduced_motion,
                        )
                    {
                        state.ctx_rules_filter_idx = idx;
                    }
                }
            });
    }
    l1_card(ui, p, |ui| {
        if rules.is_empty() {
            let empty = t_pub("ctx_manager_empty");
            let mut lines = empty.lines();
            let title = lines.next().unwrap_or("");
            let sub = lines.next().unwrap_or("");
            ui.column()
                .w_fill()
                .py(24.0)
                .items_center()
                .gap(10.0)
                .body(|ui| {
                    let mut e = ui.empty(title).icon(IconName::Menu);
                    if !sub.is_empty() {
                        e = e.description(sub);
                    }
                    drop(e);
                    if !master_disabled {
                        ui.row().items_center().gap(8.0).body(|ui| {
                            if ui.button(t_pub("ctx_preset_open_with")).small().clicked() {
                                state.open_ctx_drawer(None, crate::ctx::preset_rule(0));
                            }
                            if ui.button(t_pub("ctx_preset_terminal")).small().clicked() {
                                state.open_ctx_drawer(None, crate::ctx::preset_rule(1));
                            }
                        });
                    }
                });
            return;
        }

        let last = rules.len().saturating_sub(1);
        let visible_indices: Vec<usize> = rules
            .iter()
            .enumerate()
            .filter(|(_, r)| match state.ctx_rules_filter_idx {
                1 => !r.separator && r.enabled,
                2 => !r.separator && !r.enabled,
                3 => r.separator,
                _ => true,
            })
            .map(|(i, _)| i)
            .collect();

        if visible_indices.is_empty() {
            let mut clear = false;
            ui.empty(t_pub("ctx_rules_filter_empty"))
                .icon(IconName::Menu)
                .children(|ui| {
                    if ui.button(t_pub("btn_clear_filters")).small().clicked() {
                        clear = true;
                    }
                });
            if clear {
                state.ctx_rules_filter_idx = 0;
            }
            return;
        }

        let mut to_move: Option<(usize, isize)> = None;
        let mut to_del: Option<usize> = None;
        let mut to_toggle: Option<(usize, bool)> = None;
        let mut to_edit: Option<core_ctx::CtxRule> = None;

        for (pos, idx) in visible_indices.into_iter().enumerate() {
            let rule = &rules[idx];
            if pos > 0 {
                row_divider(ui, p);
            }
            let is_first = idx == 0;
            let is_last = idx == last;

            if rule.separator {
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(10.0)
                    .px(12.0)
                    .py(7.0)
                    .body(|ui| {
                        ui.row().w(Sizing::FILL).body(|ui| {
                            ui.separator();
                        });
                        pill_tag(ui, p, &t_pub("ctx_sep_badge"), TagTone::Neutral);
                        ui.row().w(Sizing::FILL).body(|ui| {
                            ui.separator();
                        });
                        ui.row().items_center().gap(2.0).body(|ui| {
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::ChevronUp,
                                &t_pub("ctx_up_short"),
                                false,
                                is_first && !master_disabled,
                            ) {
                                to_move = Some((idx, -1));
                            }
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::ChevronDown,
                                &t_pub("ctx_down_short"),
                                false,
                                is_last && !master_disabled,
                            ) {
                                to_move = Some((idx, 1));
                            }
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::Trash,
                                &t_pub("ctx_delete"),
                                true,
                                false,
                            ) {
                                to_del = Some(idx);
                            }
                        });
                    });
            } else {
                let cmd_line = format!("{} {}", rule.command, rule.args);
                let icon_spec = if !rule.icon.trim().is_empty() {
                    rule.icon.trim()
                } else {
                    rule.command.trim()
                };
                if !icon_spec.is_empty() && !state.ctx_mgr.rule_icons.contains_key(icon_spec) {
                    if state.ctx_mgr.rule_icons.len() >= 128 {
                        state.ctx_mgr.rule_icons.clear();
                    }
                    let mut tmp = std::collections::HashMap::new();
                    let extracted = crate::startup::extract_app_icon(icon_spec, &mut tmp);
                    state
                        .ctx_mgr
                        .rule_icons
                        .insert(icon_spec.to_string(), extracted);
                }
                let rule_icon = state.ctx_mgr.rule_icons.get(icon_spec);
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .gap(8.0)
                    .pl(3.0)
                    .pr(12.0)
                    .py(3.0)
                    .body(|ui| {
                        let mut info_row = ui
                            .row()
                            .w(Sizing::FILL)
                            .items_center()
                            .gap(10.0)
                            .px(9.0)
                            .py(7.0)
                            .rounded(R_ROW);
                        if !master_disabled {
                            info_row = info_row.row_interactive(p);
                        }
                        let info_resp = info_row.body_with_response(|ui| {
                            render_app_icon(
                                ui,
                                p,
                                rule_icon.and_then(|(b, _, _)| b.as_ref()),
                                rule_icon.is_some_and(|(_, l, _)| *l),
                                rule_icon.is_some_and(|(_, _, d)| *d),
                                AppIconStyle::outlined(p, IconName::Terminal, 26.0, 15.0),
                            );
                            ui.column().w(Sizing::FILL).gap(2.0).body(|ui| {
                                ui.row().items_center().gap(7.0).body(|ui| {
                                    ui.text(&rule.title)
                                        .text_size(FS_BODY)
                                        .font_medium()
                                        .text_color(p.text1)
                                        .truncate();
                                    pill_tag(ui, p, &scope_label(&rule.scope), TagTone::Neutral);
                                });
                                ui.text(cmd_line.trim())
                                    .mono()
                                    .text_size(FS_SUB)
                                    .text_color(p.text2)
                                    .truncate();
                            });
                        });
                        if !master_disabled && info_resp.clicked() {
                            to_edit = Some(rule.clone());
                        }

                        ui.row().items_center().gap(2.0).body(|ui| {
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::ChevronUp,
                                &t_pub("ctx_up_short"),
                                false,
                                is_first && !master_disabled,
                            ) {
                                to_move = Some((idx, -1));
                            }
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::ChevronDown,
                                &t_pub("ctx_down_short"),
                                false,
                                is_last && !master_disabled,
                            ) {
                                to_move = Some((idx, 1));
                            }
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::Trash,
                                &t_pub("ctx_delete"),
                                true,
                                false,
                            ) {
                                to_del = Some(idx);
                            }
                            ui.row().px(4.0).body(|ui| {
                                vertical_row_divider(ui, p);
                            });
                            let mut enabled = rule.enabled;
                            if ui.switch(&mut enabled, "").min_h(28.0).changed() {
                                to_toggle = Some((idx, enabled));
                            }
                        });
                    });
            }
        }

        if let Some(rule) = to_edit {
            let id = rule.id.clone();
            state.open_ctx_drawer(Some(id), rule);
        } else if let Some((idx, delta)) = to_move {
            let target = (idx as isize + delta) as usize;
            let mut next = rules.clone();
            let item = next.remove(idx);
            next.insert(target, item);
            if let Err(err) = crate::runtime::save_ctx_rules(&rules, &next) {
                state.toast(ToastKind::Error, err.message());
            }
        } else if let Some(idx) = to_del {
            let mut next = rules.clone();
            let removed = next.remove(idx);
            let msg = if removed.separator {
                t_pub("toast_sep_deleted")
            } else {
                t_args("toast_ctx_deleted", &[&removed.title])
            };
            if let Err(err) = crate::runtime::save_ctx_rules(&rules, &next) {
                state.toast(ToastKind::Error, err.message());
            } else {
                state.toast_undo(
                    msg,
                    UndoPayload::RestoreCtxRule {
                        index: idx,
                        rule: removed,
                    },
                );
            }
        } else if let Some((idx, enabled)) = to_toggle {
            let mut next = rules.clone();
            next[idx].enabled = enabled;
            if let Err(err) = crate::runtime::save_ctx_rules(&rules, &next) {
                state.toast(ToastKind::Error, err.message());
            }
        }
    });
}

fn toggle_enh_flag(
    state: &mut UiState,
    mut update: impl FnMut(&mut candykit_core::config::Config),
) {
    if let Err(err) = crate::edit_config(&mut update) {
        state.toast(ToastKind::Error, err);
    } else {
        crate::ctx::menu::sync("enh-toggle");
        crate::refresh_status();
    }
}

fn render_enhance_tab(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    cfg: &candykit_core::config::Config,
    master_disabled: bool,
) {
    if master_disabled {
        render_paused_banner(ui, p, state);
    } else {
        render_win11_classic_hint(ui, p, state);
    }

    // ---- Card 1: Files & Text (4 items) ------------------------------------
    section_label_first(ui, p, &t_pub("ctx_enh_sec_files"));
    l1_card(ui, p, |ui| {
        let mut copy_on = cfg.ctx_copy_enabled;
        if setting_switch_row(
            ui,
            p,
            &t_pub("settings_ctx_copy"),
            Some(&t_pub("ctx_copy_sub")),
            master_disabled,
            &mut copy_on,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx_copy_enabled = copy_on);
        }

        row_divider(ui, p);
        let mut copy_content = cfg.ctx_enh_copy_content;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_copy_content_title"),
            Some(&t_pub("ctx_enh_copy_content_sub")),
            master_disabled,
            &mut copy_content,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx_enh_copy_content = copy_content);
        }

        row_divider(ui, p);
        let mut file_hash = cfg.ctx_enh_file_hash;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_file_hash_title"),
            Some(&t_pub("ctx_enh_file_hash_sub")),
            master_disabled,
            &mut file_hash,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx_enh_file_hash = file_hash);
        }

        row_divider(ui, p);
        let mut perm_delete = cfg.ctx_enh_perm_delete;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_perm_delete_title"),
            Some(&t_pub("ctx_enh_perm_delete_sub")),
            master_disabled,
            &mut perm_delete,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx_enh_perm_delete = perm_delete);
        }

        row_divider(ui, p);
        let mut unblock = cfg.ctx_enh_unblock;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_unblock_title"),
            Some(&t_pub("ctx_enh_unblock_sub")),
            master_disabled,
            &mut unblock,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx_enh_unblock = unblock);
        }
    });

    // ---- Sub-card: Copy Path Format (dims when Copy Path is off) -----------
    let copy_sub_disabled = master_disabled || !cfg.ctx_copy_enabled;
    section_label(ui, p, &t_pub("ctx_enh_sec_copy_fmt"));
    l1_card(ui, p, |ui| {
        const QUOTE_KEYS: [&str; 3] = ["auto", "always", "none"];
        let quote_labels = [
            t_pub("ctx_quote_auto"),
            t_pub("ctx_quote_always"),
            t_pub("ctx_quote_none"),
        ];
        let quote_refs = [
            quote_labels[0].as_str(),
            quote_labels[1].as_str(),
            quote_labels[2].as_str(),
        ];
        let quote_idx = QUOTE_KEYS
            .iter()
            .position(|k| *k == cfg.ctx_copy_quote)
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            &t_pub("ctx_quote_label"),
            None,
            copy_sub_disabled,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    quote_idx,
                    &quote_refs,
                    Sizing::Fixed(W_CTRL_SM),
                    false,
                    None,
                ) && let Err(err) =
                    crate::edit_config(|c| c.ctx_copy_quote = QUOTE_KEYS[next].to_string())
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        row_divider(ui, p);
        const SEP_KEYS: [&str; 2] = ["newline", "space"];
        let sep_labels = [t_pub("ctx_sep_newline"), t_pub("ctx_sep_space")];
        let sep_refs = [sep_labels[0].as_str(), sep_labels[1].as_str()];
        let sep_idx = SEP_KEYS
            .iter()
            .position(|k| *k == cfg.ctx_copy_separator)
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            &t_pub("ctx_sep_label"),
            None,
            copy_sub_disabled,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    sep_idx,
                    &sep_refs,
                    Sizing::Fixed(W_CTRL_SM),
                    false,
                    None,
                ) && let Err(err) =
                    crate::edit_config(|c| c.ctx_copy_separator = SEP_KEYS[next].to_string())
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );
    });

    // ---- Card 2: Folders & Terminal (2 items) ------------------------------
    section_label(ui, p, &t_pub("ctx_enh_sec_terminal"));
    l1_card(ui, p, |ui| {
        let mut open_term = cfg.ctx_enh_open_terminal;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_open_terminal_title"),
            Some(&t_pub("ctx_enh_open_terminal_sub")),
            master_disabled,
            &mut open_term,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx_enh_open_terminal = open_term);
        }

        row_divider(ui, p);
        let mut open_admin = cfg.ctx_enh_open_admin_terminal;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_open_admin_terminal_title"),
            Some(&t_pub("ctx_enh_open_admin_terminal_sub")),
            master_disabled,
            &mut open_admin,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx_enh_open_admin_terminal = open_admin);
        }

        row_divider(ui, p);
        let mut copy_tree = cfg.ctx_enh_copy_tree;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_copy_tree_title"),
            Some(&t_pub("ctx_enh_copy_tree_sub")),
            master_disabled,
            &mut copy_tree,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx_enh_copy_tree = copy_tree);
        }
    });

    // ---- Sub-card: Copy Directory Tree Options (dims when Copy Tree is off) -
    let tree_sub_disabled = master_disabled || !cfg.ctx_enh_copy_tree;
    section_label(ui, p, &t_pub("ctx_enh_sec_tree_opts"));
    l1_card(ui, p, |ui| {
        let scope_labels = [t_pub("ctx_tree_scope_all"), t_pub("ctx_tree_scope_dirs")];
        let scope_refs = [scope_labels[0].as_str(), scope_labels[1].as_str()];
        let scope_idx = usize::from(cfg.ctx_enh_tree_dirs_only);
        setting_row(
            ui,
            p,
            &t_pub("ctx_tree_scope_label"),
            None,
            tree_sub_disabled,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    scope_idx,
                    &scope_refs,
                    Sizing::Fixed(W_CTRL_SM),
                    false,
                    None,
                ) && let Err(err) = crate::edit_config(|c| c.ctx_enh_tree_dirs_only = next == 1)
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        row_divider(ui, p);
        const DEPTH_VALS: [i32; 5] = [2, 3, 4, 6, 0];
        let depth_labels = [
            t_args("ctx_tree_depth_n", &["2"]),
            t_args("ctx_tree_depth_n", &["3"]),
            t_args("ctx_tree_depth_n", &["4"]),
            t_args("ctx_tree_depth_n", &["6"]),
            t_pub("ctx_tree_depth_unlimited"),
        ];
        let depth_refs = [
            depth_labels[0].as_str(),
            depth_labels[1].as_str(),
            depth_labels[2].as_str(),
            depth_labels[3].as_str(),
            depth_labels[4].as_str(),
        ];
        let depth_idx = DEPTH_VALS
            .iter()
            .position(|&v| v == cfg.ctx_enh_tree_max_depth)
            .unwrap_or(2);
        setting_row(
            ui,
            p,
            &t_pub("ctx_tree_depth_label"),
            None,
            tree_sub_disabled,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    depth_idx,
                    &depth_refs,
                    Sizing::Fixed(W_CTRL_SM),
                    false,
                    None,
                ) && let Err(err) =
                    crate::edit_config(|c| c.ctx_enh_tree_max_depth = DEPTH_VALS[next])
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        row_divider(ui, p);
        let mut ignore_noise = cfg.ctx_enh_tree_ignore_noise;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_tree_ignore_noise_label"),
            Some(&t_pub("ctx_tree_ignore_noise_sub")),
            tree_sub_disabled,
            &mut ignore_noise,
            None,
        ) && let Err(err) = crate::edit_config(|c| c.ctx_enh_tree_ignore_noise = ignore_noise)
        {
            state.toast(ToastKind::Error, err);
        }
    });

    // ---- Card 3: System & Permissions (3 items) ----------------------------
    section_label(ui, p, &t_pub("ctx_enh_sec_system"));
    l1_card(ui, p, |ui| {
        let mut take_own = cfg.ctx_enh_take_ownership;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_take_ownership_title"),
            Some(&t_pub("ctx_enh_take_ownership_sub")),
            master_disabled,
            &mut take_own,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx_enh_take_ownership = take_own);
        }

        row_divider(ui, p);
        let mut toggle_hid = cfg.ctx_enh_toggle_hidden;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_toggle_hidden_title"),
            Some(&t_pub("ctx_enh_toggle_hidden_sub")),
            master_disabled,
            &mut toggle_hid,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx_enh_toggle_hidden = toggle_hid);
        }

        row_divider(ui, p);
        let mut reg_dll = cfg.ctx_enh_reg_dll;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_reg_dll_title"),
            Some(&t_pub("ctx_enh_reg_dll_sub")),
            master_disabled,
            &mut reg_dll,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx_enh_reg_dll = reg_dll);
        }
    });
}

fn render_options_tab(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    cfg: &candykit_core::config::Config,
    master_disabled: bool,
) {
    // ---- Card 1: CandyKit Context Menu -------------------------------------
    section_label_first(ui, p, &t_pub("ctx_opt_candy_section"));
    l1_card(ui, p, |ui| {
        let mut enabled = cfg.ctx_menu_enabled;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_opt_enable_custom"),
            Some(&t_pub("ctx_opt_enable_custom_sub")),
            false,
            &mut enabled,
            None,
        ) {
            if let Err(err) = crate::edit_config(|c| c.ctx_menu_enabled = enabled) {
                state.toast(ToastKind::Error, err);
            } else {
                crate::ctx::menu::sync("master-toggle");
                crate::refresh_status();
            }
        }

        row_divider(ui, p);
        let mut grouped = cfg.ctx_menu_grouped;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_submenu_label"),
            Some(&t_pub("ctx_submenu_sub")),
            master_disabled,
            &mut grouped,
            None,
        ) {
            if let Err(err) = crate::edit_config(|c| c.ctx_menu_grouped = grouped) {
                state.toast(ToastKind::Error, err);
            } else {
                crate::ctx::menu::sync("grouped");
            }
        }

        row_divider(ui, p);
        setting_row(
            ui,
            p,
            &t_pub("ctx_opt_rewrite_title"),
            Some(&t_pub("ctx_opt_rewrite_sub")),
            master_disabled,
            |ui| {
                if ui.button(t_pub("ctx_opt_rewrite_btn")).small().clicked() {
                    crate::ctx::menu::sync("repair");
                    if crate::ctx::menu::registration_healthy() {
                        state.toast(ToastKind::Success, t_pub("toast_ctx_repaired"));
                    } else {
                        state.toast(ToastKind::Error, t_pub("ctx_save_sync_failed"));
                    }
                }
            },
        );
    });

    // ---- Card 2: System Context Menu Settings ------------------------------
    section_label(ui, p, &t_pub("ctx_opt_sys_section"));
    l1_card(ui, p, |ui| {
        if crate::system::is_windows_11() {
            let classic_state = crate::ctx::menu::classic_state();
            let mut classic_on = matches!(
                classic_state,
                crate::ctx::menu::ClassicState::ByUs | crate::ctx::menu::ClassicState::ByOther
            );
            let busy = crate::ctx::classic_busy();
            let sub = if busy {
                t_pub("ctx_classic_busy")
            } else {
                t_pub("ctx_win11_sub")
            };
            if setting_switch_row(
                ui,
                p,
                &t_pub("ctx_win11_switch"),
                Some(&sub),
                busy,
                &mut classic_on,
                Some(&t_pub("tip_ctx_win11")),
            ) {
                state.open_confirm(ConfirmModal::Win11ClassicToggle(classic_on));
            }
            row_divider(ui, p);
        }

        setting_row(
            ui,
            p,
            &t_pub("ctx_opt_restart_explorer"),
            Some(&t_pub("ctx_opt_restart_explorer_sub")),
            false,
            |ui| {
                if ui
                    .button(t_pub("ctxm_refresh_now"))
                    .small()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    spawn_explorer_refresh(state);
                }
            },
        );
    });
}

/// Renders the Context-Menu Rule Editor right-side `cpui::Sheet`.
pub fn render_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    // Handle async FileDialog results for program, icon, and working dir
    if let Some([path]) = ui.file_dialog_result("ctx_browse_program")
        && let Some(drawer) = state.ctx_drawer.as_mut()
    {
        let s = path.to_string_lossy().to_string();
        drawer.draft.command = s.clone();
        if drawer.draft.title.trim().is_empty()
            && let Some(stem) = path.file_stem()
        {
            drawer.draft.title = t_args("ctx_default_rule_title", &[&stem.to_string_lossy()]);
        }
        drawer.error = None;
    }
    if let Some([path]) = ui.file_dialog_result("ctx_browse_icon")
        && let Some(drawer) = state.ctx_drawer.as_mut()
    {
        drawer.draft.icon = path.to_string_lossy().to_string();
    }
    if let Some([path]) = ui.file_dialog_result("ctx_browse_workdir")
        && let Some(drawer) = state.ctx_drawer.as_mut()
    {
        drawer.draft.working_dir = path.to_string_lossy().to_string();
    }

    if ui.dialog_dismissed("ctx_drawer") && state.ctx_drawer.as_ref().is_some_and(|d| !d.closing) {
        if state.ctx_drawer.as_ref().is_some_and(CtxDrawer::is_dirty) {
            ui.open_dialog("ctx_drawer");
            state.open_confirm(ConfirmModal::DiscardCtxDrawer);
        } else if let Some(d) = state.ctx_drawer.as_mut() {
            d.closing = true;
        }
    }
    if state.ctx_drawer.is_none() {
        return;
    }

    let mut request_close = false;
    let mut force_close = false;
    let mut save_now = false;
    let mut pending_dialog: Option<u8> = None;
    let mut drawn = false;

    let sheet_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);
    ui.with_theme_body(sheet_th, |ui| {
        ui.sheet("ctx_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                drawn = true;
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        let Some(drawer) = state.ctx_drawer.as_mut() else {
                            return;
                        };

                        // Header
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .pb(10.0)
                            .body(|ui| {
                                let title = if drawer.editing_id.is_some() {
                                    t_pub("ctx_form_saved_title")
                                } else {
                                    t_pub("ctx_form_new_title")
                                };
                                ui.text(title)
                                    .text_size(FS_MODAL)
                                    .font_semibold()
                                    .text_color(p.text1);
                                if ghost_icon_btn(
                                    ui,
                                    p,
                                    IconName::Close,
                                    &t_pub("btn_close"),
                                    true,
                                    false,
                                ) {
                                    request_close = true;
                                }
                            });

                        ui.separator();

                        let scope_labels: Vec<String> =
                            SCOPES.iter().map(|(_, lk)| t_pub(lk)).collect();
                        let scope_refs: Vec<&str> =
                            scope_labels.iter().map(String::as_str).collect();
                        const SEL_MODES: [core_ctx::SelectionMode; 3] = [
                            core_ctx::SelectionMode::Single,
                            core_ctx::SelectionMode::Each,
                            core_ctx::SelectionMode::Together,
                        ];
                        let sel_labels = [
                            t_pub("ctx_selection_single"),
                            t_pub("ctx_selection_each"),
                            t_pub("ctx_selection_together"),
                        ];
                        let sel_refs = [
                            sel_labels[0].as_str(),
                            sel_labels[1].as_str(),
                            sel_labels[2].as_str(),
                        ];

                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .py(12.0)
                            .pr(10.0)
                            .gap(12.0)
                            .body(|ui| {
                                // ---- Basic Config Card -------------------------
                                sheet_card(ui, p, &t_pub("ctx_form_title"), |ui| {
                                    ui.column().w_fill().gap(4.0).body(|ui| {
                                        ui.text(t_pub("ctx_field_title"))
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text2);
                                        if ui
                                            .text_input(&mut drawer.draft.title)
                                            .small()
                                            .w_fill()
                                            .max_length(64)
                                            .placeholder(t_pub("ctx_title_placeholder"))
                                            .changed()
                                        {
                                            drawer.error = None;
                                        }
                                    });

                                    ui.column().w_fill().gap(4.0).body(|ui| {
                                        ui.text(t_pub("ctx_field_program"))
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text2);
                                        ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                            if ui
                                                .text_input(&mut drawer.draft.command)
                                                .small()
                                                .mono()
                                                .w(Sizing::FILL)
                                                .max_length(512)
                                                .placeholder(t_pub("ctx_program_placeholder"))
                                                .changed()
                                            {
                                                drawer.error = None;
                                            }
                                            let browse_prog_tip = t_pub("ctx_browse_title");
                                            if ui
                                                .button(&browse_prog_tip)
                                                .outline()
                                                .small()
                                                .icon(IconName::Folder)
                                                .icon_only()
                                                .tooltip(&browse_prog_tip)
                                                .clicked()
                                            {
                                                pending_dialog = Some(1);
                                            }
                                        });
                                    });

                                    ui.grid_cols(2).w_fill().gap(8.0).body(|ui| {
                                        ui.column().w_fill().gap(4.0).body(|ui| {
                                            ui.text(t_pub("ctx_field_args"))
                                                .text_size(FS_SUB)
                                                .font_medium()
                                                .text_color(p.text2);
                                            if ui
                                                .text_input(&mut drawer.draft.args)
                                                .small()
                                                .mono()
                                                .w_fill()
                                                .max_length(512)
                                                .placeholder(t_pub("ctx_cue_args"))
                                                .tooltip(t_pub("tip_ctx_f_args"))
                                                .changed()
                                            {
                                                drawer.error = None;
                                            }
                                        });
                                        ui.column().w_fill().gap(4.0).body(|ui| {
                                            ui.text(t_pub("ctx_field_scope"))
                                                .text_size(FS_SUB)
                                                .font_medium()
                                                .text_color(p.text2);
                                            let scope_idx = SCOPES
                                                .iter()
                                                .position(|(k, _)| *k == drawer.draft.scope)
                                                .unwrap_or(0);
                                            if let Some(next) = select_index(
                                                ui,
                                                scope_idx,
                                                &scope_refs,
                                                Sizing::FILL,
                                                false,
                                                None,
                                            ) {
                                                drawer.draft.scope = SCOPES[next].0.to_string();
                                            }
                                        });
                                    });
                                });

                                // ---- Command Preview Box -----------------------
                                let preview = wrap_win_path(
                                    &t_args(
                                        "ctx_live_preview_line",
                                        &[&crate::ctx::preview_command(&drawer.draft)],
                                    ),
                                    40,
                                );
                                render_mono_path_box(ui, p, &preview, R_SHEET_CARD);

                                // ---- Collapsible Advanced Options --------------
                                ui.collapsible(t_pub("ctx_adv_summary"))
                                    .open(&mut drawer.advanced_open)
                                    .children(|ui| {
                                        sheet_card(ui, p, "", |ui| {
                                            ui.grid_cols(2).w_fill().gap(8.0).body(|ui| {
                                                ui.column().w_fill().gap(4.0).body(|ui| {
                                                    ui.text(t_pub("ctx_field_match"))
                                                        .text_size(FS_SUB)
                                                        .font_medium()
                                                        .text_color(p.text2);
                                                    if ui
                                                        .text_input(&mut drawer.match_text)
                                                        .small()
                                                        .mono()
                                                        .w_fill()
                                                        .max_length(256)
                                                        .placeholder(t_pub("ctx_cue_match"))
                                                        .tooltip(t_pub("tip_ctx_f_match"))
                                                        .changed()
                                                    {
                                                        drawer.match_text.retain(|c| {
                                                            c.is_ascii_alphanumeric()
                                                                || matches!(
                                                                    c,
                                                                    '*' | '.'
                                                                        | ';'
                                                                        | ','
                                                                        | '_'
                                                                        | '-'
                                                                        | ' '
                                                                )
                                                        });
                                                        drawer.error = None;
                                                    }
                                                });
                                                ui.column().w_fill().gap(4.0).body(|ui| {
                                                    ui.text(t_pub("ctx_selection_mode"))
                                                        .text_size(FS_SUB)
                                                        .font_medium()
                                                        .text_color(p.text2);
                                                    let sel_idx = SEL_MODES
                                                        .iter()
                                                        .position(|m| {
                                                            *m == drawer.draft.selection_mode
                                                        })
                                                        .unwrap_or(0);
                                                    if let Some(next) = select_index(
                                                        ui,
                                                        sel_idx,
                                                        &sel_refs,
                                                        Sizing::FILL,
                                                        false,
                                                        Some(&t_pub("tip_ctx_selection")),
                                                    ) {
                                                        drawer.draft.selection_mode =
                                                            SEL_MODES[next];
                                                    }
                                                });
                                            });

                                            let batch_args_missing = drawer.draft.selection_mode
                                                == core_ctx::SelectionMode::Together
                                                && drawer.draft.scope != core_ctx::SCOPE_BACKGROUND
                                                && core_ctx::rule_selection_args(
                                                    &drawer.draft,
                                                    &["a".into()],
                                                )
                                                .is_none();
                                            if batch_args_missing {
                                                let hc = crate::theme::contrast::active();
                                                let (warn_bg, warn_border) = if hc {
                                                    (p.l0, p.primary)
                                                } else if p.dark {
                                                    (
                                                        p.l1.mix(p.warning, 0.14),
                                                        p.l1.mix(p.warning, 0.34),
                                                    )
                                                } else {
                                                    (
                                                        p.warning_bg,
                                                        p.warning_bg.mix(p.warning, 0.24),
                                                    )
                                                };
                                                ui.row()
                                                    .w_fill()
                                                    .justify_between()
                                                    .items_center()
                                                    .gap(8.0)
                                                    .bg(warn_bg)
                                                    .border(1.0, warn_border)
                                                    .rounded(R_ROW)
                                                    .px(10.0)
                                                    .py(6.0)
                                                    .body(|ui| {
                                                        ui.text(t_pub("ctx_together_args_hint"))
                                                            .text_size(FS_SUB)
                                                            .text_color(p.warning);
                                                        if ui
                                                            .button(t_pub("ctx_use_batch_args"))
                                                            .small()
                                                            .clicked()
                                                        {
                                                            let replaced = if drawer
                                                                .draft
                                                                .args
                                                                .contains("\"%1\"")
                                                            {
                                                                drawer
                                                                    .draft
                                                                    .args
                                                                    .replace("\"%1\"", "%*")
                                                            } else if drawer
                                                                .draft
                                                                .args
                                                                .contains("%1")
                                                            {
                                                                drawer
                                                                    .draft
                                                                    .args
                                                                    .replace("%1", "%*")
                                                            } else {
                                                                "%*".to_string()
                                                            };
                                                            let mut probe = drawer.draft.clone();
                                                            probe.args = replaced.clone();
                                                            drawer.draft.args =
                                                                if core_ctx::rule_selection_args(
                                                                    &probe,
                                                                    &["a".into()],
                                                                )
                                                                .is_some()
                                                                {
                                                                    replaced
                                                                } else {
                                                                    "%*".to_string()
                                                                };
                                                            drawer.error = None;
                                                        }
                                                    });
                                            }

                                            ui.column().w_fill().gap(4.0).body(|ui| {
                                                ui.text(t_pub("ctx_field_icon"))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                ui.row().w_fill().items_center().gap(6.0).body(
                                                    |ui| {
                                                        ui.text_input(&mut drawer.draft.icon)
                                                            .small()
                                                            .mono()
                                                            .w(Sizing::FILL)
                                                            .max_length(512)
                                                            .placeholder(t_pub(
                                                                "ctx_icon_placeholder",
                                                            ));
                                                        let browse_icon_tip =
                                                            t_pub("ctx_browse_icon_title");
                                                        if ui
                                                            .button(&browse_icon_tip)
                                                            .outline()
                                                            .small()
                                                            .icon(IconName::Folder)
                                                            .icon_only()
                                                            .tooltip(&browse_icon_tip)
                                                            .clicked()
                                                        {
                                                            pending_dialog = Some(2);
                                                        }
                                                    },
                                                );
                                            });

                                            ui.column().w_fill().gap(4.0).body(|ui| {
                                                ui.text(t_pub("ctx_working_dir"))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                ui.row().w_fill().items_center().gap(6.0).body(
                                                    |ui| {
                                                        ui.text_input(
                                                            &mut drawer.draft.working_dir,
                                                        )
                                                        .small()
                                                        .mono()
                                                        .w(Sizing::FILL)
                                                        .max_length(512)
                                                        .placeholder(t_pub(
                                                            "ctx_workdir_placeholder",
                                                        ));
                                                        let browse_work_tip =
                                                            t_pub("ctx_browse_work_title");
                                                        if ui
                                                            .button(&browse_work_tip)
                                                            .outline()
                                                            .small()
                                                            .icon(IconName::Folder)
                                                            .icon_only()
                                                            .tooltip(&browse_work_tip)
                                                            .clicked()
                                                        {
                                                            pending_dialog = Some(3);
                                                        }
                                                    },
                                                );
                                            });

                                            ui.row()
                                                .w_fill()
                                                .justify_between()
                                                .items_center()
                                                .body(|ui| {
                                                    ui.text(t_pub("ctx_console_label"))
                                                        .text_size(FS_CTRL)
                                                        .font_medium()
                                                        .text_color(p.text1);
                                                    ui.switch(&mut drawer.draft.hidden_console, "")
                                                        .min_h(28.0)
                                                        .tooltip(t_pub("tip_ctx_f_console"));
                                                });
                                        });
                                    });
                            });

                        // Validation error docked ABOVE the fixed footer!
                        if let Some(err) = &drawer.error {
                            ui.column().w_fill().pt(4.0).pb(10.0).body(|ui| {
                                ui.alert(err).danger();
                            });
                        }

                        ui.separator();

                        ui.row()
                            .w_fill()
                            .justify_end()
                            .items_center()
                            .gap(8.0)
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
                                if ui.button(t_pub("common_save")).primary().small().clicked() {
                                    save_now = true;
                                }
                            });
                    });
                });
            });
    });

    if let Some(kind) = pending_dialog {
        crate::ui::prepare_file_dialog(ui, state);
        match kind {
            1 => {
                let dlg = FileDialog::open_file()
                    .title(t_pub("ctx_browse_title"))
                    .filter(
                        t_pub("ctx_filter_programs"),
                        &["exe", "bat", "cmd", "py", "pyw"],
                    );
                ui.show_file_dialog("ctx_browse_program", dlg);
            }
            2 => {
                let dlg = FileDialog::open_file()
                    .title(t_pub("ctx_browse_icon_title"))
                    .filter(t_pub("ctx_filter_icons"), &["ico", "exe", "dll"]);
                ui.show_file_dialog("ctx_browse_icon", dlg);
            }
            _ => {
                let dlg = FileDialog::open_folder().title(t_pub("ctx_browse_work_title"));
                ui.show_file_dialog("ctx_browse_workdir", dlg);
            }
        }
    }

    if save_now && let Some(drawer) = state.ctx_drawer.as_mut() {
        let mut rule = drawer.draft.clone();
        rule.title = rule.title.trim().to_string();
        rule.command = rule.command.trim().to_string();
        rule.args = rule.args.trim().to_string();
        rule.icon = rule.icon.trim().to_string();
        rule.working_dir = rule.working_dir.trim().to_string();
        rule.patterns = core_ctx::patterns_from_text(&drawer.match_text);

        let err = if rule.title.is_empty() {
            Some(t_pub("ctx_issue_title"))
        } else if rule.command.is_empty() {
            Some(t_pub("ctx_issue_program"))
        } else if rule.selection_mode == core_ctx::SelectionMode::Together
            && !rule.args.split_whitespace().any(|tok| tok == "%*")
        {
            Some(t_pub("ctx_issue_args"))
        } else if !drawer.match_text.trim().is_empty() && rule.patterns.is_empty() {
            Some(t_pub("ctx_issue_pattern"))
        } else {
            None
        };

        if let Some(msg) = err {
            drawer.error = Some(msg);
        } else {
            let base = crate::runtime::lock(&crate::ctx::exec::CTX_RULES).clone();
            let mut proposed = base.clone();
            if let Some(id) = &drawer.editing_id {
                if let Some(slot) = proposed.iter_mut().find(|r| &r.id == id) {
                    *slot = rule;
                } else {
                    proposed.push(rule);
                }
            } else {
                if proposed.len() >= core_ctx::MAX_CTX_RULES {
                    drawer.error = Some(t_args(
                        "ctx_issue_limit",
                        &[&core_ctx::MAX_CTX_RULES.to_string()],
                    ));
                    return;
                }
                proposed.push(rule);
            }
            match crate::runtime::save_ctx_rules(&base, &proposed) {
                Ok(()) => {
                    force_close = true;
                }
                Err(save_err) => {
                    if save_err.saved() {
                        state.toast(ToastKind::Warning, save_err.message());
                        force_close = true;
                    } else {
                        drawer.error = Some(save_err.message().to_string());
                    }
                }
            }
        }
    }

    if force_close {
        if let Some(d) = state.ctx_drawer.as_mut() {
            d.closing = true;
        }
        ui.close_dialog("ctx_drawer");
    } else if request_close {
        if state.ctx_drawer.as_ref().is_some_and(CtxDrawer::is_dirty) {
            state.open_confirm(ConfirmModal::DiscardCtxDrawer);
        } else {
            if let Some(d) = state.ctx_drawer.as_mut() {
                d.closing = true;
            }
            ui.close_dialog("ctx_drawer");
        }
    } else if state.ctx_drawer.as_ref().is_some_and(|d| d.closing) && !drawn {
        state.ctx_drawer = None;
    }
}

// ============================================================================
// Context Menu Manager (`菜单管理`) Tab + 404px Right Detail Sheet
// ============================================================================

fn scene_label(scene: SceneFilter) -> String {
    t_pub(scene.label_key())
}

fn kind_badge(kind: EntryKind) -> (String, TagTone) {
    match kind {
        EntryKind::Modern => (t_pub("ctxm_kind_modern"), TagTone::Primary),
        EntryKind::Classic => (t_pub("ctxm_kind_classic"), TagTone::Neutral),
        EntryKind::ShellEx => (t_pub("ctxm_kind_shellex"), TagTone::Neutral),
        EntryKind::SendTo => (t_pub("ctxm_kind_sendto"), TagTone::Neutral),
        EntryKind::ShellNew => (t_pub("ctxm_kind_shellnew"), TagTone::Neutral),
    }
}

fn effective_entry_state(
    entry: &ManagedEntry,
    pending: &[PendingHklmPatch],
) -> (DisplayMode, String, bool) {
    if let Some(patch) = pending.iter().find(|p| p.id == entry.id) {
        (patch.mode, patch.title.clone(), true)
    } else {
        (entry.mode, entry.title.clone(), false)
    }
}

fn count_modified_entries(state: &UiState) -> usize {
    let mut ids = std::collections::HashSet::new();
    for id in state.ctx_mgr.modified_originals.keys() {
        ids.insert(id.as_str());
    }
    for patch in &state.ctx_mgr.pending_hklm {
        ids.insert(patch.id.as_str());
    }
    ids.len()
}

fn spawn_explorer_refresh(state: &mut UiState) {
    state.ctx_mgr.needs_explorer_refresh = false;
    state.toast(ToastKind::Info, t_pub("ctx_explorer_restarted"));
    let _ = std::thread::Builder::new()
        .name("ctx-explorer-refresh".into())
        .spawn(|| {
            let _ = crate::ctx::menu::restart_explorer();
        });
}

fn apply_or_queue_entry(
    state: &mut UiState,
    id: &str,
    next_mode: DisplayMode,
    next_title: Option<String>,
) {
    let Some(entry) = state.ctx_mgr.find_entry(id).cloned() else {
        return;
    };
    let target_title = next_title.unwrap_or_else(|| {
        state
            .ctx_mgr
            .pending_hklm
            .iter()
            .find(|p| p.id == entry.id)
            .map(|p| p.title.clone())
            .unwrap_or_else(|| entry.title.clone())
    });

    if entry.is_hklm {
        if next_mode == entry.mode && target_title == entry.title {
            state.ctx_mgr.pending_hklm.retain(|p| p.id != entry.id);
        } else if let Some(slot) = state
            .ctx_mgr
            .pending_hklm
            .iter_mut()
            .find(|p| p.id == entry.id)
        {
            slot.mode = next_mode;
            slot.title = target_title;
        } else {
            state.ctx_mgr.pending_hklm.push(PendingHklmPatch {
                id: entry.id.clone(),
                subkey_rel: entry.subkey_rel.clone(),
                mode: next_mode,
                title: target_title,
                default_title: entry.default_title.clone(),
                is_shell_new: entry.kind == EntryKind::ShellNew,
            });
        }
        return;
    }

    match crate::ctx::manager::apply_hkcu(&entry, next_mode, &target_title) {
        Ok(need_refresh) => {
            let orig = state
                .ctx_mgr
                .modified_originals
                .entry(entry.id.clone())
                .or_insert_with(|| (entry.mode, entry.title.clone()))
                .clone();
            if next_mode == orig.0 && target_title == orig.1 {
                state.ctx_mgr.modified_originals.remove(&entry.id);
            }
            if let Some(slot) = state.ctx_mgr.items.iter_mut().find(|e| e.id == entry.id) {
                slot.mode = next_mode;
                slot.title = target_title.clone();
            }
            if let Some(slot) = state
                .ctx_mgr
                .ext_items
                .iter_mut()
                .find(|e| e.id == entry.id)
            {
                slot.mode = next_mode;
                slot.title = target_title;
            }
            if need_refresh {
                state.ctx_mgr.needs_explorer_refresh = true;
            }
        }
        Err(err) => {
            state.toast(ToastKind::Error, err);
        }
    }
}

pub fn restore_all_managed(state: &mut UiState) {
    let mut restored = 0usize;
    let queued_only = state
        .ctx_mgr
        .pending_hklm
        .iter()
        .filter(|p| !state.ctx_mgr.modified_originals.contains_key(&p.id))
        .count();
    state.ctx_mgr.pending_hklm.clear();
    restored += queued_only;

    let orig_snapshot: Vec<_> = state
        .ctx_mgr
        .modified_originals
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut need_refresh = false;
    for (id, (orig_mode, orig_title)) in orig_snapshot {
        let Some(entry) = state.ctx_mgr.find_entry(&id).cloned() else {
            state.ctx_mgr.modified_originals.remove(&id);
            continue;
        };
        if entry.mode == orig_mode && entry.title == orig_title {
            state.ctx_mgr.modified_originals.remove(&id);
            continue;
        }
        if entry.is_hklm {
            // Keep `id` in `modified_originals` until UAC elevation actually
            // succeeds; `poll_ctx_mgr_op` removes it when patch == original.
            state.ctx_mgr.pending_hklm.push(PendingHklmPatch {
                id: entry.id.clone(),
                subkey_rel: entry.subkey_rel.clone(),
                mode: orig_mode,
                title: orig_title,
                default_title: entry.default_title.clone(),
                is_shell_new: entry.kind == EntryKind::ShellNew,
            });
        } else if let Ok(r) = crate::ctx::manager::apply_hkcu(&entry, orig_mode, &orig_title) {
            state.ctx_mgr.modified_originals.remove(&id);
            restored += 1;
            need_refresh |= r;
        }
    }
    if need_refresh {
        state.ctx_mgr.needs_explorer_refresh = true;
    }
    start_async_scan(state, false);
    if restored > 0 {
        state.toast(
            ToastKind::Success,
            t_args("ctxm_restored_toast", &[&restored.to_string()]),
        );
    }
    if !state.ctx_mgr.pending_hklm.is_empty() {
        state.open_confirm(ConfirmModal::ApplyPendingHklm);
    }
}

fn fallback_entry_icon(kind: EntryKind) -> IconName {
    match kind {
        EntryKind::Modern => IconName::Zap,
        EntryKind::Classic => IconName::Terminal,
        EntryKind::ShellEx => IconName::Settings,
        EntryKind::ShellNew => IconName::Plus,
        EntryKind::SendTo => IconName::ArrowRight,
    }
}

fn render_entry_icon_well(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    entry: &ManagedEntry,
    box_px: f32,
    glyph_px: f32,
) {
    render_app_icon(
        ui,
        p,
        entry.icon.as_ref(),
        entry.icon_light_glyph,
        entry.icon_dark_glyph,
        AppIconStyle::outlined(p, fallback_entry_icon(entry.kind), box_px, glyph_px),
    );
}

fn render_explorer_refresh_banner(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let show_exp = state.ctx_mgr.needs_explorer_refresh;
    let exp_t = ui.animate_with(
        "ctxm_explorer_banner_t",
        if show_exp { 1.0 } else { 0.0 },
        crate::ui::decel(if show_exp { 0.16 } else { 0.12 }, state.reduced_motion),
    );
    if exp_t > 0.01 {
        let x = ((exp_t - 0.55) / 0.45).clamp(0.0, 1.0);
        let reveal = x * x * (3.0 - 2.0 * x);
        let hc = crate::theme::contrast::active();
        let (bg, border, fg) = if hc {
            (p.l0, p.primary, p.text1)
        } else if p.dark {
            (
                p.l1.mix(p.primary, 0.16),
                p.l1.mix(p.primary, 0.36),
                p.on_primary_container,
            )
        } else {
            (
                p.primary_container,
                p.primary_container.mix(p.primary, 0.24),
                p.on_primary_container,
            )
        };
        let mut wrap = ui.column().w_fill().mb(10.0 * exp_t).opacity(reveal);
        if exp_t < 0.999 {
            wrap = wrap.h(44.0 * exp_t).overflow_hidden();
        }
        wrap.body(|ui| {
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
                .body(|ui| {
                    ui.text(t_pub("ctxm_explorer_banner"))
                        .w(Sizing::FILL)
                        .text_size(FS_SUB)
                        .text_color(fg);
                    ui.row().items_center().gap(6.0).body(|ui| {
                        if ui
                            .button(t_pub("ctxm_refresh_now"))
                            .outline()
                            .small()
                            .clicked()
                            && show_exp
                        {
                            spawn_explorer_refresh(state);
                        }
                        if ghost_icon_btn(ui, p, IconName::Close, &t_pub("btn_close"), false, false)
                        {
                            state.ctx_mgr.needs_explorer_refresh = false;
                        }
                    });
                });
        });
    }
}

fn render_manage_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.ctx_mgr.loaded && !state.ctx_mgr.scanning {
        start_async_scan(state, false);
    }

    // ---- Explorer Refresh Notice Banner ------------------------------------
    render_explorer_refresh_banner(ui, p, state);

    // ---- Compact Single-Row Filter Bar -------------------------------------
    // ShellNew and SendTo each have their own dedicated tab; omit them from Manage's scene picker.
    if matches!(
        state.ctx_mgr.scene,
        SceneFilter::ShellNew | SceneFilter::SendTo
    ) {
        state.ctx_mgr.scene = SceneFilter::All;
    }
    let manage_scenes: Vec<SceneFilter> = SceneFilter::ALL
        .iter()
        .copied()
        .filter(|&s| !matches!(s, SceneFilter::ShellNew | SceneFilter::SendTo))
        .collect();
    let scene_labels: Vec<String> = manage_scenes.iter().map(|&s| scene_label(s)).collect();
    let scene_refs: Vec<&str> = scene_labels.iter().map(String::as_str).collect();
    let scene_idx = manage_scenes
        .iter()
        .position(|&s| s == state.ctx_mgr.scene)
        .unwrap_or(0);

    let is_win11 = crate::system::is_windows_11();
    let view_filters: Vec<CtxViewFilter> = if is_win11 {
        vec![
            CtxViewFilter::All,
            CtxViewFilter::ThirdParty,
            CtxViewFilter::Modern,
            CtxViewFilter::Disabled,
            CtxViewFilter::Broken,
        ]
    } else {
        vec![
            CtxViewFilter::All,
            CtxViewFilter::ThirdParty,
            CtxViewFilter::Disabled,
            CtxViewFilter::Broken,
        ]
    };
    let filter_labels: Vec<String> = view_filters
        .iter()
        .map(|f| match f {
            CtxViewFilter::All => t_pub("ctxm_filter_all"),
            CtxViewFilter::ThirdParty => t_pub("ctxm_filter_third_party"),
            CtxViewFilter::Modern => t_pub("ctxm_filter_modern"),
            CtxViewFilter::Disabled => t_pub("ctxm_filter_disabled"),
            CtxViewFilter::Broken => t_pub("ctxm_filter_broken"),
        })
        .collect();

    let is_by_ext = state.ctx_mgr.scene == SceneFilter::ByExtension;
    let source_items = if is_by_ext {
        &state.ctx_mgr.ext_items
    } else {
        &state.ctx_mgr.items
    };
    let q_lower = state.ctx_mgr.query.trim().to_lowercase();
    let scoped_indices: Vec<usize> = source_items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            // ShellNew and SendTo each have their own dedicated tab.
            if matches!(item.kind, EntryKind::ShellNew | EntryKind::SendTo) {
                return false;
            }
            if !is_by_ext
                && state.ctx_mgr.scene != SceneFilter::All
                && !item.scenes.contains(&state.ctx_mgr.scene)
            {
                return false;
            }
            let (_eff_mode, eff_title, _) =
                effective_entry_state(item, &state.ctx_mgr.pending_hklm);
            if !q_lower.is_empty() {
                let hit = eff_title.to_lowercase().contains(&q_lower)
                    || item.raw_key.to_lowercase().contains(&q_lower)
                    || item.publisher.to_lowercase().contains(&q_lower)
                    || item.pkg_family.to_lowercase().contains(&q_lower)
                    || item.target_path.to_lowercase().contains(&q_lower)
                    || item.reg_path.to_lowercase().contains(&q_lower);
                if !hit {
                    return false;
                }
            }
            true
        })
        .map(|(i, _)| i)
        .collect();

    let mut third_cnt = 0usize;
    let mut modern_cnt = 0usize;
    let mut disabled_cnt = 0usize;
    let mut broken_cnt = 0usize;
    for &i in &scoped_indices {
        let item = &source_items[i];
        let (eff_mode, _, _) = effective_entry_state(item, &state.ctx_mgr.pending_hklm);
        if !item.is_builtin {
            third_cnt += 1;
        }
        if item.kind == EntryKind::Modern {
            modern_cnt += 1;
        }
        if eff_mode == DisplayMode::Disabled {
            disabled_cnt += 1;
        }
        if item.broken {
            broken_cnt += 1;
        }
    }

    let filtered_indices: Vec<usize> = scoped_indices
        .iter()
        .copied()
        .filter(|&i| {
            let item = &source_items[i];
            let (eff_mode, _, _) = effective_entry_state(item, &state.ctx_mgr.pending_hklm);
            match state.ctx_mgr.view_filter {
                CtxViewFilter::ThirdParty => !item.is_builtin,
                CtxViewFilter::Modern => item.kind == EntryKind::Modern,
                CtxViewFilter::Disabled => eff_mode == DisplayMode::Disabled,
                CtxViewFilter::Broken => item.broken,
                CtxViewFilter::All => true,
            }
        })
        .collect();

    ui.row()
        .w_fill()
        .items_center()
        .gap(6.0)
        .mb(8.0)
        .body(|ui| {
            if let Some(next) = select_index(
                ui,
                scene_idx,
                &scene_refs,
                Sizing::Fixed(W_CTRL_SM),
                false,
                None,
            ) {
                state.ctx_mgr.scene = manage_scenes[next];
            }
            ui.text_input(&mut state.ctx_mgr.query)
                .small()
                .w(Sizing::FILL)
                .placeholder(t_pub("ctxm_search_placeholder"));
            if !state.ctx_mgr.query.is_empty()
                && ghost_icon_btn(
                    ui,
                    p,
                    IconName::Close,
                    &t_pub("ctxm_clear_search"),
                    false,
                    false,
                )
            {
                state.ctx_mgr.query.clear();
            }
        });

    // On-demand extension picker bar when "By extension..." scene is active
    let mut trigger_ext_scan: Option<String> = None;
    if is_by_ext {
        ui.row()
            .w_fill()
            .items_center()
            .gap(6.0)
            .mb(8.0)
            .body(|ui| {
                ui.text_input(&mut state.ctx_mgr.ext_query)
                    .small()
                    .w(Sizing::Fixed(116.0))
                    .placeholder(t_pub("ctxm_ext_input_ph"));
                let mut scan_btn = ui.button(t_pub("ctxm_ext_scan_btn")).outline().small();
                if state.ctx_mgr.ext_scanning || state.ctx_mgr.ext_query.trim().is_empty() {
                    scan_btn = scan_btn.disabled(true);
                }
                if scan_btn.clicked() && !state.ctx_mgr.ext_scanning {
                    trigger_ext_scan = Some(state.ctx_mgr.ext_query.clone());
                }
                ui.row().items_center().gap(4.0).body(|ui| {
                    for ext in [".pdf", ".zip", ".jpg", ".mp4", ".txt", ".docx"] {
                        let active = state.ctx_mgr.ext_scanned_for.eq_ignore_ascii_case(ext);
                        if chip_button(
                            ui,
                            ("ext_preset", ext),
                            p,
                            ext,
                            active,
                            None,
                            false,
                            state.reduced_motion,
                        ) && !state.ctx_mgr.ext_scanning
                        {
                            trigger_ext_scan = Some(ext.to_string());
                        }
                    }
                });
            });
    }
    if let Some(ext) = trigger_ext_scan {
        start_async_ext_scan(state, &ext);
    }

    // Interactive status-count chips (replaces hidden view_filter dropdown + bare total count)
    ui.row()
        .w_fill()
        .items_center()
        .gap(5.0)
        .mb(10.0)
        .body(|ui| {
            for (pos, &vf) in view_filters.iter().enumerate() {
                let (cnt, show) = match vf {
                    CtxViewFilter::All => (scoped_indices.len(), true),
                    CtxViewFilter::ThirdParty => (third_cnt, true),
                    CtxViewFilter::Modern => (modern_cnt, is_win11 && !is_by_ext),
                    CtxViewFilter::Disabled => (
                        disabled_cnt,
                        disabled_cnt > 0 || state.ctx_mgr.view_filter == vf,
                    ),
                    CtxViewFilter::Broken => (
                        broken_cnt,
                        broken_cnt > 0 || state.ctx_mgr.view_filter == vf,
                    ),
                };
                if show {
                    let lbl = format!("{} {cnt}", filter_labels[pos]);
                    if chip_button(
                        ui,
                        ("ctxm_vf", vf as usize),
                        p,
                        &lbl,
                        state.ctx_mgr.view_filter == vf,
                        None,
                        false,
                        state.reduced_motion,
                    ) {
                        state.ctx_mgr.view_filter = vf;
                    }
                }
            }
        });

    // ---- Entries L1 Card ---------------------------------------------------
    let mut to_open: Option<(String, String)> = None;
    let mut to_toggle: Option<(String, DisplayMode)> = None;

    l1_card(ui, p, |ui| {
        if is_by_ext && state.ctx_mgr.ext_scanning && state.ctx_mgr.ext_items.is_empty() {
            loading_state(ui, p, &t_pub("ctxm_scanning"));
            return;
        }
        if !is_by_ext && state.ctx_mgr.scanning && state.ctx_mgr.items.is_empty() {
            loading_state(ui, p, &t_pub("ctxm_scanning"));
            return;
        }
        if is_by_ext && state.ctx_mgr.ext_scanned_for.is_empty() {
            ui.column()
                .w_fill()
                .py(28.0)
                .items_center()
                .gap(8.0)
                .body(|ui| {
                    let e = ui
                        .empty(t_pub("ctxm_ext_prompt_title"))
                        .icon(IconName::Search)
                        .description(t_pub("ctxm_ext_prompt_sub"));
                    drop(e);
                });
            return;
        }
        if filtered_indices.is_empty() {
            let only_search = !state.ctx_mgr.query.trim().is_empty()
                && (state.ctx_mgr.scene == SceneFilter::All || is_by_ext)
                && state.ctx_mgr.view_filter == CtxViewFilter::All;
            let reset_lbl = if only_search {
                t_pub("ctxm_clear_search")
            } else {
                t_pub("ctxm_reset_filter")
            };
            ui.column()
                .w_fill()
                .py(28.0)
                .items_center()
                .gap(10.0)
                .body(|ui| {
                    let e = ui
                        .empty(if is_by_ext && state.ctx_mgr.ext_items.is_empty() {
                            t_args("ctxm_ext_none_title", &[&state.ctx_mgr.ext_scanned_for])
                        } else {
                            t_pub("ctxm_empty_title")
                        })
                        .icon(IconName::Search)
                        .description(if is_by_ext && state.ctx_mgr.ext_items.is_empty() {
                            t_pub("ctxm_ext_none_sub")
                        } else {
                            t_pub("ctxm_empty_sub")
                        });
                    drop(e);
                    if (!is_by_ext || !state.ctx_mgr.ext_items.is_empty())
                        && ui.button(reset_lbl).small().clicked()
                    {
                        if only_search {
                            state.ctx_mgr.query.clear();
                        } else {
                            if !is_by_ext {
                                state.ctx_mgr.scene = SceneFilter::All;
                            }
                            state.ctx_mgr.view_filter = CtxViewFilter::All;
                            state.ctx_mgr.query.clear();
                        }
                    }
                });
            return;
        }

        let active_items = if is_by_ext {
            &state.ctx_mgr.ext_items
        } else {
            &state.ctx_mgr.items
        };
        for (pos, &idx) in filtered_indices.iter().enumerate() {
            if pos > 0 {
                row_divider(ui, p);
            }
            let item = &active_items[idx];
            let (eff_mode, eff_title, is_queued) =
                effective_entry_state(item, &state.ctx_mgr.pending_hklm);
            let scenes_txt: String = if is_by_ext && !item.shared_scope_note.is_empty() {
                item.shared_scope_note.clone()
            } else if is_by_ext {
                state.ctx_mgr.ext_scanned_for.clone()
            } else {
                item.scenes
                    .iter()
                    .map(|&s| scene_label(s))
                    .collect::<Vec<_>>()
                    .join(" / ")
            };
            let generic_pub = matches!(
                item.publisher.as_str(),
                "" | "系统注册表" | "当前用户" | "System" | "Current user" | "COM Shell Extension"
            );
            let sub_line = if !generic_pub {
                format!("{scenes_txt} · {}", item.publisher)
            } else if !item.raw_key.is_empty() && !item.raw_key.eq_ignore_ascii_case(&eff_title) {
                format!("{scenes_txt} · {}", item.raw_key)
            } else {
                scenes_txt
            };

            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .gap(8.0)
                .pl(3.0)
                .pr(12.0)
                .py(3.0)
                .body(|ui| {
                    let info_resp = ui
                        .row()
                        .w(Sizing::FILL)
                        .items_center()
                        .gap(10.0)
                        .px(9.0)
                        .py(7.0)
                        .rounded(R_ROW)
                        .row_interactive(p)
                        .body_with_response(|ui| {
                            render_entry_icon_well(ui, p, item, 26.0, 19.0);
                            ui.column().w(Sizing::FILL).gap(2.0).body(|ui| {
                                ui.row().items_center().gap(6.0).body(|ui| {
                                    ui.text(&eff_title)
                                        .text_size(FS_BODY)
                                        .font_medium()
                                        .text_color(if eff_mode == DisplayMode::Disabled {
                                            p.text2
                                        } else {
                                            p.text1
                                        })
                                        .truncate();
                                    if item.kind == EntryKind::Modern {
                                        pill_tag(
                                            ui,
                                            p,
                                            &t_pub("ctxm_kind_modern"),
                                            TagTone::Primary,
                                        );
                                    }
                                    if item.broken {
                                        pill_tag(
                                            ui,
                                            p,
                                            &t_pub("ctxm_broken_badge"),
                                            TagTone::Warning,
                                        );
                                    }
                                    if eff_mode == DisplayMode::ShiftOnly {
                                        pill_tag(
                                            ui,
                                            p,
                                            &t_pub("ctxm_shift_badge"),
                                            TagTone::Primary,
                                        );
                                    }
                                    if is_queued {
                                        pill_tag(
                                            ui,
                                            p,
                                            &t_pub("ctxm_queued_badge"),
                                            TagTone::Warning,
                                        );
                                    }
                                });
                                ui.text(&sub_line)
                                    .text_size(FS_SUB)
                                    .text_color(p.text2)
                                    .truncate();
                            });
                        });
                    if info_resp.clicked() {
                        to_open = Some((item.id.clone(), eff_title.clone()));
                    }

                    vertical_row_divider(ui, p);
                    let mut on = eff_mode != DisplayMode::Disabled;
                    let mut sw_changed = false;
                    ui.row().disabled(state.ctx_mgr.op_busy).body(|ui| {
                        sw_changed = ui.switch(&mut on, "").min_h(28.0).changed();
                    });
                    if sw_changed && !state.ctx_mgr.op_busy {
                        let next_mode = if on {
                            DisplayMode::Normal
                        } else {
                            DisplayMode::Disabled
                        };
                        to_toggle = Some((item.id.clone(), next_mode));
                    }
                });
        }
    });

    if let Some((id, eff_title)) = to_open {
        state.ctx_mgr.selected_id = Some(id);
        state.ctx_mgr.edit_title_buf = eff_title;
        state.ctx_mgr.sheet_closing = false;
        state.open_dialog_queue.push("ctx_mgr_drawer");
    } else if let Some((id, next_mode)) = to_toggle {
        apply_or_queue_entry(state, &id, next_mode, None);
    }
}

/// Renders the 404px right-side detail `cpui::Sheet` for a scanned context menu item.
pub fn render_manager_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if ui.dialog_dismissed("ctx_mgr_drawer") && !state.ctx_mgr.sheet_closing {
        if state.ctx_mgr.has_dirty_rename() {
            ui.open_dialog("ctx_mgr_drawer");
            state.open_confirm(ConfirmModal::DiscardCtxMgrDrawer);
        } else {
            state.ctx_mgr.sheet_closing = true;
        }
    }
    let Some(sel_id) = state.ctx_mgr.selected_id.clone() else {
        return;
    };
    let Some(entry) = state.ctx_mgr.find_entry(&sel_id).cloned() else {
        state.ctx_mgr.selected_id = None;
        return;
    };

    let (eff_mode, eff_title, is_queued) =
        effective_entry_state(&entry, &state.ctx_mgr.pending_hklm);
    let mut drawn = false;
    let mut request_close = false;
    let mut next_mode_change: Option<DisplayMode> = None;
    let mut apply_title = false;
    let mut restore_item = false;
    let mut open_loc = false;
    let mut open_file_loc = false;
    let mut request_delete = false;

    let sheet_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);
    ui.with_theme_body(sheet_th, |ui| {
        ui.sheet("ctx_mgr_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                drawn = true;
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        // Header with 38x38 real icon well
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .gap(10.0)
                            .pb(10.0)
                            .body(|ui| {
                                ui.row()
                                    .items_center()
                                    .gap(10.0)
                                    .w(Sizing::FILL)
                                    .body(|ui| {
                                        render_entry_icon_well(ui, p, &entry, 34.0, 24.0);
                                        ui.column().w(Sizing::FILL).gap(3.0).body(|ui| {
                                            ui.text(&eff_title)
                                                .text_size(FS_MODAL)
                                                .font_semibold()
                                                .text_color(p.text1)
                                                .truncate();
                                            ui.row().items_center().gap(5.0).body(|ui| {
                                                let (k_lbl, k_tone) = kind_badge(entry.kind);
                                                pill_tag(ui, p, &k_lbl, k_tone);
                                                if entry.is_hklm {
                                                    pill_tag(
                                                        ui,
                                                        p,
                                                        &t_pub("ctxm_system_badge"),
                                                        TagTone::Neutral,
                                                    );
                                                }
                                            });
                                        });
                                    });
                                if ghost_icon_btn(
                                    ui,
                                    p,
                                    IconName::Close,
                                    &t_pub("btn_close"),
                                    true,
                                    false,
                                ) {
                                    request_close = true;
                                }
                            });

                        ui.separator();

                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .py(12.0)
                            .pr(10.0)
                            .gap(12.0)
                            .body(|ui| {
                                // Alerts
                                if entry.broken {
                                    ui.alert(t_pub("ctxm_broken_warn")).warning();
                                }
                                if !entry.shared_scope_note.is_empty() {
                                    ui.alert(t_args(
                                        "ctxm_shared_scope_warn",
                                        &[&entry.shared_scope_note],
                                    ))
                                    .warning();
                                }
                                if entry.is_hklm {
                                    ui.alert(t_pub("ctxm_hklm_note"));
                                }

                                // Display Mode Card
                                let op_busy = state.ctx_mgr.op_busy;
                                sheet_card(ui, p, &t_pub("ctxm_mode_label"), |ui| {
                                    let seg_th = segmented_theme(ui, p);
                                    let mut mode_val = eff_mode;
                                    ui.row().w_fill().disabled(op_busy).body(|ui| {
                                        ui.with_theme_body(seg_th, |ui| {
                                            if ui.segmented(&mut mode_val).small().children(|g| {
                                                g.item(
                                                    DisplayMode::Normal,
                                                    t_pub("ctxm_mode_normal"),
                                                );
                                                if entry.supports_shift {
                                                    g.item(
                                                        DisplayMode::ShiftOnly,
                                                        t_pub("ctxm_mode_shift"),
                                                    );
                                                }
                                                g.item(
                                                    DisplayMode::Disabled,
                                                    t_pub("ctxm_mode_disabled"),
                                                );
                                            }) && !op_busy
                                            {
                                                next_mode_change = Some(mode_val);
                                            }
                                        });
                                    });

                                    if entry.kind == EntryKind::Classic {
                                        let trimmed_buf = state.ctx_mgr.edit_title_buf.trim();
                                        let title_blank = trimmed_buf.is_empty();
                                        let title_dirty = trimmed_buf != eff_title;
                                        ui.column()
                                            .w_fill()
                                            .gap(4.0)
                                            .pt(6.0)
                                            .disabled(op_busy)
                                            .body(|ui| {
                                                ui.text(t_pub("ctxm_custom_name"))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                ui.row().w_fill().items_center().gap(6.0).body(
                                                    |ui| {
                                                        ui.text_input(
                                                            &mut state.ctx_mgr.edit_title_buf,
                                                        )
                                                        .small()
                                                        .w(Sizing::FILL)
                                                        .max_length(80)
                                                        .placeholder(t_pub(
                                                            "ctxm_custom_name_placeholder",
                                                        ));
                                                        if ui
                                                            .button(t_pub("ctxm_apply"))
                                                            .small()
                                                            .clicked()
                                                            && !op_busy
                                                        {
                                                            apply_title = true;
                                                        }
                                                    },
                                                );
                                                if title_blank {
                                                    ui.text(t_pub("ctxm_rename_empty"))
                                                        .text_size(FS_META)
                                                        .text_color(p.error);
                                                } else if title_dirty {
                                                    ui.text(t_pub("ctxm_rename_unsaved"))
                                                        .text_size(FS_META)
                                                        .text_color(p.warning);
                                                }
                                            });
                                    }
                                });

                                // Entry Details Card
                                let scenes_txt: String = entry
                                    .scenes
                                    .iter()
                                    .map(|&s| scene_label(s))
                                    .collect::<Vec<_>>()
                                    .join(" / ");
                                sheet_card(ui, p, &t_pub("ctxm_detail_info"), |ui| {
                                    ui.row()
                                        .w_fill()
                                        .justify_between()
                                        .items_center()
                                        .gap(8.0)
                                        .body(|ui| {
                                            ui.text(t_pub("ctxm_detail_publisher"))
                                                .text_size(FS_SUB)
                                                .text_color(p.text2);
                                            ui.text(&entry.publisher)
                                                .text_size(FS_CTRL)
                                                .font_medium()
                                                .text_color(p.text1)
                                                .truncate();
                                        });
                                    if !entry.pkg_family.is_empty() {
                                        ui.row()
                                            .w_fill()
                                            .justify_between()
                                            .items_center()
                                            .gap(8.0)
                                            .body(|ui| {
                                                ui.text(t_pub("ctxm_detail_app_id"))
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text2);
                                                ui.text(&entry.pkg_family)
                                                    .mono()
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text2)
                                                    .truncate();
                                            });
                                    } else if !entry.raw_key.is_empty()
                                        && !entry.raw_key.eq_ignore_ascii_case(&eff_title)
                                    {
                                        ui.row()
                                            .w_fill()
                                            .justify_between()
                                            .items_center()
                                            .gap(8.0)
                                            .body(|ui| {
                                                ui.text(t_pub("ctxm_detail_raw_key"))
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text2);
                                                ui.text(&entry.raw_key)
                                                    .mono()
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text2)
                                                    .truncate();
                                            });
                                    }
                                    if !entry.file_desc.is_empty() {
                                        ui.row()
                                            .w_fill()
                                            .justify_between()
                                            .items_center()
                                            .gap(8.0)
                                            .body(|ui| {
                                                ui.text(t_pub("ctxm_detail_file_desc"))
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text2);
                                                ui.text(&entry.file_desc)
                                                    .text_size(FS_CTRL)
                                                    .text_color(p.text1)
                                                    .truncate();
                                            });
                                    }
                                    ui.row()
                                        .w_fill()
                                        .justify_between()
                                        .items_center()
                                        .gap(8.0)
                                        .body(|ui| {
                                            ui.text(t_pub("ctxm_detail_scene"))
                                                .text_size(FS_SUB)
                                                .text_color(p.text2);
                                            ui.text(&scenes_txt)
                                                .text_size(FS_CTRL)
                                                .text_color(p.text1)
                                                .truncate();
                                        });

                                    if !entry.clsid.is_empty() {
                                        ui.row()
                                            .w_fill()
                                            .justify_between()
                                            .items_center()
                                            .gap(8.0)
                                            .body(|ui| {
                                                ui.text("CLSID")
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text2);
                                                ui.text(&entry.clsid)
                                                    .mono()
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text2)
                                                    .truncate();
                                            });
                                    }

                                    ui.column().w_fill().gap(4.0).pt(4.0).body(|ui| {
                                        let loc_lbl = if entry.kind == EntryKind::SendTo {
                                            t_pub("ctxm_open_folder")
                                        } else {
                                            t_pub("ctxm_open_reg")
                                        };
                                        ui.row().w_fill().justify_between().items_center().body(
                                            |ui| {
                                                ui.text(t_pub("ctxm_detail_path"))
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text2);
                                                if ghost_accent_btn(ui, p, &loc_lbl, None) {
                                                    open_loc = true;
                                                }
                                            },
                                        );
                                        let wrapped_reg = wrap_win_path(&entry.reg_path, 40);
                                        render_mono_path_box(ui, p, &wrapped_reg, R_ROW);
                                    });

                                    if !entry.target_path.is_empty() {
                                        ui.column().w_fill().gap(4.0).pt(2.0).body(|ui| {
                                            ui.row()
                                                .w_fill()
                                                .justify_between()
                                                .items_center()
                                                .body(|ui| {
                                                    ui.text(t_pub("ctxm_detail_target"))
                                                        .text_size(FS_SUB)
                                                        .text_color(p.text2);
                                                    if !entry.broken
                                                        && ghost_accent_btn(
                                                            ui,
                                                            p,
                                                            &t_pub("ctxm_open_file_loc"),
                                                            None,
                                                        )
                                                    {
                                                        open_file_loc = true;
                                                    }
                                                });
                                            let wrapped_target =
                                                wrap_win_path(&entry.target_path, 40);
                                            render_mono_path_box(ui, p, &wrapped_target, R_ROW);
                                        });
                                    }
                                });

                                if crate::ctx::manager::can_delete(&entry) {
                                    sheet_card(ui, p, "", |ui| {
                                        ui.row()
                                            .w_fill()
                                            .justify_between()
                                            .items_center()
                                            .gap(8.0)
                                            .body(|ui| {
                                                ui.text(t_pub("ctxm_delete_hint"))
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text2);
                                                if ui
                                                    .button(t_pub("ctxm_delete_btn"))
                                                    .danger()
                                                    .small()
                                                    .clicked()
                                                {
                                                    request_delete = true;
                                                }
                                            });
                                    });
                                }
                            });

                        ui.separator();

                        // Fixed Footer
                        let can_restore = !state.ctx_mgr.op_busy
                            && (eff_mode != entry.default_mode
                                || eff_title != entry.default_title
                                || is_queued);
                        let mut done_clicked = false;
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .gap(8.0)
                            .pt(10.0)
                            .body(|ui| {
                                let mut rbtn =
                                    ui.button(t_pub("ctxm_restore_item")).outline().small();
                                if !can_restore {
                                    rbtn = rbtn.disabled(true);
                                }
                                if rbtn.clicked() && can_restore {
                                    restore_item = true;
                                }

                                if ui.button(t_pub("ctxm_done")).primary().small().clicked() {
                                    done_clicked = true;
                                }
                            });
                        if done_clicked {
                            if entry.kind == EntryKind::Classic {
                                let trimmed = state.ctx_mgr.edit_title_buf.trim();
                                if trimmed.is_empty() {
                                    apply_title = true; // triggers inline warning, keeps drawer open
                                } else {
                                    if trimmed != eff_title && !state.ctx_mgr.op_busy {
                                        apply_title = true;
                                    }
                                    request_close = true;
                                }
                            } else {
                                request_close = true;
                            }
                        }
                    });
                });
            });
    });

    if let Some(m) = next_mode_change {
        apply_or_queue_entry(state, &sel_id, m, None);
    }
    if apply_title {
        let trimmed = state.ctx_mgr.edit_title_buf.trim().to_string();
        if trimmed.is_empty() {
            state.toast(ToastKind::Warning, t_pub("ctxm_rename_empty"));
        } else {
            apply_or_queue_entry(state, &sel_id, eff_mode, Some(trimmed));
        }
    }
    if restore_item {
        state.ctx_mgr.edit_title_buf = entry.default_title.clone();
        apply_or_queue_entry(
            state,
            &sel_id,
            entry.default_mode,
            Some(entry.default_title.clone()),
        );
    }
    if open_loc && let Err(err) = crate::ctx::manager::open_location(&entry) {
        state.toast(ToastKind::Error, err);
    }
    if open_file_loc && let Err(err) = crate::ctx::manager::open_file_location(&entry) {
        state.toast(ToastKind::Error, err);
    }
    if request_delete {
        state.ctx_mgr.pending_delete_id = Some(sel_id.clone());
        state.open_confirm(ConfirmModal::DeleteManagedEntry);
    }

    if request_close {
        if !apply_title && state.ctx_mgr.has_dirty_rename() {
            state.open_confirm(ConfirmModal::DiscardCtxMgrDrawer);
        } else {
            state.ctx_mgr.sheet_closing = true;
            ui.close_dialog("ctx_mgr_drawer");
        }
    } else if state.ctx_mgr.sheet_closing && !drawn {
        state.ctx_mgr.selected_id = None;
        state.ctx_mgr.sheet_closing = false;
    }
}

// ============================================================================
// Dedicated "New Menu" (`ShellNew`) Tab, Options Drawer, Add Format Drawer,
// and Restore System Default Preview Modal
// ============================================================================

fn render_new_menu_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.ctx_mgr.loaded && !state.ctx_mgr.scanning {
        start_async_scan(state, false);
    }

    render_explorer_refresh_banner(ui, p, state);

    // Search + Restore System Default row
    ui.row()
        .w_fill()
        .items_center()
        .gap(8.0)
        .mb(8.0)
        .body(|ui| {
            ui.text_input(&mut state.ctx_mgr.new_query)
                .placeholder(t_pub("ctx_new_search_ph"))
                .small()
                .w(Sizing::FILL);
            let mut restore_btn = ui
                .button(t_pub("ctx_new_restore_default_btn"))
                .outline()
                .small();
            if state.ctx_mgr.op_busy || state.ctx_mgr.scanning {
                restore_btn = restore_btn.disabled(true);
            }
            if restore_btn.clicked() && !state.ctx_mgr.op_busy {
                state.ctx_mgr.restore_new_modal_open = true;
                state.open_dialog_queue.push("restore_new_menu_modal");
            }
        });

    let all_new: Vec<usize> = state
        .ctx_mgr
        .items
        .iter()
        .enumerate()
        .filter(|(_, it)| it.kind == EntryKind::ShellNew)
        .map(|(i, _)| i)
        .collect();
    let sys_cnt = all_new
        .iter()
        .filter(|&&i| state.ctx_mgr.items[i].is_builtin)
        .count();
    let custom_cnt = all_new
        .iter()
        .filter(|&&i| state.ctx_mgr.items[i].is_custom_shellnew())
        .count();
    let third_cnt = all_new.len().saturating_sub(sys_cnt + custom_cnt);
    let dis_cnt = all_new
        .iter()
        .filter(|&&i| {
            let (eff_mode, _, _) =
                effective_entry_state(&state.ctx_mgr.items[i], &state.ctx_mgr.pending_hklm);
            eff_mode == DisplayMode::Disabled
        })
        .count();

    // Status & category breakdown chips + folder-kept note
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(8.0)
        .mb(10.0)
        .body(|ui| {
            ui.row().items_center().gap(5.0).body(|ui| {
                for (flt, label, show) in [
                    (
                        NewMenuFilter::All,
                        format!("{} {}", t_pub("ctxm_filter_all"), all_new.len()),
                        true,
                    ),
                    (
                        NewMenuFilter::System,
                        format!("{} {sys_cnt}", t_pub("ctx_new_filter_system")),
                        true,
                    ),
                    (
                        NewMenuFilter::ThirdParty,
                        format!("{} {third_cnt}", t_pub("ctx_new_filter_third")),
                        true,
                    ),
                    (
                        NewMenuFilter::Custom,
                        format!("{} {custom_cnt}", t_pub("ctx_new_filter_custom")),
                        custom_cnt > 0 || state.ctx_mgr.new_filter == NewMenuFilter::Custom,
                    ),
                    (
                        NewMenuFilter::Disabled,
                        format!("{} {dis_cnt}", t_pub("ctxm_filter_disabled")),
                        dis_cnt > 0 || state.ctx_mgr.new_filter == NewMenuFilter::Disabled,
                    ),
                ] {
                    if show
                        && chip_button(
                            ui,
                            ("new_flt", flt as usize),
                            p,
                            &label,
                            state.ctx_mgr.new_filter == flt,
                            None,
                            false,
                            state.reduced_motion,
                        )
                    {
                        state.ctx_mgr.new_filter = flt;
                    }
                }
            });
            ui.text(t_pub("ctx_new_folder_note"))
                .text_size(FS_META)
                .text_color(p.text3)
                .truncate();
        });

    if state.ctx_mgr.scanning && !state.ctx_mgr.loaded {
        l1_card(ui, p, |ui| {
            loading_state(ui, p, &t_pub("ctxm_scanning"));
        });
        return;
    }

    let q_low = state.ctx_mgr.new_query.trim().to_lowercase();
    let filtered: Vec<usize> = all_new
        .into_iter()
        .filter(|&i| {
            let it = &state.ctx_mgr.items[i];
            match state.ctx_mgr.new_filter {
                NewMenuFilter::All => {}
                NewMenuFilter::System if !it.is_builtin => return false,
                NewMenuFilter::ThirdParty if it.is_builtin || it.is_custom_shellnew() => {
                    return false;
                }
                NewMenuFilter::Custom if !it.is_custom_shellnew() => return false,
                NewMenuFilter::Disabled => {
                    let (eff_mode, _, _) = effective_entry_state(it, &state.ctx_mgr.pending_hklm);
                    if eff_mode != DisplayMode::Disabled {
                        return false;
                    }
                }
                _ => {}
            }
            if !q_low.is_empty() {
                let hit = it.title.to_lowercase().contains(&q_low)
                    || it.raw_key.to_lowercase().contains(&q_low)
                    || it.publisher.to_lowercase().contains(&q_low)
                    || it.file_desc.to_lowercase().contains(&q_low);
                if !hit {
                    return false;
                }
            }
            true
        })
        .collect();

    if filtered.is_empty() {
        l1_card(ui, p, |ui| {
            let has_flt = !state.ctx_mgr.new_query.is_empty()
                || state.ctx_mgr.new_filter != NewMenuFilter::All;
            let mut clear = false;
            ui.empty(t_pub("ctx_new_empty"))
                .icon(IconName::Plus)
                .children(|ui| {
                    if has_flt && ui.button(t_pub("btn_clear_filters")).small().clicked() {
                        clear = true;
                    }
                });
            if clear {
                state.ctx_mgr.new_query.clear();
                state.ctx_mgr.new_filter = NewMenuFilter::All;
            }
        });
        return;
    }

    let mut open_id: Option<(String, String)> = None;
    let mut toggle_req: Option<(String, DisplayMode)> = None;
    let mut delete_custom_req: Option<(String, String, bool)> = None;

    const ROW_H: f32 = 52.0;
    let uac_h = if !state.ctx_mgr.pending_hklm.is_empty() || !state.startup.pending_ops.is_empty() {
        48.0
    } else {
        0.0
    };
    let max_h = (state.last_window_h - 232.0 - uac_h).max(160.0);
    let list_h = (filtered.len() as f32 * ROW_H).min(max_h);

    l1_card(ui, p, |ui| {
        ui.list(filtered.len())
            .row_height(ROW_H)
            .h(list_h)
            .show(|ui, pos| {
                let idx = filtered[pos];
                let item = &state.ctx_mgr.items[idx];
                let (eff_mode, _eff_title, is_queued) =
                    effective_entry_state(item, &state.ctx_mgr.pending_hklm);
                let live_disabled = item.mode == DisplayMode::Disabled;
                let switch_on = eff_mode != DisplayMode::Disabled;
                let is_custom = item.is_custom_shellnew();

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
                                .row_interactive(p)
                                .body_with_response(|ui| {
                                    render_entry_icon_well(ui, p, item, 26.0, 15.0);
                                    let mut text_col = ui.column().w(Sizing::FILL).gap(1.0);
                                    if live_disabled {
                                        text_col = text_col.opacity(0.54);
                                    }
                                    text_col.body(|ui| {
                                        ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                            ui.text(&item.title)
                                                .text_size(FS_BODY)
                                                .font_medium()
                                                .text_color(p.text1)
                                                .truncate();
                                            pill_tag(ui, p, &item.raw_key, TagTone::Neutral);
                                            let (src_lbl, src_tone) = if item.is_builtin {
                                                (t_pub("ctx_new_filter_system"), TagTone::Neutral)
                                            } else if is_custom {
                                                (t_pub("ctx_new_filter_custom"), TagTone::Success)
                                            } else {
                                                (t_pub("ctx_new_filter_third"), TagTone::Neutral)
                                            };
                                            pill_tag(ui, p, &src_lbl, src_tone);
                                            if is_queued {
                                                let badge = if switch_on {
                                                    t_pub("stage_pending_enable")
                                                } else {
                                                    t_pub("stage_pending_disable")
                                                };
                                                pill_tag(ui, p, &badge, TagTone::Warning);
                                            }
                                        });
                                        let sub =
                                            format!("{} · {}", item.publisher, item.file_desc);
                                        ui.text(sub)
                                            .text_size(FS_SUB)
                                            .text_color(p.text3)
                                            .truncate();
                                    });
                                });
                            if row_resp.clicked() {
                                open_id = Some((item.id.clone(), item.title.clone()));
                            }

                            ui.row().items_center().gap(6.0).pr(9.0).body(|ui| {
                                if is_custom
                                    && ghost_icon_btn(
                                        ui,
                                        p,
                                        IconName::Trash,
                                        &t_pub("ctx_new_del_custom_tip"),
                                        true,
                                        state.ctx_mgr.op_busy,
                                    )
                                {
                                    delete_custom_req = Some((
                                        item.subkey_rel.clone(),
                                        item.raw_key.clone(),
                                        item.is_hklm,
                                    ));
                                }
                                vertical_row_divider(ui, p);
                                let mut on = switch_on;
                                let mut sw = ui.switch(&mut on, "").min_h(28.0);
                                if state.ctx_mgr.op_busy {
                                    sw = sw.disabled(true);
                                }
                                if sw.changed() && !state.ctx_mgr.op_busy {
                                    toggle_req = Some((
                                        item.id.clone(),
                                        if on {
                                            DisplayMode::Normal
                                        } else {
                                            DisplayMode::Disabled
                                        },
                                    ));
                                }
                            });
                        });
                });
            });
    });

    if let Some((id, title)) = open_id {
        state.ctx_mgr.selected_id = Some(id);
        state.ctx_mgr.edit_title_buf = title;
        state.ctx_mgr.sheet_closing = false;
        state.open_dialog_queue.push("ctx_mgr_drawer");
    }
    if let Some((id, mode)) = toggle_req {
        apply_or_queue_entry(state, &id, mode, None);
    }
    if let Some(pair) = delete_custom_req {
        state.ctx_mgr.pending_delete_custom = Some(pair);
        state.open_confirm(ConfirmModal::DeleteCustomNewMenu);
    }
}

pub fn render_options_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.ctx_mgr.options_drawer_open {
        return;
    }
    if ui.dialog_dismissed("ctx_options_drawer") {
        state.ctx_mgr.options_drawer_open = false;
        return;
    }
    let cfg = cfg_map(Clone::clone);
    let master_disabled = !cfg.ctx_menu_enabled;
    let mut close_req = false;
    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);

    ui.with_theme_body(canvas_th, |ui| {
        ui.sheet("ctx_options_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().px(16.0).py(14.0).body(|ui| {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .pb(10.0)
                            .body(|ui| {
                                ui.text(t_pub("ctx_tab_options"))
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
                                    close_req = true;
                                }
                            });
                        ui.separator();
                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .pt(10.0)
                            .pr(8.0)
                            .body(|ui| {
                                render_options_tab(ui, p, state, &cfg, master_disabled);
                            });
                        ui.separator();
                        ui.row().w_fill().justify_end().pt(10.0).body(|ui| {
                            if ui.button(t_pub("btn_close")).outline().small().clicked() {
                                close_req = true;
                            }
                        });
                    });
                });
            });
    });

    if close_req {
        state.ctx_mgr.options_drawer_open = false;
        ui.close_dialog("ctx_options_drawer");
    }
}

pub fn render_add_new_menu_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if state.ctx_mgr.add_new_drawer.is_none() {
        return;
    }
    if let Some([path]) = ui.file_dialog_result("ctx_browse_new_tpl")
        && let Some(d) = state.ctx_mgr.add_new_drawer.as_mut()
    {
        d.template_path = path.to_string_lossy().into_owned();
        d.error = None;
    }
    if ui.dialog_dismissed("add_new_menu_drawer") {
        let dirty = state
            .ctx_mgr
            .add_new_drawer
            .as_ref()
            .is_some_and(|d| !d.closing && d.is_dirty());
        if dirty {
            ui.open_dialog("add_new_menu_drawer");
            state.open_confirm(ConfirmModal::DiscardAddNewMenuDrawer);
        } else if let Some(d) = state.ctx_mgr.add_new_drawer.as_mut() {
            d.closing = true;
        }
    }

    let mut request_close = false;
    let mut submit_req = false;
    let mut browse_req = false;
    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);

    let mut drawn = false;
    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui
            .sheet("add_new_menu_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                let Some(drawer) = state.ctx_mgr.add_new_drawer.as_mut() else {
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
                                ui.text(t_pub("ctx_new_add_title"))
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
                                ui.column().w_fill().gap(10.0).body(|ui| {
                                    // Quick presets card
                                    sheet_card(ui, p, &t_pub("ctx_new_presets_label"), |ui| {
                                        ui.row().w_fill().gap(6.0).body(|ui| {
                                            for (ext, zh, en) in [
                                                (".md", "Markdown 文档", "Markdown Document"),
                                                (".py", "Python 脚本", "Python Script"),
                                                (".yaml", "YAML 配置", "YAML Config"),
                                                (".json", "JSON 文件", "JSON File"),
                                            ] {
                                                let active = drawer.ext.eq_ignore_ascii_case(ext);
                                                if chip_button(
                                                    ui,
                                                    ("nm_preset", ext),
                                                    p,
                                                    ext,
                                                    active,
                                                    None,
                                                    false,
                                                    state.reduced_motion,
                                                ) {
                                                    drawer.ext = ext.to_string();
                                                    drawer.name = if state.chinese {
                                                        zh.to_string()
                                                    } else {
                                                        en.to_string()
                                                    };
                                                    drawer.error = None;
                                                }
                                            }
                                        });
                                    });

                                    // Form card
                                    sheet_card(ui, p, "", |ui| {
                                        ui.column().w_fill().gap(10.0).body(|ui| {
                                            ui.column().w_fill().gap(4.0).body(|ui| {
                                                ui.text(t_pub("ctx_new_field_ext"))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                if ui
                                                    .text_input(&mut drawer.ext)
                                                    .placeholder(".md")
                                                    .small()
                                                    .w_fill()
                                                    .changed()
                                                {
                                                    drawer.error = None;
                                                }
                                            });
                                            ui.column().w_fill().gap(4.0).body(|ui| {
                                                ui.text(t_pub("ctx_new_field_name"))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                if ui
                                                    .text_input(&mut drawer.name)
                                                    .placeholder(t_pub("ctx_new_field_name_ph"))
                                                    .small()
                                                    .w_fill()
                                                    .changed()
                                                {
                                                    drawer.error = None;
                                                }
                                            });
                                            ui.column().w_fill().gap(4.0).body(|ui| {
                                                ui.text(t_pub("ctx_new_field_mode"))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                let labels = [
                                                    t_pub("ctx_new_mode_blank"),
                                                    t_pub("ctx_new_mode_template"),
                                                ];
                                                let refs = [labels[0].as_str(), labels[1].as_str()];
                                                let idx = usize::from(drawer.use_template);
                                                if let Some(next) = select_index(
                                                    ui,
                                                    idx,
                                                    &refs,
                                                    Sizing::FILL,
                                                    false,
                                                    None,
                                                ) {
                                                    drawer.use_template = next == 1;
                                                    drawer.error = None;
                                                }
                                            });
                                            if drawer.use_template {
                                                ui.column().w_fill().gap(4.0).body(|ui| {
                                                    ui.text(t_pub("ctx_new_field_tpl"))
                                                        .text_size(FS_SUB)
                                                        .font_medium()
                                                        .text_color(p.text2);
                                                    ui.row().w_fill().gap(6.0).body(|ui| {
                                                        if ui
                                                            .text_input(&mut drawer.template_path)
                                                            .placeholder(t_pub(
                                                                "ctx_new_field_tpl_ph",
                                                            ))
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
                                let mut save_btn =
                                    ui.button(t_pub("ctx_new_add_submit")).primary().small();
                                if state.ctx_mgr.op_busy {
                                    save_btn = save_btn.disabled(true);
                                }
                                if save_btn.clicked() && !state.ctx_mgr.op_busy {
                                    submit_req = true;
                                }
                            });
                    });
                });
            });
    });

    if browse_req {
        crate::ui::prepare_file_dialog(ui, state);
        let dlg = FileDialog::open_file().title(t_pub("ctx_new_field_tpl"));
        ui.show_file_dialog("ctx_browse_new_tpl", dlg);
    }

    if submit_req && let Some(d) = state.ctx_mgr.add_new_drawer.as_mut() {
        let raw_ext = d.ext.trim().to_ascii_lowercase();
        let ext = if raw_ext.is_empty() {
            String::new()
        } else if raw_ext.starts_with('.') {
            raw_ext
        } else {
            format!(".{raw_ext}")
        };
        let name = d.name.trim().to_string();
        let tpl = d.template_path.trim().to_string();
        let valid_ext = ext.len() >= 2
            && ext.len() <= 14
            && ext[1..].bytes().all(|b| b.is_ascii_alphanumeric());
        if ext.is_empty() {
            d.error = Some(t_pub("ctx_new_err_ext_empty"));
        } else if !valid_ext {
            d.error = Some(t_pub("ctx_new_err_ext_invalid"));
        } else if state
            .ctx_mgr
            .items
            .iter()
            .any(|i| i.kind == EntryKind::ShellNew && i.raw_key.eq_ignore_ascii_case(&ext))
        {
            d.error = Some(t_args("ctx_new_err_ext_dup", &[&ext]));
        } else if name.is_empty() {
            d.error = Some(t_pub("ctx_new_err_name_empty"));
        } else if d.use_template && tpl.is_empty() {
            d.error = Some(t_pub("ctx_new_err_tpl_empty"));
        } else {
            let tpl_opt = if d.use_template { Some(tpl) } else { None };
            match crate::ctx::manager::add_custom_shellnew(&ext, &name, tpl_opt.as_deref()) {
                Ok(()) => {
                    d.closing = true;
                    ui.close_dialog("add_new_menu_drawer");
                    start_async_scan(state, false);
                    state.toast(ToastKind::Success, t_args("ctx_new_add_done", &[&ext]));
                }
                Err(err) => {
                    d.error = Some(err);
                }
            }
        }
    }

    if request_close {
        let dirty = state
            .ctx_mgr
            .add_new_drawer
            .as_ref()
            .is_some_and(|d| d.is_dirty());
        if dirty {
            state.open_confirm(ConfirmModal::DiscardAddNewMenuDrawer);
        } else {
            if let Some(d) = state.ctx_mgr.add_new_drawer.as_mut() {
                d.closing = true;
            }
            ui.close_dialog("add_new_menu_drawer");
        }
    } else if state
        .ctx_mgr
        .add_new_drawer
        .as_ref()
        .is_some_and(|d| d.closing)
        && !drawn
    {
        state.ctx_mgr.add_new_drawer = None;
    }
}

struct RestoreDefaultsDialogSpec<'a> {
    dialog_id: &'a str,
    title: String,
    desc: String,
    baseline_note: String,
    missing_defaults: &'a [String],
    defaults_ok_text: String,
    default_pills_per_row: usize,
    enabled_third: &'a [String],
    already_default_text: String,
    custom_checkbox_label: Option<String>,
    confirm_btn_label: String,
    has_changes: bool,
    op_busy: bool,
}

/// Shared, full-width Restore System Defaults preview dialog for both New Menu and Send To.
/// Returns `(close_requested, confirm_requested)`.
fn render_restore_defaults_dialog(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    spec: &RestoreDefaultsDialogSpec<'_>,
    keep_custom: &mut bool,
) -> (bool, bool) {
    let mut close_req = false;
    let mut confirm_req = false;
    let hc = crate::theme::contrast::active();
    let card_bg = if hc {
        p.l0
    } else if p.dark {
        p.l2
    } else {
        p.l0
    };

    ui.dialog(spec.dialog_id).children(|ui| {
        ui.column().w_fill().gap(14.0).body(|ui| {
            // Header: title + concise description
            ui.column().w_fill().gap(4.0).body(|ui| {
                ui.text(&spec.title)
                    .text_size(FS_MODAL)
                    .font_semibold()
                    .text_color(p.text1);
                ui.text(&spec.desc).text_size(FS_CTRL).text_color(p.text2);
            });

            if spec.has_changes {
                ui.scroll().w_fill().max_h(260.0).body(|ui| {
                    ui.column().w_fill().gap(10.0).body(|ui| {
                        // Section 1: Windows defaults (prominent pills when restoring, compact check row when already OK)
                        ui.column()
                            .w_fill()
                            .bg(card_bg)
                            .border(1.0, p.outline)
                            .rounded(R_SHEET_CARD)
                            .px(12.0)
                            .py(10.0)
                            .gap(8.0)
                            .body(|ui| {
                                if !spec.missing_defaults.is_empty() {
                                    ui.row()
                                        .w_fill()
                                        .justify_between()
                                        .items_center()
                                        .gap(8.0)
                                        .body(|ui| {
                                            ui.row().items_center().gap(6.0).body(|ui| {
                                                ui.icon(IconName::Check)
                                                    .size(14.0)
                                                    .text_color(p.success);
                                                ui.text(t_pub("ctx_restore_section_add"))
                                                    .text_size(FS_CTRL)
                                                    .font_semibold()
                                                    .text_color(p.text1);
                                            });
                                            pill_tag(
                                                ui,
                                                p,
                                                &t_args(
                                                    "ctx_restore_count_badge",
                                                    &[&spec.missing_defaults.len().to_string()],
                                                ),
                                                TagTone::Success,
                                            );
                                        });
                                    let per_row = spec.default_pills_per_row.max(1);
                                    ui.column().w_fill().gap(6.0).body(|ui| {
                                        for chunk in spec.missing_defaults.chunks(per_row) {
                                            ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                                for item in chunk {
                                                    pill_tag(ui, p, item, TagTone::Success);
                                                }
                                            });
                                        }
                                    });
                                    ui.text(&spec.baseline_note)
                                        .text_size(FS_META)
                                        .text_color(p.text3);
                                } else {
                                    ui.row().w_fill().items_center().gap(8.0).body(|ui| {
                                        ui.icon(IconName::Check).size(14.0).text_color(p.success);
                                        ui.text(&spec.defaults_ok_text)
                                            .text_size(FS_SUB)
                                            .text_color(p.text2);
                                    });
                                }
                            });

                        // Section 2: Third-party items to non-destructively disable (only shown when non-empty)
                        if !spec.enabled_third.is_empty() {
                            ui.column()
                                .w_fill()
                                .bg(card_bg)
                                .border(1.0, p.outline)
                                .rounded(R_SHEET_CARD)
                                .px(12.0)
                                .py(10.0)
                                .gap(8.0)
                                .body(|ui| {
                                    ui.row()
                                        .w_fill()
                                        .justify_between()
                                        .items_center()
                                        .gap(8.0)
                                        .body(|ui| {
                                            ui.row().items_center().gap(6.0).body(|ui| {
                                                ui.icon(IconName::Info)
                                                    .size(14.0)
                                                    .text_color(p.warning);
                                                ui.text(t_pub("ctx_restore_section_disable"))
                                                    .text_size(FS_CTRL)
                                                    .font_semibold()
                                                    .text_color(p.text1);
                                            });
                                            pill_tag(
                                                ui,
                                                p,
                                                &t_args(
                                                    "ctx_restore_count_badge",
                                                    &[&spec.enabled_third.len().to_string()],
                                                ),
                                                TagTone::Warning,
                                            );
                                        });
                                    let preview_limit = 8usize;
                                    let shown = &spec.enabled_third
                                        [..spec.enabled_third.len().min(preview_limit)];
                                    ui.column().w_fill().gap(6.0).body(|ui| {
                                        for chunk in shown.chunks(2) {
                                            ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                                for item in chunk {
                                                    pill_tag(ui, p, item, TagTone::Warning);
                                                }
                                            });
                                        }
                                        if spec.enabled_third.len() > preview_limit {
                                            let rem = spec.enabled_third.len() - preview_limit;
                                            ui.text(t_args(
                                                "ctx_restore_more_items",
                                                &[&rem.to_string()],
                                            ))
                                            .text_size(FS_META)
                                            .text_color(p.text3);
                                        }
                                    });
                                });
                        }
                    });
                });
            } else {
                ui.column()
                    .w_fill()
                    .bg(card_bg)
                    .border(1.0, p.outline)
                    .rounded(R_SHEET_CARD)
                    .px(14.0)
                    .py(16.0)
                    .items_center()
                    .gap(6.0)
                    .body(|ui| {
                        ui.row().items_center().gap(6.0).body(|ui| {
                            ui.icon(IconName::Check).size(15.0).text_color(p.success);
                            ui.text(&spec.already_default_text)
                                .text_size(FS_CTRL)
                                .font_medium()
                                .text_color(p.text1);
                        });
                        ui.text(&spec.baseline_note)
                            .text_size(FS_META)
                            .text_color(p.text3);
                    });
            }

            if let Some(lbl) = &spec.custom_checkbox_label {
                ui.checkbox(keep_custom, lbl);
            }

            ui.separator();

            ui.row()
                .w_fill()
                .justify_end()
                .items_center()
                .gap(8.0)
                .body(|ui| {
                    let cancel_resp = ui.button(t_pub("common_cancel")).small().response();
                    if cancel_resp.clicked() {
                        close_req = true;
                    }
                    let mut ok_btn = ui.button(&spec.confirm_btn_label).primary().small();
                    if !spec.has_changes || spec.op_busy {
                        ok_btn = ok_btn.disabled(true);
                    }
                    let ok_resp = ok_btn.response();
                    if ok_resp.clicked() && spec.has_changes && !spec.op_busy {
                        confirm_req = true;
                    }
                    ui.focus_on_open(if spec.has_changes && !spec.op_busy {
                        &ok_resp
                    } else {
                        &cancel_resp
                    });
                });
        });
    });

    (close_req, confirm_req)
}

pub fn render_restore_new_menu_modal(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.ctx_mgr.restore_new_modal_open {
        return;
    }
    if ui.dialog_dismissed("restore_new_menu_modal") {
        state.ctx_mgr.restore_new_modal_open = false;
        return;
    }

    let shellnew_items: Vec<&ManagedEntry> = state
        .ctx_mgr
        .items
        .iter()
        .filter(|e| e.kind == EntryKind::ShellNew)
        .collect();
    let default_exts = crate::ctx::manager::default_shellnew_exts();
    let zip_needs_repair = crate::ctx::manager::zip_shellnew_needs_item_name();
    let missing_or_disabled_defaults: Vec<String> = default_exts
        .iter()
        .copied()
        .filter(|ext| {
            (*ext == ".zip" && zip_needs_repair)
                || crate::ctx::manager::hkcu_empty_default_shadows_hklm(ext)
                || shellnew_items
                    .iter()
                    .find(|e| e.raw_key.eq_ignore_ascii_case(ext))
                    .is_none_or(|e| e.mode == DisplayMode::Disabled)
        })
        .map(str::to_string)
        .collect();
    let enabled_third: Vec<String> = shellnew_items
        .iter()
        .filter(|e| !e.is_builtin && !e.is_custom_shellnew() && e.mode != DisplayMode::Disabled)
        .map(|e| format!("{} ({})", e.title, e.raw_key))
        .collect();
    let enabled_custom: Vec<String> = shellnew_items
        .iter()
        .filter(|e| e.is_custom_shellnew() && e.mode != DisplayMode::Disabled)
        .map(|e| e.raw_key.clone())
        .collect();
    let will_disable_custom = !state.ctx_mgr.keep_custom_on_restore && !enabled_custom.is_empty();
    let has_changes = !missing_or_disabled_defaults.is_empty()
        || !enabled_third.is_empty()
        || will_disable_custom;

    let sep = t_pub("automation_days_separator");
    let baseline_list = default_exts.join(&sep);
    let custom_lbl = (!enabled_custom.is_empty())
        .then(|| t_args("ctx_new_restore_keep_custom", &[&enabled_custom.join(&sep)]));
    let spec = RestoreDefaultsDialogSpec {
        dialog_id: "restore_new_menu_modal",
        title: t_pub("ctx_new_restore_title"),
        desc: t_pub("ctx_new_restore_desc"),
        baseline_note: t_args("ctx_new_restore_baseline", &[&baseline_list]),
        missing_defaults: &missing_or_disabled_defaults,
        defaults_ok_text: t_args("ctx_new_restore_defaults_ok", &[&baseline_list]),
        default_pills_per_row: 5,
        enabled_third: &enabled_third,
        already_default_text: t_pub("ctx_new_restore_already_default"),
        custom_checkbox_label: custom_lbl,
        confirm_btn_label: t_pub("ctx_new_restore_confirm_btn"),
        has_changes,
        op_busy: state.ctx_mgr.op_busy,
    };

    let (close_req, confirm_req) =
        render_restore_defaults_dialog(ui, p, &spec, &mut state.ctx_mgr.keep_custom_on_restore);

    if close_req {
        state.ctx_mgr.restore_new_modal_open = false;
        ui.close_dialog("restore_new_menu_modal");
    } else if confirm_req {
        state.ctx_mgr.restore_new_modal_open = false;
        ui.close_dialog("restore_new_menu_modal");
        let items = state.ctx_mgr.items.clone();
        let keep_custom = state.ctx_mgr.keep_custom_on_restore;
        let (tx, rx) = std::sync::mpsc::channel();
        if std::thread::Builder::new()
            .name("ctx-new-restore".into())
            .spawn(move || {
                let result = crate::ctx::manager::restore_default_shellnew(&items, keep_custom);
                let _ =
                    tx.send(crate::ui::state::CtxMgrOpResult::RestoredDefaultNewMenu { result });
                crate::ui::notify_refresh();
            })
            .is_ok()
        {
            state.ctx_mgr.op_busy = true;
            state.ctx_mgr.op_rx = Some(rx);
        } else {
            state.toast(ToastKind::Warning, t_pub("ctxm_uac_failed"));
        }
    }
}

// ============================================================================
// Dedicated "Send To" (`SendTo`) Tab, Add Target Drawer,
// and Restore System Default Preview Modal (Zero UAC)
// ============================================================================

fn render_sendto_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.ctx_mgr.loaded && !state.ctx_mgr.scanning {
        start_async_scan(state, false);
    }

    // Search + Restore System Default row
    ui.row()
        .w_fill()
        .items_center()
        .gap(8.0)
        .mb(8.0)
        .body(|ui| {
            ui.text_input(&mut state.ctx_mgr.sendto_query)
                .placeholder(t_pub("ctx_sendto_search_ph"))
                .small()
                .w(Sizing::FILL);
            let mut restore_btn = ui
                .button(t_pub("ctx_new_restore_default_btn"))
                .outline()
                .small();
            if state.ctx_mgr.op_busy || state.ctx_mgr.scanning {
                restore_btn = restore_btn.disabled(true);
            }
            if restore_btn.clicked() && !state.ctx_mgr.op_busy {
                state.ctx_mgr.restore_sendto_modal_open = true;
                state.open_dialog_queue.push("restore_sendto_modal");
            }
        });

    let all_sendto: Vec<usize> = state
        .ctx_mgr
        .items
        .iter()
        .enumerate()
        .filter(|(_, it)| it.kind == EntryKind::SendTo)
        .map(|(i, _)| i)
        .collect();
    let sys_cnt = all_sendto
        .iter()
        .filter(|&&i| state.ctx_mgr.items[i].is_builtin)
        .count();
    let custom_cnt = all_sendto
        .iter()
        .filter(|&&i| state.ctx_mgr.items[i].is_custom_sendto())
        .count();
    let third_cnt = all_sendto.len().saturating_sub(sys_cnt + custom_cnt);
    let dis_cnt = all_sendto
        .iter()
        .filter(|&&i| state.ctx_mgr.items[i].mode == DisplayMode::Disabled)
        .count();
    let broken_cnt = all_sendto
        .iter()
        .filter(|&&i| state.ctx_mgr.items[i].broken)
        .count();

    // Status & category breakdown chips + instant-apply note
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(8.0)
        .mb(10.0)
        .body(|ui| {
            ui.row().items_center().gap(5.0).body(|ui| {
                for (flt, label, show) in [
                    (
                        NewMenuFilter::All,
                        format!("{} {}", t_pub("ctxm_filter_all"), all_sendto.len()),
                        true,
                    ),
                    (
                        NewMenuFilter::System,
                        format!("{} {sys_cnt}", t_pub("ctx_new_filter_system")),
                        true,
                    ),
                    (
                        NewMenuFilter::ThirdParty,
                        format!("{} {third_cnt}", t_pub("ctx_new_filter_third")),
                        true,
                    ),
                    (
                        NewMenuFilter::Custom,
                        format!("{} {custom_cnt}", t_pub("ctx_new_filter_custom")),
                        custom_cnt > 0 || state.ctx_mgr.sendto_filter == NewMenuFilter::Custom,
                    ),
                    (
                        NewMenuFilter::Disabled,
                        format!("{} {dis_cnt}", t_pub("ctxm_filter_disabled")),
                        dis_cnt > 0 || state.ctx_mgr.sendto_filter == NewMenuFilter::Disabled,
                    ),
                    (
                        NewMenuFilter::Broken,
                        format!("{} {broken_cnt}", t_pub("ctxm_filter_broken")),
                        broken_cnt > 0 || state.ctx_mgr.sendto_filter == NewMenuFilter::Broken,
                    ),
                ] {
                    if show
                        && chip_button(
                            ui,
                            ("sendto_flt", flt as usize),
                            p,
                            &label,
                            state.ctx_mgr.sendto_filter == flt,
                            None,
                            false,
                            state.reduced_motion,
                        )
                    {
                        state.ctx_mgr.sendto_filter = flt;
                    }
                }
            });
            ui.text(t_pub("ctx_sendto_instant_note"))
                .text_size(FS_META)
                .text_color(p.text3)
                .truncate();
        });

    if state.ctx_mgr.scanning && !state.ctx_mgr.loaded {
        l1_card(ui, p, |ui| {
            loading_state(ui, p, &t_pub("ctxm_scanning"));
        });
        return;
    }

    let q_low = state.ctx_mgr.sendto_query.trim().to_lowercase();
    let filtered: Vec<usize> = all_sendto
        .into_iter()
        .filter(|&i| {
            let it = &state.ctx_mgr.items[i];
            match state.ctx_mgr.sendto_filter {
                NewMenuFilter::All => {}
                NewMenuFilter::System if !it.is_builtin => return false,
                NewMenuFilter::ThirdParty if it.is_builtin || it.is_custom_sendto() => {
                    return false;
                }
                NewMenuFilter::Custom if !it.is_custom_sendto() => return false,
                NewMenuFilter::Disabled if it.mode != DisplayMode::Disabled => return false,
                NewMenuFilter::Broken if !it.broken => return false,
                _ => {}
            }
            if !q_low.is_empty() {
                let hit = it.title.to_lowercase().contains(&q_low)
                    || it.raw_key.to_lowercase().contains(&q_low)
                    || it.publisher.to_lowercase().contains(&q_low)
                    || it.file_desc.to_lowercase().contains(&q_low)
                    || it.target_path.to_lowercase().contains(&q_low);
                if !hit {
                    return false;
                }
            }
            true
        })
        .collect();

    if filtered.is_empty() {
        l1_card(ui, p, |ui| {
            let has_flt = !state.ctx_mgr.sendto_query.is_empty()
                || state.ctx_mgr.sendto_filter != NewMenuFilter::All;
            let mut clear = false;
            ui.empty(t_pub("ctx_sendto_empty"))
                .icon(IconName::ArrowRight)
                .children(|ui| {
                    if has_flt && ui.button(t_pub("btn_clear_filters")).small().clicked() {
                        clear = true;
                    }
                });
            if clear {
                state.ctx_mgr.sendto_query.clear();
                state.ctx_mgr.sendto_filter = NewMenuFilter::All;
            }
        });
        return;
    }

    let mut open_id: Option<(String, String)> = None;
    let mut toggle_req: Option<(String, DisplayMode)> = None;
    let mut delete_custom_req: Option<(String, String)> = None;

    const ROW_H: f32 = 52.0;
    let uac_h = if !state.ctx_mgr.pending_hklm.is_empty() || !state.startup.pending_ops.is_empty() {
        48.0
    } else {
        0.0
    };
    let max_h = (state.last_window_h - 232.0 - uac_h).max(160.0);
    let list_h = (filtered.len() as f32 * ROW_H).min(max_h);

    l1_card(ui, p, |ui| {
        ui.list(filtered.len())
            .row_height(ROW_H)
            .h(list_h)
            .show(|ui, pos| {
                let idx = filtered[pos];
                let item = &state.ctx_mgr.items[idx];
                let live_disabled = item.mode == DisplayMode::Disabled;
                let switch_on = !live_disabled;
                let is_custom = item.is_custom_sendto();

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
                                .row_interactive(p)
                                .body_with_response(|ui| {
                                    render_entry_icon_well(ui, p, item, 26.0, 15.0);
                                    let mut text_col = ui.column().w(Sizing::FILL).gap(1.0);
                                    if live_disabled {
                                        text_col = text_col.opacity(0.54);
                                    }
                                    text_col.body(|ui| {
                                        ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                            ui.text(&item.title)
                                                .text_size(FS_BODY)
                                                .font_medium()
                                                .text_color(p.text1)
                                                .truncate();
                                            let (src_lbl, src_tone) = if item.is_builtin {
                                                (t_pub("ctx_new_filter_system"), TagTone::Neutral)
                                            } else if is_custom {
                                                (t_pub("ctx_new_filter_custom"), TagTone::Success)
                                            } else {
                                                (t_pub("ctx_new_filter_third"), TagTone::Neutral)
                                            };
                                            pill_tag(ui, p, &src_lbl, src_tone);
                                            if item.broken {
                                                pill_tag(
                                                    ui,
                                                    p,
                                                    &t_pub("ctxm_broken_badge"),
                                                    TagTone::Warning,
                                                );
                                            }
                                        });
                                        let sub = if !item.file_desc.is_empty() {
                                            format!("{} · {}", item.publisher, item.file_desc)
                                        } else {
                                            item.publisher.clone()
                                        };
                                        ui.text(sub)
                                            .text_size(FS_SUB)
                                            .text_color(p.text3)
                                            .truncate();
                                    });
                                });
                            if row_resp.clicked() {
                                open_id = Some((item.id.clone(), item.title.clone()));
                            }

                            ui.row().items_center().gap(6.0).pr(9.0).body(|ui| {
                                if is_custom
                                    && ghost_icon_btn(
                                        ui,
                                        p,
                                        IconName::Trash,
                                        &t_pub("ctx_sendto_del_custom_tip"),
                                        true,
                                        state.ctx_mgr.op_busy,
                                    )
                                {
                                    delete_custom_req =
                                        Some((item.subkey_rel.clone(), item.title.clone()));
                                }
                                vertical_row_divider(ui, p);
                                let mut on = switch_on;
                                let mut sw = ui.switch(&mut on, "").min_h(28.0);
                                if state.ctx_mgr.op_busy {
                                    sw = sw.disabled(true);
                                }
                                if sw.changed() && !state.ctx_mgr.op_busy {
                                    toggle_req = Some((
                                        item.id.clone(),
                                        if on {
                                            DisplayMode::Normal
                                        } else {
                                            DisplayMode::Disabled
                                        },
                                    ));
                                }
                            });
                        });
                });
            });
    });

    if let Some((id, title)) = open_id {
        state.ctx_mgr.selected_id = Some(id);
        state.ctx_mgr.edit_title_buf = title;
        state.ctx_mgr.sheet_closing = false;
        state.open_dialog_queue.push("ctx_mgr_drawer");
    }
    if let Some((id, mode)) = toggle_req {
        apply_or_queue_entry(state, &id, mode, None);
    }
    if let Some(pair) = delete_custom_req {
        state.ctx_mgr.pending_delete_custom_sendto = Some(pair);
        state.open_confirm(ConfirmModal::DeleteCustomSendTo);
    }
}

pub fn render_add_sendto_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if state.ctx_mgr.add_sendto_drawer.is_none() {
        return;
    }
    if let Some([path]) = ui.file_dialog_result("ctx_browse_sendto_target")
        && let Some(d) = state.ctx_mgr.add_sendto_drawer.as_mut()
    {
        d.target_path = path.to_string_lossy().into_owned();
        if d.name.trim().is_empty() {
            let auto_name = if d.is_folder {
                path.file_name()
            } else {
                path.file_stem()
            }
            .and_then(|s| s.to_str())
            .unwrap_or("");
            if !auto_name.is_empty() {
                d.name = auto_name.to_string();
            }
        }
        d.error = None;
    }
    if ui.dialog_dismissed("add_sendto_drawer") {
        let dirty = state
            .ctx_mgr
            .add_sendto_drawer
            .as_ref()
            .is_some_and(|d| !d.closing && d.is_dirty());
        if dirty {
            ui.open_dialog("add_sendto_drawer");
            state.open_confirm(ConfirmModal::DiscardAddSendToDrawer);
        } else if let Some(d) = state.ctx_mgr.add_sendto_drawer.as_mut() {
            d.closing = true;
        }
    }

    let mut request_close = false;
    let mut submit_req = false;
    let mut browse_req: Option<bool> = None; // Some(is_folder)
    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);

    let mut drawn = false;
    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui
            .sheet("add_sendto_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                let Some(drawer) = state.ctx_mgr.add_sendto_drawer.as_mut() else {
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
                                ui.text(t_pub("ctx_sendto_add_title"))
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
                                ui.column().w_fill().gap(10.0).body(|ui| {
                                    // Quick presets card
                                    sheet_card(ui, p, &t_pub("ctx_sendto_presets_label"), |ui| {
                                        let presets = [
                                            (
                                                "notepad",
                                                "记事本",
                                                "Notepad",
                                                "%SystemRoot%\\System32\\notepad.exe",
                                                false,
                                            ),
                                            (
                                                "desktop",
                                                "桌面",
                                                "Desktop",
                                                "%USERPROFILE%\\Desktop",
                                                true,
                                            ),
                                            (
                                                "downloads",
                                                "下载",
                                                "Downloads",
                                                "%USERPROFILE%\\Downloads",
                                                true,
                                            ),
                                            (
                                                "documents",
                                                "文档",
                                                "Documents",
                                                "%USERPROFILE%\\Documents",
                                                true,
                                            ),
                                        ];
                                        ui.row().w_fill().gap(6.0).body(|ui| {
                                            for (key, zh, en, raw_target, is_folder) in presets {
                                                let lbl = if state.chinese { zh } else { en };
                                                let expanded =
                                                    crate::reg::expand_env_vars(raw_target);
                                                let active = drawer
                                                    .target_path
                                                    .eq_ignore_ascii_case(&expanded);
                                                if chip_button(
                                                    ui,
                                                    ("st_preset", key),
                                                    p,
                                                    lbl,
                                                    active,
                                                    None,
                                                    false,
                                                    state.reduced_motion,
                                                ) {
                                                    drawer.is_folder = is_folder;
                                                    drawer.target_path = expanded;
                                                    drawer.name = lbl.to_string();
                                                    drawer.args.clear();
                                                    drawer.error = None;
                                                }
                                            }
                                        });
                                    });

                                    // Form card
                                    sheet_card(ui, p, "", |ui| {
                                        ui.column().w_fill().gap(10.0).body(|ui| {
                                            ui.column().w_fill().gap(4.0).body(|ui| {
                                                ui.text(t_pub("ctx_sendto_field_type"))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                let labels = [
                                                    t_pub("ctx_sendto_type_app"),
                                                    t_pub("ctx_sendto_type_folder"),
                                                ];
                                                let refs = [labels[0].as_str(), labels[1].as_str()];
                                                let idx = usize::from(drawer.is_folder);
                                                if let Some(next) = select_index(
                                                    ui,
                                                    idx,
                                                    &refs,
                                                    Sizing::FILL,
                                                    false,
                                                    None,
                                                ) {
                                                    drawer.is_folder = next == 1;
                                                    if drawer.is_folder {
                                                        drawer.args.clear();
                                                    }
                                                    drawer.error = None;
                                                }
                                            });
                                            ui.column().w_fill().gap(4.0).body(|ui| {
                                                ui.text(t_pub("ctx_sendto_field_target"))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                ui.row().w_fill().gap(6.0).body(|ui| {
                                                    let ph = if drawer.is_folder {
                                                        t_pub("ctx_sendto_field_target_folder_ph")
                                                    } else {
                                                        t_pub("ctx_sendto_field_target_app_ph")
                                                    };
                                                    if ui
                                                        .text_input(&mut drawer.target_path)
                                                        .placeholder(ph)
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
                                                        browse_req = Some(drawer.is_folder);
                                                    }
                                                });
                                            });
                                            ui.column().w_fill().gap(4.0).body(|ui| {
                                                ui.text(t_pub("ctx_sendto_field_name"))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                if ui
                                                    .text_input(&mut drawer.name)
                                                    .placeholder(t_pub("ctx_sendto_field_name_ph"))
                                                    .small()
                                                    .w_fill()
                                                    .changed()
                                                {
                                                    drawer.error = None;
                                                }
                                            });
                                            if !drawer.is_folder {
                                                ui.column().w_fill().gap(4.0).body(|ui| {
                                                    ui.text(t_pub("ctx_sendto_field_args"))
                                                        .text_size(FS_SUB)
                                                        .font_medium()
                                                        .text_color(p.text2);
                                                    if ui
                                                        .text_input(&mut drawer.args)
                                                        .placeholder(t_pub(
                                                            "ctx_sendto_field_args_ph",
                                                        ))
                                                        .small()
                                                        .w_fill()
                                                        .changed()
                                                    {
                                                        drawer.error = None;
                                                    }
                                                });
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
                                let mut save_btn =
                                    ui.button(t_pub("ctx_sendto_add_submit")).primary().small();
                                if state.ctx_mgr.op_busy {
                                    save_btn = save_btn.disabled(true);
                                }
                                if save_btn.clicked() && !state.ctx_mgr.op_busy {
                                    submit_req = true;
                                }
                            });
                    });
                });
            });
    });

    if let Some(is_folder) = browse_req {
        crate::ui::prepare_file_dialog(ui, state);
        let dlg = if is_folder {
            FileDialog::open_folder().title(t_pub("ctx_sendto_field_target"))
        } else {
            FileDialog::open_file()
                .title(t_pub("ctx_sendto_field_target"))
                .filter(
                    t_pub("ctx_filter_programs"),
                    &["exe", "bat", "cmd", "ps1", "lnk"],
                )
        };
        ui.show_file_dialog("ctx_browse_sendto_target", dlg);
    }

    if submit_req && let Some(d) = state.ctx_mgr.add_sendto_drawer.as_mut() {
        let name = d.name.trim().to_string();
        let target = crate::reg::expand_env_vars(d.target_path.trim().trim_matches('"'));
        let args = if d.is_folder {
            String::new()
        } else {
            d.args.trim().to_string()
        };
        let target_p = std::path::Path::new(&target);
        let expected_file = format!("{name}.lnk");
        if target.is_empty() {
            d.error = Some(t_pub("ctx_sendto_err_target_empty"));
        } else if !target_p.exists() {
            d.error = Some(t_pub("ctx_sendto_err_target_missing"));
        } else if name.is_empty() {
            d.error = Some(t_pub("ctx_sendto_err_name_empty"));
        } else if !crate::ctx::manager::is_valid_sendto_name(&name) {
            d.error = Some(t_pub("ctx_sendto_err_name_invalid"));
        } else if state
            .ctx_mgr
            .items
            .iter()
            .any(|i| i.kind == EntryKind::SendTo && i.raw_key.eq_ignore_ascii_case(&expected_file))
        {
            d.error = Some(t_args("ctx_sendto_err_dup", &[&name]));
        } else {
            match crate::ctx::manager::add_custom_sendto(&name, &target, &args) {
                Ok(_) => {
                    d.closing = true;
                    ui.close_dialog("add_sendto_drawer");
                    start_async_scan(state, false);
                    state.toast(ToastKind::Success, t_args("ctx_sendto_add_done", &[&name]));
                }
                Err(err) => {
                    d.error = Some(err);
                }
            }
        }
    }

    if request_close {
        let dirty = state
            .ctx_mgr
            .add_sendto_drawer
            .as_ref()
            .is_some_and(|d| d.is_dirty());
        if dirty {
            state.open_confirm(ConfirmModal::DiscardAddSendToDrawer);
        } else {
            if let Some(d) = state.ctx_mgr.add_sendto_drawer.as_mut() {
                d.closing = true;
            }
            ui.close_dialog("add_sendto_drawer");
        }
    } else if state
        .ctx_mgr
        .add_sendto_drawer
        .as_ref()
        .is_some_and(|d| d.closing)
        && !drawn
    {
        state.ctx_mgr.add_sendto_drawer = None;
    }
}

pub fn render_restore_sendto_modal(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.ctx_mgr.restore_sendto_modal_open {
        return;
    }
    if ui.dialog_dismissed("restore_sendto_modal") {
        state.ctx_mgr.restore_sendto_modal_open = false;
        return;
    }

    let sendto_items: Vec<&ManagedEntry> = state
        .ctx_mgr
        .items
        .iter()
        .filter(|e| e.kind == EntryKind::SendTo)
        .collect();
    let mut missing_or_disabled_defaults: Vec<String> = crate::ctx::manager::DEFAULT_SENDTO_ITEMS
        .iter()
        .filter_map(|spec| {
            match sendto_items
                .iter()
                .find(|e| crate::ctx::manager::matches_sendto_spec(&e.raw_key, spec))
            {
                Some(e) if e.mode == DisplayMode::Disabled => Some(e.title.clone()),
                Some(_) => None,
                None => Some(if state.chinese {
                    spec.label_zh.to_string()
                } else {
                    spec.label_en.to_string()
                }),
            }
        })
        .collect();
    // Include any optional built-in SendTo items on this machine (e.g. Bluetooth / Fax)
    // that are currently disabled so `系统默认` status and Restore Defaults stay consistent.
    for e in &sendto_items {
        if e.is_builtin
            && e.mode == DisplayMode::Disabled
            && !crate::ctx::manager::DEFAULT_SENDTO_ITEMS
                .iter()
                .any(|spec| crate::ctx::manager::matches_sendto_spec(&e.raw_key, spec))
        {
            missing_or_disabled_defaults.push(e.title.clone());
        }
    }
    let enabled_third: Vec<String> = sendto_items
        .iter()
        .filter(|e| !e.is_builtin && !e.is_custom_sendto() && e.mode != DisplayMode::Disabled)
        .map(|e| e.title.clone())
        .collect();
    let enabled_custom: Vec<String> = sendto_items
        .iter()
        .filter(|e| e.is_custom_sendto() && e.mode != DisplayMode::Disabled)
        .map(|e| e.title.clone())
        .collect();
    let will_disable_custom =
        !state.ctx_mgr.keep_custom_sendto_on_restore && !enabled_custom.is_empty();
    let has_changes = !missing_or_disabled_defaults.is_empty()
        || !enabled_third.is_empty()
        || will_disable_custom;

    let sep = t_pub("automation_days_separator");
    let mut baseline_names: Vec<String> = crate::ctx::manager::DEFAULT_SENDTO_ITEMS
        .iter()
        .map(|s| {
            sendto_items
                .iter()
                .find(|e| crate::ctx::manager::matches_sendto_spec(&e.raw_key, s))
                .map(|e| e.title.clone())
                .unwrap_or_else(|| {
                    if state.chinese {
                        s.label_zh.to_string()
                    } else {
                        s.label_en.to_string()
                    }
                })
        })
        .collect();
    for e in &sendto_items {
        if e.is_builtin
            && !crate::ctx::manager::DEFAULT_SENDTO_ITEMS
                .iter()
                .any(|spec| crate::ctx::manager::matches_sendto_spec(&e.raw_key, spec))
        {
            baseline_names.push(e.title.clone());
        }
    }
    let baseline_list = baseline_names.join(&sep);
    let custom_lbl = (!enabled_custom.is_empty()).then(|| {
        t_args(
            "ctx_sendto_restore_keep_custom",
            &[&enabled_custom.join(&sep)],
        )
    });
    let spec = RestoreDefaultsDialogSpec {
        dialog_id: "restore_sendto_modal",
        title: t_pub("ctx_sendto_restore_title"),
        desc: t_pub("ctx_sendto_restore_desc"),
        baseline_note: t_args("ctx_sendto_restore_baseline", &[&baseline_list]),
        missing_defaults: &missing_or_disabled_defaults,
        defaults_ok_text: t_pub("ctx_sendto_restore_defaults_ok"),
        default_pills_per_row: 2,
        enabled_third: &enabled_third,
        already_default_text: t_pub("ctx_sendto_restore_already_default"),
        custom_checkbox_label: custom_lbl,
        confirm_btn_label: t_pub("ctx_sendto_restore_confirm_btn"),
        has_changes,
        op_busy: state.ctx_mgr.op_busy,
    };

    let (close_req, confirm_req) = render_restore_defaults_dialog(
        ui,
        p,
        &spec,
        &mut state.ctx_mgr.keep_custom_sendto_on_restore,
    );

    if close_req {
        state.ctx_mgr.restore_sendto_modal_open = false;
        ui.close_dialog("restore_sendto_modal");
    } else if confirm_req {
        state.ctx_mgr.restore_sendto_modal_open = false;
        ui.close_dialog("restore_sendto_modal");
        let items = state.ctx_mgr.items.clone();
        let keep_custom = state.ctx_mgr.keep_custom_sendto_on_restore;
        match crate::ctx::manager::restore_default_sendto(&items, keep_custom) {
            Ok(()) => {
                state
                    .ctx_mgr
                    .modified_originals
                    .retain(|id, _| !id.starts_with("sendto:"));
                start_async_scan(state, false);
                state.toast(ToastKind::Success, t_pub("ctx_sendto_restore_done"));
            }
            Err(err) => {
                state.toast(ToastKind::Error, err);
            }
        }
    }
}
