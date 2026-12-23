use super::*;

fn scope_label(scope: &str) -> String {
    SCOPES
        .iter()
        .find(|(k, _)| *k == scope)
        .map(|(_, lk)| t_pub(*lk))
        .unwrap_or_else(|| scope.to_string())
}

pub(super) fn render_rules_list(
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
                        format!("{} {total_cnt}", t_pub(MsgKey::CtxmFilterAll)),
                        true,
                    ),
                    (
                        1,
                        format!("{} {enabled_cnt}", t_pub(MsgKey::StartupStatusEnabled)),
                        true,
                    ),
                    (
                        2,
                        format!("{} {disabled_cnt}", t_pub(MsgKey::StartupStatusDisabled)),
                        disabled_cnt > 0 || state.ctx_rules_filter_idx == 2,
                    ),
                    (
                        3,
                        format!("{} {sep_cnt}", t_pub(MsgKey::CtxSepBadge)),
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
            let empty = t_pub(MsgKey::CtxManagerEmpty);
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
                            if ui
                                .button(t_pub(MsgKey::CtxPresetOpenWith))
                                .small()
                                .clicked()
                            {
                                state.open_ctx_drawer(None, crate::ctx::preset_rule(0));
                            }
                            if ui
                                .button(t_pub(MsgKey::CtxPresetTerminal))
                                .small()
                                .clicked()
                            {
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
            ui.empty(t_pub(MsgKey::CtxRulesFilterEmpty))
                .icon(IconName::Menu)
                .body(|ui| {
                    if ui.button(t_pub(MsgKey::BtnClearFilters)).small().clicked() {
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
                        pill_tag(ui, p, &t_pub(MsgKey::CtxSepBadge), TagTone::Neutral);
                        ui.row().w(Sizing::FILL).body(|ui| {
                            ui.separator();
                        });
                        ui.row().items_center().gap(2.0).body(|ui| {
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::ChevronUp,
                                &t_pub(MsgKey::CtxUpShort),
                                false,
                                is_first && !master_disabled,
                            ) {
                                to_move = Some((idx, -1));
                            }
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::ChevronDown,
                                &t_pub(MsgKey::CtxDownShort),
                                false,
                                is_last && !master_disabled,
                            ) {
                                to_move = Some((idx, 1));
                            }
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::Trash,
                                &t_pub(MsgKey::CtxDelete),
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
                                AppIconStyle::outlined(p, IconName::Terminal, 28.0, 16.0),
                            );
                            ui.column().w(Sizing::FILL).gap(2.0).body(|ui| {
                                ui.row().items_center().gap(7.0).body(|ui| {
                                    let mut t_el = ui
                                        .text(&rule.title)
                                        .text_size(FS_BODY)
                                        .font_medium()
                                        .text_color(p.text1)
                                        .truncate();
                                    if text_display_cols(&rule.title) >= 18 {
                                        t_el = t_el.tooltip(&rule.title);
                                    }
                                    drop(t_el);
                                    pill_tag(ui, p, &scope_label(&rule.scope), TagTone::Neutral);
                                });
                                let cmd_trimmed = cmd_line.trim();
                                let mut c_el = ui
                                    .text(cmd_trimmed)
                                    .mono()
                                    .text_size(FS_SUB)
                                    .text_color(p.text2)
                                    .truncate();
                                if text_display_cols(cmd_trimmed) >= 24 {
                                    c_el = c_el.tooltip(cmd_trimmed);
                                }
                                drop(c_el);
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
                                &t_pub(MsgKey::CtxUpShort),
                                false,
                                is_first && !master_disabled,
                            ) {
                                to_move = Some((idx, -1));
                            }
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::ChevronDown,
                                &t_pub(MsgKey::CtxDownShort),
                                false,
                                is_last && !master_disabled,
                            ) {
                                to_move = Some((idx, 1));
                            }
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::Trash,
                                &t_pub(MsgKey::CtxDelete),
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
                t_pub(MsgKey::ToastSepDeleted)
            } else {
                t_args(MsgKey::ToastCtxDeleted, &[&removed.title])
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
            drawer.draft.title = t_args(MsgKey::CtxDefaultRuleTitle, &[&stem.to_string_lossy()]);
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
                        let title = if drawer.editing_id.is_some() {
                            t_pub(MsgKey::CtxFormSavedTitle)
                        } else {
                            t_pub(MsgKey::CtxFormNewTitle)
                        };
                        if drawer_header(ui, p, &title) {
                            request_close = true;
                        }

                        let scope_labels: Vec<String> =
                            SCOPES.iter().map(|(_, lk)| t_pub(*lk)).collect();
                        let scope_refs: Vec<&str> =
                            scope_labels.iter().map(String::as_str).collect();
                        const SEL_MODES: [core_ctx::SelectionMode; 3] = [
                            core_ctx::SelectionMode::Single,
                            core_ctx::SelectionMode::Each,
                            core_ctx::SelectionMode::Together,
                        ];
                        let sel_labels = [
                            t_pub(MsgKey::CtxSelectionSingle),
                            t_pub(MsgKey::CtxSelectionEach),
                            t_pub(MsgKey::CtxSelectionTogether),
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
                                sheet_card(ui, p, &t_pub(MsgKey::CtxFormTitle), |ui| {
                                    ui.column().w_fill().gap(4.0).body(|ui| {
                                        ui.text(t_pub(MsgKey::CtxFieldTitle))
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text2);
                                        if ui
                                            .text_input(&mut drawer.draft.title)
                                            .small()
                                            .w_fill()
                                            .max_length(64)
                                            .placeholder(t_pub(MsgKey::CtxTitlePlaceholder))
                                            .changed()
                                        {
                                            drawer.error = None;
                                        }
                                    });

                                    ui.column().w_fill().gap(4.0).body(|ui| {
                                        ui.text(t_pub(MsgKey::CtxFieldProgram))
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
                                                .placeholder(t_pub(MsgKey::CtxProgramPlaceholder))
                                                .changed()
                                            {
                                                drawer.error = None;
                                            }
                                            let browse_prog_tip = t_pub(MsgKey::CtxBrowseTitle);
                                            if outline_icon_btn(
                                                ui,
                                                IconName::Folder,
                                                &browse_prog_tip,
                                                false,
                                            ) {
                                                pending_dialog = Some(1);
                                            }
                                        });
                                    });

                                    ui.grid_cols(2).w_fill().gap(8.0).body(|ui| {
                                        ui.column().w_fill().gap(4.0).body(|ui| {
                                            ui.text(t_pub(MsgKey::CtxFieldArgs))
                                                .text_size(FS_SUB)
                                                .font_medium()
                                                .text_color(p.text2);
                                            if ui
                                                .text_input(&mut drawer.draft.args)
                                                .small()
                                                .mono()
                                                .w_fill()
                                                .max_length(512)
                                                .placeholder(t_pub(MsgKey::CtxCueArgs))
                                                .tooltip(t_pub(MsgKey::TipCtxFArgs))
                                                .changed()
                                            {
                                                drawer.error = None;
                                            }
                                        });
                                        ui.column().w_fill().gap(4.0).body(|ui| {
                                            ui.text(t_pub(MsgKey::CtxFieldScope))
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
                                let preview = t_args(
                                    MsgKey::CtxLivePreviewLine,
                                    &[&crate::ctx::preview_command(&drawer.draft)],
                                );
                                render_mono_path_box(
                                    ui,
                                    p,
                                    &preview,
                                    crate::ui::widgets::MONO_PATH_COLS_SHEET,
                                    R_SHEET_CARD,
                                );

                                // ---- Collapsible Advanced Options --------------
                                ui.column().w_fill().gap(6.0).body(|ui| {
                                    let toggle_clicked = ui
                                        .row()
                                        .w_fill()
                                        .items_center()
                                        .gap(6.0)
                                        .px(8.0)
                                        .py(5.0)
                                        .rounded(R_ROW)
                                        .row_interactive(p)
                                        .body_with_response(|ui| {
                                            ui.icon(if drawer.advanced_open {
                                                IconName::ChevronDown
                                            } else {
                                                IconName::ChevronRight
                                            })
                                            .size(13.0)
                                            .text_color(p.text3);
                                            let adv_lbl = t_pub(MsgKey::CtxAdvSummary);
                                            let mut lbl_el = ui
                                                .text(&adv_lbl)
                                                .w(Sizing::FILL)
                                                .text_size(FS_CTRL)
                                                .font_medium()
                                                .text_color(p.text2)
                                                .truncate();
                                            if text_display_cols(&adv_lbl) >= 18 {
                                                lbl_el = lbl_el.tooltip(&adv_lbl);
                                            }
                                            drop(lbl_el);
                                        })
                                        .clicked();
                                    if toggle_clicked {
                                        drawer.advanced_open = !drawer.advanced_open;
                                    }
                                    if drawer.advanced_open {
                                        sheet_card(ui, p, "", |ui| {
                                            ui.grid_cols(2).w_fill().gap(8.0).body(|ui| {
                                                ui.column().w_fill().gap(4.0).body(|ui| {
                                                    ui.text(t_pub(MsgKey::CtxFieldMatch))
                                                        .text_size(FS_SUB)
                                                        .font_medium()
                                                        .text_color(p.text2);
                                                    if ui
                                                        .text_input(&mut drawer.match_text)
                                                        .small()
                                                        .mono()
                                                        .w_fill()
                                                        .max_length(256)
                                                        .placeholder(t_pub(MsgKey::CtxCueMatch))
                                                        .tooltip(t_pub(MsgKey::TipCtxFMatch))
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
                                                    ui.text(t_pub(MsgKey::CtxSelectionMode))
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
                                                        Some(&t_pub(MsgKey::TipCtxSelection)),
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
                                                        ui.text(t_pub(MsgKey::CtxTogetherArgsHint))
                                                            .text_size(FS_SUB)
                                                            .text_color(p.warning);
                                                        if ui
                                                            .button(t_pub(MsgKey::CtxUseBatchArgs))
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
                                                ui.text(t_pub(MsgKey::CtxFieldIcon))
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
                                                                MsgKey::CtxIconPlaceholder,
                                                            ));
                                                        let browse_icon_tip =
                                                            t_pub(MsgKey::CtxBrowseIconTitle);
                                                        if outline_icon_btn(
                                                            ui,
                                                            IconName::Folder,
                                                            &browse_icon_tip,
                                                            false,
                                                        ) {
                                                            pending_dialog = Some(2);
                                                        }
                                                    },
                                                );
                                            });

                                            ui.column().w_fill().gap(4.0).body(|ui| {
                                                ui.text(t_pub(MsgKey::CtxWorkingDir))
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
                                                            MsgKey::CtxWorkdirPlaceholder,
                                                        ));
                                                        let browse_work_tip =
                                                            t_pub(MsgKey::CtxBrowseWorkTitle);
                                                        if outline_icon_btn(
                                                            ui,
                                                            IconName::Folder,
                                                            &browse_work_tip,
                                                            false,
                                                        ) {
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
                                                    ui.text(t_pub(MsgKey::CtxConsoleLabel))
                                                        .text_size(FS_CTRL)
                                                        .font_medium()
                                                        .text_color(p.text1);
                                                    ui.switch(&mut drawer.draft.hidden_console, "")
                                                        .min_h(28.0)
                                                        .tooltip(t_pub(MsgKey::TipCtxFConsole));
                                                });
                                        });
                                    }
                                });
                            });

                        // Validation error docked ABOVE the fixed footer!
                        if let Some(err) = &drawer.error {
                            drawer_error_dock(ui, err);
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
                                    .button(t_pub(MsgKey::CommonCancel))
                                    .outline()
                                    .small()
                                    .clicked()
                                {
                                    request_close = true;
                                }
                                if ui
                                    .button(t_pub(MsgKey::CommonSave))
                                    .primary()
                                    .small()
                                    .clicked()
                                {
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
                    .title(t_pub(MsgKey::CtxBrowseTitle))
                    .filter(
                        t_pub(MsgKey::CtxFilterPrograms),
                        &["exe", "bat", "cmd", "py", "pyw"],
                    );
                ui.show_file_dialog("ctx_browse_program", dlg);
            }
            2 => {
                let dlg = FileDialog::open_file()
                    .title(t_pub(MsgKey::CtxBrowseIconTitle))
                    .filter(t_pub(MsgKey::CtxFilterIcons), &["ico", "exe", "dll"]);
                ui.show_file_dialog("ctx_browse_icon", dlg);
            }
            _ => {
                let dlg = FileDialog::open_folder().title(t_pub(MsgKey::CtxBrowseWorkTitle));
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
            Some(t_pub(MsgKey::CtxIssueTitle))
        } else if rule.command.is_empty() {
            Some(t_pub(MsgKey::CtxIssueProgram))
        } else if rule.selection_mode == core_ctx::SelectionMode::Together
            && !rule.args.split_whitespace().any(|tok| tok == "%*")
        {
            Some(t_pub(MsgKey::CtxIssueArgs))
        } else if !drawer.match_text.trim().is_empty() && rule.patterns.is_empty() {
            Some(t_pub(MsgKey::CtxIssuePattern))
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
                        MsgKey::CtxIssueLimit,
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
