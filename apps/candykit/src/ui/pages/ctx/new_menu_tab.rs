use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use super::*;

#[derive(Default)]
struct NewMenuFilterCache {
    valid: bool,
    version: u64,
    pending_hash: u64,
    query: String,
    filter: Option<NewMenuFilter>,
    total_cnt: usize,
    sys_cnt: usize,
    custom_cnt: usize,
    dis_cnt: usize,
    filtered: Vec<usize>,
}

thread_local! {
    static NEW_MENU_FILTER_CACHE: RefCell<NewMenuFilterCache> = RefCell::new(NewMenuFilterCache::default());
}

fn pending_hklm_hash(state: &UiState) -> u64 {
    let mut h = DefaultHasher::new();
    state.ctx_mgr.pending_hklm.len().hash(&mut h);
    for patch in &state.ctx_mgr.pending_hklm {
        if patch.is_shell_new {
            patch.id.hash(&mut h);
            (patch.mode as u8).hash(&mut h);
        }
    }
    h.finish()
}

fn ensure_new_menu_cache(state: &UiState, cache: &mut NewMenuFilterCache) {
    let p_hash = pending_hklm_hash(state);
    if cache.valid
        && cache.version == state.ctx_mgr.items_version
        && cache.pending_hash == p_hash
        && cache.filter == Some(state.ctx_mgr.new_filter)
        && cache.query == state.ctx_mgr.new_query
    {
        return;
    }
    let q_low = state.ctx_mgr.new_query.trim().to_lowercase();
    let mut total_cnt = 0usize;
    let mut sys_cnt = 0usize;
    let mut custom_cnt = 0usize;
    let mut dis_cnt = 0usize;
    cache.filtered.clear();
    for (i, it) in state.ctx_mgr.items.iter().enumerate() {
        if it.kind != EntryKind::ShellNew {
            continue;
        }
        total_cnt += 1;
        if it.is_builtin {
            sys_cnt += 1;
        }
        if it.is_custom_shellnew() {
            custom_cnt += 1;
        }
        let (eff_mode, _, _) = effective_entry_state(it, &state.ctx_mgr.pending_hklm);
        if eff_mode == DisplayMode::Disabled {
            dis_cnt += 1;
        }
        match state.ctx_mgr.new_filter {
            NewMenuFilter::All => {}
            NewMenuFilter::System if !it.is_builtin => continue,
            NewMenuFilter::ThirdParty if it.is_builtin || it.is_custom_shellnew() => continue,
            NewMenuFilter::Custom if !it.is_custom_shellnew() => continue,
            NewMenuFilter::Disabled if eff_mode != DisplayMode::Disabled => continue,
            _ => {}
        }
        if !q_low.is_empty() {
            let hit = it.title.to_lowercase().contains(&q_low)
                || it.raw_key.to_lowercase().contains(&q_low)
                || it.publisher.to_lowercase().contains(&q_low)
                || it.file_desc.to_lowercase().contains(&q_low);
            if !hit {
                continue;
            }
        }
        cache.filtered.push(i);
    }
    cache.version = state.ctx_mgr.items_version;
    cache.pending_hash = p_hash;
    cache.query.clone_from(&state.ctx_mgr.new_query);
    cache.filter = Some(state.ctx_mgr.new_filter);
    cache.total_cnt = total_cnt;
    cache.sys_cnt = sys_cnt;
    cache.custom_cnt = custom_cnt;
    cache.dis_cnt = dis_cnt;
    cache.valid = true;
}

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
                .placeholder(crate::t_str(MsgKey::CtxNewSearchPh))
                .small()
                .w(Sizing::FILL);
            let mut restore_btn = ui
                .button(crate::t_str(MsgKey::CtxNewRestoreDefaultBtn))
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

    let (total_cnt, sys_cnt, custom_cnt, dis_cnt) = NEW_MENU_FILTER_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        ensure_new_menu_cache(state, &mut cache);
        (
            cache.total_cnt,
            cache.sys_cnt,
            cache.custom_cnt,
            cache.dis_cnt,
        )
    });
    let third_cnt = total_cnt.saturating_sub(sys_cnt + custom_cnt);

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
                        format!("{} {total_cnt}", crate::t_str(MsgKey::CtxmFilterAll)),
                        true,
                    ),
                    (
                        NewMenuFilter::System,
                        format!("{} {sys_cnt}", crate::t_str(MsgKey::CtxNewFilterSystem)),
                        true,
                    ),
                    (
                        NewMenuFilter::ThirdParty,
                        format!("{} {third_cnt}", crate::t_str(MsgKey::CtxNewFilterThird)),
                        true,
                    ),
                    (
                        NewMenuFilter::Custom,
                        format!("{} {custom_cnt}", crate::t_str(MsgKey::CtxNewFilterCustom)),
                        custom_cnt > 0 || state.ctx_mgr.new_filter == NewMenuFilter::Custom,
                    ),
                    (
                        NewMenuFilter::Disabled,
                        format!("{} {dis_cnt}", crate::t_str(MsgKey::CtxmFilterDisabled)),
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
            ui.text(crate::t_str(MsgKey::CtxNewFolderNote))
                .text_size(FS_META)
                .text_color(p.text3)
                .truncate();
        });

    if state.ctx_mgr.scanning && !state.ctx_mgr.loaded {
        l1_card(ui, p, |ui| {
            loading_state(ui, p, crate::t_str(MsgKey::CtxmScanning));
        });
        return;
    }

    let filtered: Vec<usize> = NEW_MENU_FILTER_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        ensure_new_menu_cache(state, &mut cache);
        cache.filtered.clone()
    });

    if filtered.is_empty() {
        let has_flt =
            !state.ctx_mgr.new_query.is_empty() || state.ctx_mgr.new_filter != NewMenuFilter::All;
        if empty_filter_card(
            ui,
            p,
            IconName::FilePlus,
            crate::t_str(MsgKey::CtxNewEmpty),
            has_flt,
            crate::t_str(MsgKey::BtnClearFilters),
        ) {
            state.ctx_mgr.new_query.clear();
            state.ctx_mgr.new_filter = NewMenuFilter::All;
        }
        return;
    }

    let mut open_id: Option<(String, String)> = None;
    let mut toggle_req: Option<(String, DisplayMode)> = None;
    let mut delete_custom_req: Option<(String, String, bool)> = None;

    const ROW_H: f32 = 52.0;
    l1_virtual_list(
        ui,
        p,
        "list_avail_h:ctx_new_menu",
        filtered.len(),
        ROW_H,
        |ui, pos| {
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
                                        crate::ui::widgets::truncated_text(
                                            ui,
                                            &item.title,
                                            FS_BODY,
                                            p.text1,
                                            true,
                                            false,
                                            18,
                                        );
                                        pill_tag(ui, p, &item.raw_key, TagTone::Neutral);
                                        let (src_lbl, src_tone) = if item.is_builtin {
                                            (t_pub(MsgKey::CtxNewFilterSystem), TagTone::Neutral)
                                        } else if is_custom {
                                            (t_pub(MsgKey::CtxNewFilterCustom), TagTone::Success)
                                        } else {
                                            (t_pub(MsgKey::CtxNewFilterThird), TagTone::Neutral)
                                        };
                                        pill_tag(ui, p, &src_lbl, src_tone);
                                        if is_queued {
                                            let badge = if switch_on {
                                                t_pub(MsgKey::StagePendingEnable)
                                            } else {
                                                t_pub(MsgKey::StagePendingDisable)
                                            };
                                            pill_tag(ui, p, &badge, TagTone::Warning);
                                        }
                                    });
                                    let sub = format!("{} · {}", item.publisher, item.file_desc);
                                    crate::ui::widgets::truncated_text(
                                        ui, &sub, FS_SUB, p.text3, false, false, 24,
                                    );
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
                                    crate::t_str(MsgKey::CtxNewDelCustomTip),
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
        },
    );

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
                    ui.column().fill().body(|ui| {
                        if drawer_header(ui, p, crate::t_str(MsgKey::CtxNewAddTitle)) {
                            request_close = true;
                        }

                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .py(12.0)
                            .pr(10.0)
                            .gap(12.0)
                            .body(|ui| {
                                // Quick presets card
                                sheet_card(ui, p, crate::t_str(MsgKey::CtxNewPresetsLabel), |ui| {
                                    ui.flow().w_fill().gap(6.0).body(|ui| {
                                        for (ext, name_key) in [
                                            (".md", MsgKey::CtxmNewPresetMd),
                                            (".py", MsgKey::CtxmNewPresetPy),
                                            (".yaml", MsgKey::CtxmNewPresetYaml),
                                            (".json", MsgKey::CtxmNewPresetJson),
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
                                                drawer.name = t_pub(name_key);
                                                drawer.error = None;
                                            }
                                        }
                                    });
                                });

                                // Form card
                                sheet_card(ui, p, "", |ui| {
                                    ui.column().w_fill().gap(4.0).body(|ui| {
                                        ui.text(crate::t_str(MsgKey::CtxNewFieldExt))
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
                                        ui.text(crate::t_str(MsgKey::CtxNewFieldName))
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text2);
                                        if ui
                                            .text_input(&mut drawer.name)
                                            .placeholder(crate::t_str(MsgKey::CtxNewFieldNamePh))
                                            .small()
                                            .w_fill()
                                            .changed()
                                        {
                                            drawer.error = None;
                                        }
                                    });
                                    ui.column().w_fill().gap(4.0).body(|ui| {
                                        ui.text(crate::t_str(MsgKey::CtxNewFieldMode))
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text2);
                                        let labels = [
                                            t_pub(MsgKey::CtxNewModeBlank),
                                            t_pub(MsgKey::CtxNewModeTemplate),
                                        ];
                                        let refs = [labels[0].as_str(), labels[1].as_str()];
                                        let idx = usize::from(drawer.use_template);
                                        if let Some(next) =
                                            select_index(ui, idx, &refs, Sizing::FILL, false, None)
                                        {
                                            drawer.use_template = next == 1;
                                            drawer.error = None;
                                        }
                                    });
                                    if drawer.use_template {
                                        ui.column().w_fill().gap(4.0).body(|ui| {
                                            ui.text(crate::t_str(MsgKey::CtxNewFieldTpl))
                                                .text_size(FS_SUB)
                                                .font_medium()
                                                .text_color(p.text2);
                                            ui.row().w_fill().gap(6.0).body(|ui| {
                                                if ui
                                                    .text_input(&mut drawer.template_path)
                                                    .placeholder(crate::t_str(
                                                        MsgKey::CtxNewFieldTplPh,
                                                    ))
                                                    .small()
                                                    .w(Sizing::FILL)
                                                    .changed()
                                                {
                                                    drawer.error = None;
                                                }
                                                if ui
                                                    .button(t_pub(MsgKey::BtnBrowse))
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

                        if let Some(err) = drawer.error.as_deref() {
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
                                let mut save_btn = ui
                                    .button(crate::t_str(MsgKey::CtxNewAddSubmit))
                                    .primary()
                                    .small();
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
        let dlg = FileDialog::open_file().title(t_pub(MsgKey::CtxNewFieldTpl));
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
            d.error = Some(t_pub(MsgKey::CtxNewErrExtEmpty));
        } else if !valid_ext {
            d.error = Some(t_pub(MsgKey::CtxNewErrExtInvalid));
        } else if state
            .ctx_mgr
            .items
            .iter()
            .any(|i| i.kind == EntryKind::ShellNew && i.raw_key.eq_ignore_ascii_case(&ext))
        {
            d.error = Some(t_args(MsgKey::CtxNewErrExtDup, &[&ext]));
        } else if name.is_empty() {
            d.error = Some(t_pub(MsgKey::CtxNewErrNameEmpty));
        } else if d.use_template && tpl.is_empty() {
            d.error = Some(t_pub(MsgKey::CtxNewErrTplEmpty));
        } else {
            let tpl_opt = if d.use_template { Some(tpl) } else { None };
            match crate::ctx::manager::add_custom_shellnew(&ext, &name, tpl_opt.as_deref()) {
                Ok(()) => {
                    d.closing = true;
                    ui.close_dialog("add_new_menu_drawer");
                    start_async_scan(state, false);
                    state.toast(ToastKind::Success, t_args(MsgKey::CtxNewAddDone, &[&ext]));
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

    let sep = t_pub(MsgKey::AutomationDaysSeparator);
    let baseline_list = default_exts.join(&sep);
    let custom_lbl = (!enabled_custom.is_empty()).then(|| {
        t_args(
            MsgKey::CtxNewRestoreKeepCustom,
            &[&enabled_custom.join(&sep)],
        )
    });
    let spec = RestoreDefaultsDialogSpec {
        dialog_id: "restore_new_menu_modal",
        title: t_pub(MsgKey::CtxNewRestoreTitle),
        desc: t_pub(MsgKey::CtxNewRestoreDesc),
        baseline_note: t_args(MsgKey::CtxNewRestoreBaseline, &[&baseline_list]),
        missing_defaults: &missing_or_disabled_defaults,
        defaults_ok_text: t_args(MsgKey::CtxNewRestoreDefaultsOk, &[&baseline_list]),
        default_pills_per_row: 5,
        enabled_third: &enabled_third,
        already_default_text: t_pub(MsgKey::CtxNewRestoreAlreadyDefault),
        custom_checkbox_label: custom_lbl,
        confirm_btn_label: t_pub(MsgKey::CtxNewRestoreConfirmBtn),
        has_changes,
        op_busy: state.ctx_mgr.op_busy,
    };

    let (close_req, confirm_req) =
        render_restore_defaults_dialog(ui, p, &spec, &mut state.ctx_mgr.keep_custom_on_restore);

    if close_req {
        state.ctx_mgr.restore_new_modal_open = false;
        ui.close_dialog("restore_new_menu_modal");
    } else if confirm_req && !state.ctx_mgr.op_busy {
        state.ctx_mgr.restore_new_modal_open = false;
        ui.close_dialog("restore_new_menu_modal");
        let items = state.ctx_mgr.items.clone();
        let keep_custom = state.ctx_mgr.keep_custom_on_restore;
        state.ctx_mgr.op_busy = true;
        crate::app::AppRuntime::global().tasks().spawn_latest(
            crate::ui::pages::ctx::SLOT_CTX_OP,
            move |_token| {
                let result = crate::ctx::manager::restore_default_shellnew(&items, keep_custom);
                crate::ui::state::CtxMgrOpResult::RestoredDefaultNewMenu { result }
            },
        );
    }
}
