//! Page 5: Context Menu — Menu Manager (read-only static scanner, non-destructive
//! HKCU/SendTo toggles, single-shot HKLM batch elevation, safe delete), Custom Rules
//! (3 presets, separators, reordering, undoable delete), and Menu Options.

use candykit_core::ctx_catalog::{DisplayMode, EntryKind, SceneFilter};
use candykit_core::ctx_menu as core_ctx;
use cpui::{Align, FileDialog, IconName, Side, Sizing, Ui};

use crate::ctx::manager::{ManagedEntry, PendingHklmPatch};
use crate::ui::state::{
    ConfirmModal, CtxDrawer, CtxSubTab, CtxViewFilter, ToastKind, UiState, UndoPayload,
};
use crate::ui::tokens::{
    CandyPalette, FS_BODY, FS_CTRL, FS_META, FS_MODAL, FS_SUB, R_ROW, R_SHEET_CARD, W_CTRL_SM,
};
use crate::ui::widgets::{
    ContainerDynExt, SheetDynExt, TagTone, UiDynExt, ghost_accent_btn, ghost_icon_btn, l1_card,
    page_header, pill_tag, row_divider, section_label, section_label_first, segmented_theme,
    select_index, setting_row, sheet_canvas_theme, sheet_card, sheet_inner_theme,
    vertical_row_divider,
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
    let received = state
        .ctx_mgr
        .scan_rx
        .as_ref()
        .and_then(|rx| rx.try_recv().ok());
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

pub fn render_header(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    poll_async_scan(state);
    let ctx_enabled = cfg_map(|c| c.ctx_menu_enabled);
    let master_disabled = !ctx_enabled;

    ui.column().w_fill().gap(10.0).body(|ui| {
        // ---- Top header: Title only (no global master switch conflict) -----
        page_header(ui, p, &t_pub("page_ctx"), |_| {});

        // ---- Sub-toolbar: 4 Segmented tabs + contextual right actions ------
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .body(|ui| {
                let seg_th = segmented_theme(ui, p);
                ui.with_theme_body(seg_th, |ui| {
                    if ui.segmented(&mut state.ctx_tab).small().children(|g| {
                        g.item(CtxSubTab::Manage, t_pub("ctx_tab_manage"));
                        g.item(CtxSubTab::Enhance, t_pub("ctx_tab_enhance"));
                        g.item(CtxSubTab::Rules, t_pub("ctx_tab_rules"));
                        g.item(CtxSubTab::Options, t_pub("ctx_tab_options"));
                    }) {
                        state.reset_scroll = true;
                    }
                });

                match state.ctx_tab {
                    CtxSubTab::Manage => {
                        let modified_count = count_modified_entries(state);
                        let busy = state.ctx_mgr.op_busy;
                        ui.row().items_center().gap(6.0).body(|ui| {
                            if modified_count > 0 {
                                let mut restore_btn = ui
                                    .button(t_args(
                                        "ctxm_restore_all",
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
                            let mut refresh_btn = ui
                                .button(t_pub("ctxm_rescan"))
                                .outline()
                                .small()
                                .icon(IconName::Refresh)
                                .icon_only()
                                .tooltip(t_pub("ctxm_rescan"));
                            if state.ctx_mgr.scanning || busy {
                                refresh_btn = refresh_btn.disabled(true);
                            }
                            if refresh_btn.clicked() && !state.ctx_mgr.scanning && !busy {
                                start_async_scan(state, true);
                            }
                        });
                    }
                    CtxSubTab::Enhance | CtxSubTab::Options => {}
                    CtxSubTab::Rules => {
                        let mut actions = ui.row().items_center().gap(6.0);
                        if master_disabled {
                            actions = actions.disabled(true);
                        }
                        actions.body(|ui| {
                            if ui
                                .button(t_pub("ctx_add_separator"))
                                .outline()
                                .small()
                                .tooltip(t_pub("tip_ctx_add_separator"))
                                .clicked()
                            {
                                let base =
                                    crate::runtime::lock(&crate::ctx::exec::CTX_RULES).clone();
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
                                    if let Err(err) = crate::runtime::save_ctx_rules(&base, &next) {
                                        state.toast(ToastKind::Error, err.message());
                                    }
                                }
                            }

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
                                });
                        });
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
                .outline()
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

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let cfg = cfg_map(Clone::clone);
    let master_disabled = !cfg.ctx_menu_enabled;

    ui.column().w_fill().body(|ui| match state.ctx_tab {
        CtxSubTab::Manage => render_manage_tab(ui, p, state),
        CtxSubTab::Enhance => render_enhance_tab(ui, p, state, &cfg, master_disabled),
        CtxSubTab::Rules => {
            if master_disabled {
                render_paused_banner(ui, p, state);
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
        CtxSubTab::Options => render_options_tab(ui, p, state, &cfg, master_disabled),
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
        let mut to_move: Option<(usize, isize)> = None;
        let mut to_del: Option<usize> = None;
        let mut to_toggle: Option<(usize, bool)> = None;
        let mut to_edit: Option<core_ctx::CtxRule> = None;

        for (idx, rule) in rules.iter().enumerate() {
            if idx > 0 {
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
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .gap(8.0)
                    .pl(3.0)
                    .pr(12.0)
                    .py(3.0)
                    .body(|ui| {
                        let mut info_col = ui
                            .column()
                            .w(Sizing::FILL)
                            .gap(2.0)
                            .px(9.0)
                            .py(7.0)
                            .rounded(R_ROW);
                        if !master_disabled {
                            info_col = info_col
                                .hover(move |s| s.bg(p.row_hover))
                                .active(move |s| s.bg(p.row_active));
                        }
                        let info_resp = info_col.body_with_response(|ui| {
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
                            if ui.switch(&mut enabled, "").changed() {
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
    }

    // ---- Card 1: Files & Text (4 items) ------------------------------------
    section_label_first(ui, p, &t_pub("ctx_enh_sec_files"));
    l1_card(ui, p, |ui| {
        let mut copy_on = cfg.ctx_copy_enabled;
        setting_row(
            ui,
            p,
            &t_pub("settings_ctx_copy"),
            Some(&t_pub("ctx_copy_sub")),
            master_disabled,
            |ui| {
                if ui.switch(&mut copy_on, "").changed() {
                    toggle_enh_flag(state, |c| c.ctx_copy_enabled = copy_on);
                }
            },
        );

        row_divider(ui, p);
        let mut copy_content = cfg.ctx_enh_copy_content;
        setting_row(
            ui,
            p,
            &t_pub("ctx_enh_copy_content_title"),
            Some(&t_pub("ctx_enh_copy_content_sub")),
            master_disabled,
            |ui| {
                if ui.switch(&mut copy_content, "").changed() {
                    toggle_enh_flag(state, |c| c.ctx_enh_copy_content = copy_content);
                }
            },
        );

        row_divider(ui, p);
        let mut file_hash = cfg.ctx_enh_file_hash;
        setting_row(
            ui,
            p,
            &t_pub("ctx_enh_file_hash_title"),
            Some(&t_pub("ctx_enh_file_hash_sub")),
            master_disabled,
            |ui| {
                if ui.switch(&mut file_hash, "").changed() {
                    toggle_enh_flag(state, |c| c.ctx_enh_file_hash = file_hash);
                }
            },
        );

        row_divider(ui, p);
        let mut perm_delete = cfg.ctx_enh_perm_delete;
        setting_row(
            ui,
            p,
            &t_pub("ctx_enh_perm_delete_title"),
            Some(&t_pub("ctx_enh_perm_delete_sub")),
            master_disabled,
            |ui| {
                if ui.switch(&mut perm_delete, "").changed() {
                    toggle_enh_flag(state, |c| c.ctx_enh_perm_delete = perm_delete);
                }
            },
        );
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
        setting_row(
            ui,
            p,
            &t_pub("ctx_enh_open_terminal_title"),
            Some(&t_pub("ctx_enh_open_terminal_sub")),
            master_disabled,
            |ui| {
                if ui.switch(&mut open_term, "").changed() {
                    toggle_enh_flag(state, |c| c.ctx_enh_open_terminal = open_term);
                }
            },
        );

        row_divider(ui, p);
        let mut open_admin = cfg.ctx_enh_open_admin_terminal;
        setting_row(
            ui,
            p,
            &t_pub("ctx_enh_open_admin_terminal_title"),
            Some(&t_pub("ctx_enh_open_admin_terminal_sub")),
            master_disabled,
            |ui| {
                if ui.switch(&mut open_admin, "").changed() {
                    toggle_enh_flag(state, |c| c.ctx_enh_open_admin_terminal = open_admin);
                }
            },
        );
    });

    // ---- Card 3: System & Permissions (3 items) ----------------------------
    section_label(ui, p, &t_pub("ctx_enh_sec_system"));
    l1_card(ui, p, |ui| {
        let mut take_own = cfg.ctx_enh_take_ownership;
        setting_row(
            ui,
            p,
            &t_pub("ctx_enh_take_ownership_title"),
            Some(&t_pub("ctx_enh_take_ownership_sub")),
            master_disabled,
            |ui| {
                if ui.switch(&mut take_own, "").changed() {
                    toggle_enh_flag(state, |c| c.ctx_enh_take_ownership = take_own);
                }
            },
        );

        row_divider(ui, p);
        let mut toggle_hid = cfg.ctx_enh_toggle_hidden;
        setting_row(
            ui,
            p,
            &t_pub("ctx_enh_toggle_hidden_title"),
            Some(&t_pub("ctx_enh_toggle_hidden_sub")),
            master_disabled,
            |ui| {
                if ui.switch(&mut toggle_hid, "").changed() {
                    toggle_enh_flag(state, |c| c.ctx_enh_toggle_hidden = toggle_hid);
                }
            },
        );

        row_divider(ui, p);
        let mut reg_dll = cfg.ctx_enh_reg_dll;
        setting_row(
            ui,
            p,
            &t_pub("ctx_enh_reg_dll_title"),
            Some(&t_pub("ctx_enh_reg_dll_sub")),
            master_disabled,
            |ui| {
                if ui.switch(&mut reg_dll, "").changed() {
                    toggle_enh_flag(state, |c| c.ctx_enh_reg_dll = reg_dll);
                }
            },
        );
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
        setting_row(
            ui,
            p,
            &t_pub("ctx_opt_enable_custom"),
            Some(&t_pub("ctx_opt_enable_custom_sub")),
            false,
            |ui| {
                if ui.switch(&mut enabled, "").changed() {
                    if let Err(err) = crate::edit_config(|c| c.ctx_menu_enabled = enabled) {
                        state.toast(ToastKind::Error, err);
                    } else {
                        crate::ctx::menu::sync("master-toggle");
                        crate::refresh_status();
                    }
                }
            },
        );

        row_divider(ui, p);
        let mut grouped = cfg.ctx_menu_grouped;
        setting_row(
            ui,
            p,
            &t_pub("ctx_submenu_label"),
            Some(&t_pub("ctx_submenu_sub")),
            master_disabled,
            |ui| {
                if ui.switch(&mut grouped, "").changed() {
                    if let Err(err) = crate::edit_config(|c| c.ctx_menu_grouped = grouped) {
                        state.toast(ToastKind::Error, err);
                    } else {
                        crate::ctx::menu::sync("grouped");
                    }
                }
            },
        );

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
            setting_row(ui, p, &t_pub("ctx_win11_switch"), Some(&sub), busy, |ui| {
                if ui
                    .switch(&mut classic_on, "")
                    .tooltip(t_pub("tip_ctx_win11"))
                    .changed()
                {
                    state.open_confirm(ConfirmModal::Win11ClassicToggle(classic_on));
                }
            });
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
    let Some(idx) = state.ctx_mgr.items.iter().position(|e| e.id == id) else {
        return;
    };
    let entry = state.ctx_mgr.items[idx].clone();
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
            if let Some(slot) = state.ctx_mgr.items.get_mut(idx) {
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
        let Some(entry) = state.ctx_mgr.items.iter().find(|e| e.id == id).cloned() else {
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

/// Renders a multi-line monospace path box where each wrapped line is its own
/// `ui.text(...)` node so `cpui` measures exact multi-line height without vertical
/// clipping or horizontal overflow.
fn render_mono_path_box(ui: &mut Ui<'_>, p: &CandyPalette, wrapped: &str, radius: f32) {
    ui.column()
        .w_fill()
        .overflow_hidden()
        .bg(p.l2)
        .border(1.0, p.outline)
        .rounded(radius)
        .px(10.0)
        .py(8.0)
        .gap(2.0)
        .body(|ui| {
            for line in wrapped.lines() {
                ui.text(line)
                    .mono()
                    .text_size(FS_SUB)
                    .text_color(p.text2)
                    .truncate();
            }
        });
}

fn char_mono_cols(ch: char) -> usize {
    if ch.is_ascii() { 1 } else { 2 }
}

/// Wraps long Windows registry paths or commands at `\` or `/` boundaries so
/// monospace path boxes never overflow horizontally inside the 404px sheet.
fn wrap_win_path(raw: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    let mut line_len = 0usize;
    let mut token = String::new();
    let flush_token = |out: &mut String, line_len: &mut usize, tok: &mut String| {
        if tok.is_empty() {
            return;
        }
        let tlen: usize = tok.chars().map(char_mono_cols).sum();
        if *line_len > 0 && *line_len + tlen > max_chars {
            out.push('\n');
            *line_len = 0;
        }
        if tlen > max_chars {
            for ch in tok.chars() {
                let cw = char_mono_cols(ch);
                if *line_len > 0 && *line_len + cw > max_chars {
                    out.push('\n');
                    *line_len = 0;
                }
                out.push(ch);
                *line_len += cw;
            }
        } else {
            out.push_str(tok);
            *line_len += tlen;
        }
        tok.clear();
    };
    for ch in raw.chars() {
        token.push(ch);
        if matches!(ch, '\\' | '/' | ' ') {
            flush_token(&mut out, &mut line_len, &mut token);
        }
    }
    flush_token(&mut out, &mut line_len, &mut token);
    out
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
    if let Some(bmp) = entry.icon.as_ref() {
        // Normal icons render directly at `box_px` with no outer box/border.
        // Only strictly monochrome white-on-light or black-on-dark glyphs receive a contrasting badge.
        let need_dark_badge = !p.dark && entry.icon_light_glyph;
        let need_light_badge = p.dark && entry.icon_dark_glyph;
        if need_dark_badge || need_light_badge {
            let bg = if need_dark_badge {
                cpui::Color::hex(0x232B3A)
            } else {
                cpui::Color::hex(0xE6ECF5)
            };
            ui.row()
                .w(box_px)
                .h(box_px)
                .items_center()
                .justify_center()
                .bg(bg)
                .rounded(6.0)
                .body(|ui| {
                    ui.image(bmp).size(glyph_px, glyph_px);
                });
        } else {
            ui.row()
                .w(box_px)
                .h(box_px)
                .items_center()
                .justify_center()
                .body(|ui| {
                    ui.image(bmp).size(box_px, box_px);
                });
        }
    } else {
        // Explicit surface + 1px outline keeps fallback icon well visible even on row hover.
        ui.row()
            .w(box_px)
            .h(box_px)
            .items_center()
            .justify_center()
            .bg(if p.dark { p.l2 } else { p.l1 })
            .border(1.0, p.outline)
            .rounded(6.0)
            .body(|ui| {
                ui.icon(fallback_entry_icon(entry.kind))
                    .size(glyph_px * 0.78)
                    .text_color(p.text3);
            });
    }
}

fn render_manage_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.ctx_mgr.loaded && !state.ctx_mgr.scanning {
        start_async_scan(state, false);
    }

    // ---- Sticky HKLM Batch Queue Banner ------------------------------------
    let pending_len = state.ctx_mgr.pending_hklm.len();
    let show_hklm = pending_len > 0;
    let mut display_pending = 1usize;
    ui.local_mut(
        "ctxm_hklm_last_n",
        || 1usize,
        |cached| {
            if pending_len > 0 {
                *cached = pending_len;
            }
            display_pending = *cached;
        },
    );
    let hklm_t = ui.animate_with(
        "ctxm_hklm_banner_t",
        if show_hklm { 1.0 } else { 0.0 },
        crate::ui::decel(if show_hklm { 0.16 } else { 0.12 }, state.reduced_motion),
    );
    if hklm_t > 0.01 {
        let x = ((hklm_t - 0.55) / 0.45).clamp(0.0, 1.0);
        let reveal = x * x * (3.0 - 2.0 * x);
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
        let mut wrap = ui.column().w_fill().mb(10.0 * hklm_t).opacity(reveal);
        if hklm_t < 0.999 {
            wrap = wrap.h(46.0 * hklm_t).overflow_hidden();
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
                .py(8.0)
                .body(|ui| {
                    ui.text(t_args("ctxm_hklm_banner", &[&display_pending.to_string()]))
                        .w(Sizing::FILL)
                        .text_size(FS_SUB)
                        .font_medium()
                        .tabular_nums(true)
                        .text_color(fg);
                    ui.row().items_center().gap(6.0).body(|ui| {
                        let busy = state.ctx_mgr.op_busy;
                        let mut discard_btn =
                            ui.button(t_pub("ctxm_discard_hklm")).outline().small();
                        if busy {
                            discard_btn = discard_btn.disabled(true);
                        }
                        if discard_btn.clicked() && !busy && show_hklm {
                            state.ctx_mgr.pending_hklm.clear();
                        }
                        let mut apply_btn = ui
                            .button(t_args("ctxm_apply_hklm", &[&display_pending.to_string()]))
                            .primary()
                            .small();
                        if busy {
                            apply_btn = apply_btn.disabled(true);
                        }
                        if apply_btn.clicked() && !busy && show_hklm {
                            state.open_confirm(ConfirmModal::ApplyPendingHklm);
                        }
                    });
                });
        });
    }

    // ---- Explorer Refresh Notice Banner ------------------------------------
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

    // ---- Compact Single-Row Filter Bar -------------------------------------
    let scene_labels: Vec<String> = SceneFilter::ALL.iter().map(|&s| scene_label(s)).collect();
    let scene_refs: Vec<&str> = scene_labels.iter().map(String::as_str).collect();
    let scene_idx = SceneFilter::ALL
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
    let filter_refs: Vec<&str> = filter_labels.iter().map(String::as_str).collect();
    let filter_idx = view_filters
        .iter()
        .position(|&f| f == state.ctx_mgr.view_filter)
        .unwrap_or(0);

    let q_lower = state.ctx_mgr.query.trim().to_lowercase();
    let filtered_indices: Vec<usize> = state
        .ctx_mgr
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            if state.ctx_mgr.scene != SceneFilter::All
                && !item.scenes.contains(&state.ctx_mgr.scene)
            {
                return false;
            }
            let (eff_mode, eff_title, _) = effective_entry_state(item, &state.ctx_mgr.pending_hklm);
            match state.ctx_mgr.view_filter {
                CtxViewFilter::ThirdParty if item.is_builtin => return false,
                CtxViewFilter::Modern if item.kind != EntryKind::Modern => return false,
                CtxViewFilter::Disabled if eff_mode != DisplayMode::Disabled => return false,
                CtxViewFilter::Broken if !item.broken => return false,
                _ => {}
            }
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

    ui.row()
        .w_fill()
        .items_center()
        .gap(6.0)
        .mb(10.0)
        .body(|ui| {
            if let Some(next) = select_index(
                ui,
                scene_idx,
                &scene_refs,
                Sizing::Fixed(W_CTRL_SM),
                false,
                None,
            ) {
                state.ctx_mgr.scene = SceneFilter::ALL[next];
            }
            if let Some(next) = select_index(
                ui,
                filter_idx,
                &filter_refs,
                Sizing::Fixed(W_CTRL_SM),
                false,
                None,
            ) {
                state.ctx_mgr.view_filter = view_filters[next];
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
            ui.text(t_args("ctxm_count", &[&filtered_indices.len().to_string()]))
                .text_size(FS_SUB)
                .tabular_nums(true)
                .text_color(p.text3);
        });

    // ---- Entries L1 Card ---------------------------------------------------
    let mut to_open: Option<(String, String)> = None;
    let mut to_toggle: Option<(String, DisplayMode)> = None;

    l1_card(ui, p, |ui| {
        if state.ctx_mgr.scanning && state.ctx_mgr.items.is_empty() {
            ui.column()
                .w_fill()
                .py(36.0)
                .items_center()
                .gap(8.0)
                .body(|ui| {
                    ui.icon(IconName::Refresh).size(20.0).text_color(p.text3);
                    ui.text(t_pub("ctxm_scanning"))
                        .text_size(FS_SUB)
                        .text_color(p.text2);
                });
            return;
        }
        if filtered_indices.is_empty() {
            let only_search = !state.ctx_mgr.query.trim().is_empty()
                && state.ctx_mgr.scene == SceneFilter::All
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
                        .empty(t_pub("ctxm_empty_title"))
                        .icon(IconName::Search)
                        .description(t_pub("ctxm_empty_sub"));
                    drop(e);
                    if ui.button(reset_lbl).small().clicked() {
                        if only_search {
                            state.ctx_mgr.query.clear();
                        } else {
                            state.ctx_mgr.scene = SceneFilter::All;
                            state.ctx_mgr.view_filter = CtxViewFilter::All;
                            state.ctx_mgr.query.clear();
                        }
                    }
                });
            return;
        }

        for (pos, &idx) in filtered_indices.iter().enumerate() {
            if pos > 0 {
                row_divider(ui, p);
            }
            let item = &state.ctx_mgr.items[idx];
            let (eff_mode, eff_title, is_queued) =
                effective_entry_state(item, &state.ctx_mgr.pending_hklm);
            let scenes_txt: String = item
                .scenes
                .iter()
                .map(|&s| scene_label(s))
                .collect::<Vec<_>>()
                .join(" / ");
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
                        .hover(move |s| s.bg(p.row_hover))
                        .active(move |s| s.bg(p.row_active))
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
                        sw_changed = ui.switch(&mut on, "").changed();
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
    let Some(entry) = state.ctx_mgr.items.iter().find(|e| e.id == sel_id).cloned() else {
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
