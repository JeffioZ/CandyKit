use super::*;

pub(super) fn render_new_menu_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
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
                .icon(IconName::FilePlus)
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
                                    render_entry_icon_well(ui, p, item, 28.0, 16.0);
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
