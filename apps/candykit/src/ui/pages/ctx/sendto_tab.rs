use std::cell::RefCell;

use super::*;

#[derive(Default)]
struct SendtoFilterCache {
    valid: bool,
    version: u64,
    query: String,
    filter: Option<NewMenuFilter>,
    total_cnt: usize,
    sys_cnt: usize,
    custom_cnt: usize,
    dis_cnt: usize,
    broken_cnt: usize,
    filtered: Vec<usize>,
}

thread_local! {
    static SENDTO_FILTER_CACHE: RefCell<SendtoFilterCache> = RefCell::new(SendtoFilterCache::default());
}

fn ensure_sendto_cache(state: &UiState, cache: &mut SendtoFilterCache) {
    if cache.valid
        && cache.version == state.ctx_mgr.items_version
        && cache.filter == Some(state.ctx_mgr.sendto_filter)
        && cache.query == state.ctx_mgr.sendto_query
    {
        return;
    }
    let q_low = state.ctx_mgr.sendto_query.trim().to_lowercase();
    let mut total_cnt = 0usize;
    let mut sys_cnt = 0usize;
    let mut custom_cnt = 0usize;
    let mut dis_cnt = 0usize;
    let mut broken_cnt = 0usize;
    cache.filtered.clear();
    for (i, it) in state.ctx_mgr.items.iter().enumerate() {
        if it.kind != EntryKind::SendTo {
            continue;
        }
        total_cnt += 1;
        if it.is_builtin {
            sys_cnt += 1;
        }
        if it.is_custom_sendto() {
            custom_cnt += 1;
        }
        if it.mode == DisplayMode::Disabled {
            dis_cnt += 1;
        }
        if it.broken {
            broken_cnt += 1;
        }
        match state.ctx_mgr.sendto_filter {
            NewMenuFilter::All => {}
            NewMenuFilter::System if !it.is_builtin => continue,
            NewMenuFilter::ThirdParty if it.is_builtin || it.is_custom_sendto() => continue,
            NewMenuFilter::Custom if !it.is_custom_sendto() => continue,
            NewMenuFilter::Disabled if it.mode != DisplayMode::Disabled => continue,
            NewMenuFilter::Broken if !it.broken => continue,
            _ => {}
        }
        if !q_low.is_empty() {
            let hit = it.title.to_lowercase().contains(&q_low)
                || it.raw_key.to_lowercase().contains(&q_low)
                || it.publisher.to_lowercase().contains(&q_low)
                || it.file_desc.to_lowercase().contains(&q_low)
                || it.target_path.to_lowercase().contains(&q_low);
            if !hit {
                continue;
            }
        }
        cache.filtered.push(i);
    }
    cache.version = state.ctx_mgr.items_version;
    cache.query.clone_from(&state.ctx_mgr.sendto_query);
    cache.filter = Some(state.ctx_mgr.sendto_filter);
    cache.total_cnt = total_cnt;
    cache.sys_cnt = sys_cnt;
    cache.custom_cnt = custom_cnt;
    cache.dis_cnt = dis_cnt;
    cache.broken_cnt = broken_cnt;
    cache.valid = true;
}

pub(super) fn render_sendto_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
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
                .placeholder(crate::t_str(MsgKey::CtxSendtoSearchPh))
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
                state.ctx_mgr.restore_sendto_modal_open = true;
                state.open_dialog_queue.push("restore_sendto_modal");
            }
        });

    let (total_cnt, sys_cnt, custom_cnt, dis_cnt, broken_cnt) = SENDTO_FILTER_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        ensure_sendto_cache(state, &mut cache);
        (
            cache.total_cnt,
            cache.sys_cnt,
            cache.custom_cnt,
            cache.dis_cnt,
            cache.broken_cnt,
        )
    });
    let third_cnt = total_cnt.saturating_sub(sys_cnt + custom_cnt);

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
                        custom_cnt > 0 || state.ctx_mgr.sendto_filter == NewMenuFilter::Custom,
                    ),
                    (
                        NewMenuFilter::Disabled,
                        format!("{} {dis_cnt}", crate::t_str(MsgKey::CtxmFilterDisabled)),
                        dis_cnt > 0 || state.ctx_mgr.sendto_filter == NewMenuFilter::Disabled,
                    ),
                    (
                        NewMenuFilter::Broken,
                        format!("{} {broken_cnt}", crate::t_str(MsgKey::CtxmFilterBroken)),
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
            ui.text(crate::t_str(MsgKey::CtxSendtoInstantNote))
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

    let filtered: Vec<usize> = SENDTO_FILTER_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        ensure_sendto_cache(state, &mut cache);
        cache.filtered.clone()
    });

    if filtered.is_empty() {
        let has_flt = !state.ctx_mgr.sendto_query.is_empty()
            || state.ctx_mgr.sendto_filter != NewMenuFilter::All;
        if empty_filter_card(
            ui,
            p,
            IconName::Send,
            crate::t_str(MsgKey::CtxSendtoEmpty),
            has_flt,
            crate::t_str(MsgKey::BtnClearFilters),
        ) {
            state.ctx_mgr.sendto_query.clear();
            state.ctx_mgr.sendto_filter = NewMenuFilter::All;
        }
        return;
    }

    let mut open_id: Option<(String, String)> = None;
    let mut toggle_req: Option<(String, DisplayMode)> = None;
    let mut delete_custom_req: Option<(String, String)> = None;

    const ROW_H: f32 = 52.0;
    l1_virtual_list(
        ui,
        p,
        "list_avail_h:ctx_sendto",
        filtered.len(),
        ROW_H,
        |ui, pos| {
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
                                        let (src_lbl, src_tone) = if item.is_builtin {
                                            (t_pub(MsgKey::CtxNewFilterSystem), TagTone::Neutral)
                                        } else if is_custom {
                                            (t_pub(MsgKey::CtxNewFilterCustom), TagTone::Success)
                                        } else {
                                            (t_pub(MsgKey::CtxNewFilterThird), TagTone::Neutral)
                                        };
                                        pill_tag(ui, p, &src_lbl, src_tone);
                                        if item.broken {
                                            pill_tag(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::CtxmBrokenBadge),
                                                TagTone::Warning,
                                            );
                                        }
                                    });
                                    let sub = if !item.file_desc.is_empty() {
                                        format!("{} · {}", item.publisher, item.file_desc)
                                    } else {
                                        item.publisher.clone()
                                    };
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
                                    crate::t_str(MsgKey::CtxSendtoDelCustomTip),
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
                    ui.column().fill().body(|ui| {
                        if drawer_header(ui, p, crate::t_str(MsgKey::CtxSendtoAddTitle)) {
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
                                sheet_card(
                                    ui,
                                    p,
                                    crate::t_str(MsgKey::CtxSendtoPresetsLabel),
                                    |ui| {
                                        let presets = [
                                            (
                                                "notepad",
                                                MsgKey::CtxmSendtoPresetNotepad,
                                                "%SystemRoot%\\System32\\notepad.exe",
                                                false,
                                            ),
                                            (
                                                "desktop",
                                                MsgKey::CtxmSendtoPresetDesktop,
                                                "%USERPROFILE%\\Desktop",
                                                true,
                                            ),
                                            (
                                                "downloads",
                                                MsgKey::CtxmSendtoPresetDownloads,
                                                "%USERPROFILE%\\Downloads",
                                                true,
                                            ),
                                            (
                                                "documents",
                                                MsgKey::CtxmSendtoPresetDocuments,
                                                "%USERPROFILE%\\Documents",
                                                true,
                                            ),
                                        ];
                                        ui.flow().w_fill().gap(6.0).body(|ui| {
                                            for (key, lbl_key, raw_target, is_folder) in presets {
                                                let lbl = t_pub(lbl_key);
                                                let expanded =
                                                    crate::reg::expand_env_vars(raw_target);
                                                let active = drawer
                                                    .target_path
                                                    .eq_ignore_ascii_case(&expanded);
                                                if chip_button(
                                                    ui,
                                                    ("st_preset", key),
                                                    p,
                                                    &lbl,
                                                    active,
                                                    None,
                                                    false,
                                                    state.reduced_motion,
                                                ) {
                                                    drawer.is_folder = is_folder;
                                                    drawer.target_path = expanded;
                                                    drawer.name = lbl;
                                                    drawer.args.clear();
                                                    drawer.error = None;
                                                }
                                            }
                                        });
                                    },
                                );

                                // Form card
                                sheet_card(ui, p, "", |ui| {
                                    ui.column().w_fill().gap(4.0).body(|ui| {
                                        ui.text(crate::t_str(MsgKey::CtxSendtoFieldType))
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text2);
                                        let labels = [
                                            t_pub(MsgKey::CtxSendtoTypeApp),
                                            t_pub(MsgKey::CtxSendtoTypeFolder),
                                        ];
                                        let refs = [labels[0].as_str(), labels[1].as_str()];
                                        let idx = usize::from(drawer.is_folder);
                                        if let Some(next) =
                                            select_index(ui, idx, &refs, Sizing::FILL, false, None)
                                        {
                                            drawer.is_folder = next == 1;
                                            if drawer.is_folder {
                                                drawer.args.clear();
                                            }
                                            drawer.error = None;
                                        }
                                    });
                                    ui.column().w_fill().gap(4.0).body(|ui| {
                                        ui.text(crate::t_str(MsgKey::CtxSendtoFieldTarget))
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text2);
                                        ui.row().w_fill().gap(6.0).body(|ui| {
                                            let ph = if drawer.is_folder {
                                                t_pub(MsgKey::CtxSendtoFieldTargetFolderPh)
                                            } else {
                                                t_pub(MsgKey::CtxSendtoFieldTargetAppPh)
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
                                                .button(crate::t_str(MsgKey::BtnBrowse))
                                                .small()
                                                .clicked()
                                            {
                                                browse_req = Some(drawer.is_folder);
                                            }
                                        });
                                    });
                                    ui.column().w_fill().gap(4.0).body(|ui| {
                                        ui.text(crate::t_str(MsgKey::CtxSendtoFieldName))
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text2);
                                        if ui
                                            .text_input(&mut drawer.name)
                                            .placeholder(crate::t_str(MsgKey::CtxSendtoFieldNamePh))
                                            .small()
                                            .w_fill()
                                            .changed()
                                        {
                                            drawer.error = None;
                                        }
                                    });
                                    if !drawer.is_folder {
                                        ui.column().w_fill().gap(4.0).body(|ui| {
                                            ui.text(crate::t_str(MsgKey::CtxSendtoFieldArgs))
                                                .text_size(FS_SUB)
                                                .font_medium()
                                                .text_color(p.text2);
                                            if ui
                                                .text_input(&mut drawer.args)
                                                .placeholder(crate::t_str(
                                                    MsgKey::CtxSendtoFieldArgsPh,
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
                                    .button(t_pub(MsgKey::CtxSendtoAddSubmit))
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

    if let Some(is_folder) = browse_req {
        crate::ui::prepare_file_dialog(ui, state);
        let dlg = if is_folder {
            FileDialog::open_folder().title(t_pub(MsgKey::CtxSendtoFieldTarget))
        } else {
            FileDialog::open_file()
                .title(t_pub(MsgKey::CtxSendtoFieldTarget))
                .filter(
                    t_pub(MsgKey::CtxFilterPrograms),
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
            d.error = Some(t_pub(MsgKey::CtxSendtoErrTargetEmpty));
        } else if !target_p.exists() {
            d.error = Some(t_pub(MsgKey::CtxSendtoErrTargetMissing));
        } else if name.is_empty() {
            d.error = Some(t_pub(MsgKey::CtxSendtoErrNameEmpty));
        } else if !crate::ctx::manager::is_valid_sendto_name(&name) {
            d.error = Some(t_pub(MsgKey::CtxSendtoErrNameInvalid));
        } else if state
            .ctx_mgr
            .items
            .iter()
            .any(|i| i.kind == EntryKind::SendTo && i.raw_key.eq_ignore_ascii_case(&expected_file))
        {
            d.error = Some(t_args(MsgKey::CtxSendtoErrDup, &[&name]));
        } else {
            match crate::ctx::manager::add_custom_sendto(&name, &target, &args) {
                Ok(_) => {
                    d.closing = true;
                    ui.close_dialog("add_sendto_drawer");
                    start_async_scan(state, false);
                    state.toast(
                        ToastKind::Success,
                        t_args(MsgKey::CtxSendtoAddDone, &[&name]),
                    );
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
                None => Some(candykit_core::i18n::get(state.lang, spec.label_key).to_string()),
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

    let sep = t_pub(MsgKey::AutomationDaysSeparator);
    let mut baseline_names: Vec<String> = crate::ctx::manager::DEFAULT_SENDTO_ITEMS
        .iter()
        .map(|s| {
            sendto_items
                .iter()
                .find(|e| crate::ctx::manager::matches_sendto_spec(&e.raw_key, s))
                .map(|e| e.title.clone())
                .unwrap_or_else(|| candykit_core::i18n::get(state.lang, s.label_key).to_string())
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
            MsgKey::CtxSendtoRestoreKeepCustom,
            &[&enabled_custom.join(&sep)],
        )
    });
    let spec = RestoreDefaultsDialogSpec {
        dialog_id: "restore_sendto_modal",
        title: t_pub(MsgKey::CtxSendtoRestoreTitle),
        desc: t_pub(MsgKey::CtxSendtoRestoreDesc),
        baseline_note: t_args(MsgKey::CtxSendtoRestoreBaseline, &[&baseline_list]),
        missing_defaults: &missing_or_disabled_defaults,
        defaults_ok_text: t_pub(MsgKey::CtxSendtoRestoreDefaultsOk),
        default_pills_per_row: 2,
        enabled_third: &enabled_third,
        already_default_text: t_pub(MsgKey::CtxSendtoRestoreAlreadyDefault),
        custom_checkbox_label: custom_lbl,
        confirm_btn_label: t_pub(MsgKey::CtxSendtoRestoreConfirmBtn),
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
                state.toast(ToastKind::Success, t_pub(MsgKey::CtxSendtoRestoreDone));
            }
            Err(err) => {
                state.toast(ToastKind::Error, err);
            }
        }
    }
}
