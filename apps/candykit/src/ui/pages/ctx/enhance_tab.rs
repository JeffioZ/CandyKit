use super::*;

fn toggle_enh_flag(
    state: &mut UiState,
    mut update: impl FnMut(&mut candykit_core::schema::AppConfig),
) {
    if let Err(err) = crate::edit_config(&mut update) {
        state.toast(ToastKind::Error, err);
    } else {
        crate::ctx::menu::sync("enh-toggle");
        crate::refresh_status();
    }
}

pub(super) fn render_enhance_tab(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    cfg: &candykit_core::schema::AppConfig,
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
        let mut copy_on = cfg.ctx.copy.enabled;
        if setting_switch_row(
            ui,
            p,
            &t_pub("settings_ctx_copy"),
            Some(&t_pub("ctx_copy_sub")),
            master_disabled,
            &mut copy_on,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx.copy.enabled = copy_on);
        }

        row_divider(ui, p);
        let mut copy_content = cfg.ctx.enhance.copy_content;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_copy_content_title"),
            Some(&t_pub("ctx_enh_copy_content_sub")),
            master_disabled,
            &mut copy_content,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx.enhance.copy_content = copy_content);
        }

        row_divider(ui, p);
        let mut file_hash = cfg.ctx.enhance.file_hash;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_file_hash_title"),
            Some(&t_pub("ctx_enh_file_hash_sub")),
            master_disabled,
            &mut file_hash,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx.enhance.file_hash = file_hash);
        }

        row_divider(ui, p);
        let mut perm_delete = cfg.ctx.enhance.perm_delete;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_perm_delete_title"),
            Some(&t_pub("ctx_enh_perm_delete_sub")),
            master_disabled,
            &mut perm_delete,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx.enhance.perm_delete = perm_delete);
        }

        row_divider(ui, p);
        let mut unblock = cfg.ctx.enhance.unblock;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_unblock_title"),
            Some(&t_pub("ctx_enh_unblock_sub")),
            master_disabled,
            &mut unblock,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx.enhance.unblock = unblock);
        }
    });

    // ---- Sub-card: Copy Path Format (dims when Copy Path is off) -----------
    let copy_sub_disabled = master_disabled || !cfg.ctx.copy.enabled;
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
            .position(|k| *k == cfg.ctx.copy.quote.as_str())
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
                ) && let Err(err) = crate::edit_config(|c| {
                    c.ctx.copy.quote =
                        candykit_core::schema::CopyQuote::from_str_lossy(QUOTE_KEYS[next])
                }) {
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
            .position(|k| *k == cfg.ctx.copy.separator.as_str())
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
                ) && let Err(err) = crate::edit_config(|c| {
                    c.ctx.copy.separator =
                        candykit_core::schema::CopySeparator::from_str_lossy(SEP_KEYS[next])
                }) {
                    state.toast(ToastKind::Error, err);
                }
            },
        );
    });

    // ---- Card 2: Folders & Terminal (2 items) ------------------------------
    section_label(ui, p, &t_pub("ctx_enh_sec_terminal"));
    l1_card(ui, p, |ui| {
        let mut open_term = cfg.ctx.enhance.open_terminal;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_open_terminal_title"),
            Some(&t_pub("ctx_enh_open_terminal_sub")),
            master_disabled,
            &mut open_term,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx.enhance.open_terminal = open_term);
        }

        row_divider(ui, p);
        let mut open_admin = cfg.ctx.enhance.open_admin_terminal;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_open_admin_terminal_title"),
            Some(&t_pub("ctx_enh_open_admin_terminal_sub")),
            master_disabled,
            &mut open_admin,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx.enhance.open_admin_terminal = open_admin);
        }

        row_divider(ui, p);
        let mut copy_tree = cfg.ctx.enhance.copy_tree;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_copy_tree_title"),
            Some(&t_pub("ctx_enh_copy_tree_sub")),
            master_disabled,
            &mut copy_tree,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx.enhance.copy_tree = copy_tree);
        }
    });

    // ---- Sub-card: Copy Directory Tree Options (dims when Copy Tree is off) -
    let tree_sub_disabled = master_disabled || !cfg.ctx.enhance.copy_tree;
    section_label(ui, p, &t_pub("ctx_enh_sec_tree_opts"));
    l1_card(ui, p, |ui| {
        let scope_labels = [t_pub("ctx_tree_scope_all"), t_pub("ctx_tree_scope_dirs")];
        let scope_refs = [scope_labels[0].as_str(), scope_labels[1].as_str()];
        let scope_idx = usize::from(cfg.ctx.enhance.tree_dirs_only);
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
                ) && let Err(err) =
                    crate::edit_config(|c| c.ctx.enhance.tree_dirs_only = next == 1)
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
            .position(|&v| v == cfg.ctx.enhance.tree_max_depth)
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
                    crate::edit_config(|c| c.ctx.enhance.tree_max_depth = DEPTH_VALS[next])
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        row_divider(ui, p);
        let mut ignore_noise = cfg.ctx.enhance.tree_ignore_noise;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_tree_ignore_noise_label"),
            Some(&t_pub("ctx_tree_ignore_noise_sub")),
            tree_sub_disabled,
            &mut ignore_noise,
            None,
        ) && let Err(err) =
            crate::edit_config(|c| c.ctx.enhance.tree_ignore_noise = ignore_noise)
        {
            state.toast(ToastKind::Error, err);
        }
    });

    // ---- Card 3: System & Permissions (3 items) ----------------------------
    section_label(ui, p, &t_pub("ctx_enh_sec_system"));
    l1_card(ui, p, |ui| {
        let mut take_own = cfg.ctx.enhance.take_ownership;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_take_ownership_title"),
            Some(&t_pub("ctx_enh_take_ownership_sub")),
            master_disabled,
            &mut take_own,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx.enhance.take_ownership = take_own);
        }

        row_divider(ui, p);
        let mut toggle_hid = cfg.ctx.enhance.toggle_hidden;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_toggle_hidden_title"),
            Some(&t_pub("ctx_enh_toggle_hidden_sub")),
            master_disabled,
            &mut toggle_hid,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx.enhance.toggle_hidden = toggle_hid);
        }

        row_divider(ui, p);
        let mut reg_dll = cfg.ctx.enhance.reg_dll;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_enh_reg_dll_title"),
            Some(&t_pub("ctx_enh_reg_dll_sub")),
            master_disabled,
            &mut reg_dll,
            None,
        ) {
            toggle_enh_flag(state, |c| c.ctx.enhance.reg_dll = reg_dll);
        }
    });
}

pub(super) fn render_options_tab(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    cfg: &candykit_core::schema::AppConfig,
    master_disabled: bool,
) {
    // ---- Card 1: CandyKit Context Menu -------------------------------------
    section_label_first(ui, p, &t_pub("ctx_opt_candy_section"));
    l1_card(ui, p, |ui| {
        let mut enabled = cfg.ctx.enabled;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_opt_enable_custom"),
            Some(&t_pub("ctx_opt_enable_custom_sub")),
            false,
            &mut enabled,
            None,
        ) {
            if let Err(err) = crate::edit_config(|c| c.ctx.enabled = enabled) {
                state.toast(ToastKind::Error, err);
            } else {
                crate::ctx::menu::sync("master-toggle");
                crate::refresh_status();
            }
        }

        row_divider(ui, p);
        let mut grouped = cfg.ctx.grouped;
        if setting_switch_row(
            ui,
            p,
            &t_pub("ctx_submenu_label"),
            Some(&t_pub("ctx_submenu_sub")),
            master_disabled,
            &mut grouped,
            None,
        ) {
            if let Err(err) = crate::edit_config(|c| c.ctx.grouped = grouped) {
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

pub fn render_options_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.ctx_mgr.options_drawer_open {
        return;
    }
    if ui.dialog_dismissed("ctx_options_drawer") {
        state.ctx_mgr.options_drawer_open = false;
        return;
    }
    let cfg = cfg_map(Clone::clone);
    let master_disabled = !cfg.ctx.enabled;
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
