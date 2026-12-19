use super::*;

fn scene_label(scene: SceneFilter) -> String {
    t_pub(scene.label_key())
}

pub(super) fn kind_badge(kind: EntryKind) -> (String, TagTone) {
    match kind {
        EntryKind::Modern => (t_pub("ctxm_kind_modern"), TagTone::Primary),
        EntryKind::Classic => (t_pub("ctxm_kind_classic"), TagTone::Neutral),
        EntryKind::ShellEx => (t_pub("ctxm_kind_shellex"), TagTone::Neutral),
        EntryKind::SendTo => (t_pub("ctxm_kind_sendto"), TagTone::Neutral),
        EntryKind::ShellNew => (t_pub("ctxm_kind_shellnew"), TagTone::Neutral),
    }
}

pub(super) fn effective_entry_state(
    entry: &ManagedEntry,
    pending: &[PendingHklmPatch],
) -> (DisplayMode, String, bool) {
    if let Some(patch) = pending.iter().find(|p| p.id == entry.id) {
        (patch.mode, patch.title.clone(), true)
    } else {
        (entry.mode, entry.title.clone(), false)
    }
}

pub(super) fn count_modified_entries(state: &UiState) -> usize {
    let mut ids = std::collections::HashSet::new();
    for id in state.ctx_mgr.modified_originals.keys() {
        ids.insert(id.as_str());
    }
    for patch in &state.ctx_mgr.pending_hklm {
        ids.insert(patch.id.as_str());
    }
    ids.len()
}

pub(super) fn spawn_explorer_refresh(state: &mut UiState) {
    state.ctx_mgr.needs_explorer_refresh = false;
    state.toast(ToastKind::Info, t_pub("ctx_explorer_restarted"));
    let _ = std::thread::Builder::new()
        .name("ctx-explorer-refresh".into())
        .spawn(|| {
            let _ = crate::ctx::menu::restart_explorer();
        });
}

pub(super) fn apply_or_queue_entry(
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

pub(super) fn fallback_entry_icon(kind: EntryKind) -> IconName {
    match kind {
        EntryKind::Modern => IconName::Sparkle,
        EntryKind::Classic => IconName::Terminal,
        EntryKind::ShellEx => IconName::Plug,
        EntryKind::ShellNew => IconName::FilePlus,
        EntryKind::SendTo => IconName::Send,
    }
}

pub(super) fn render_entry_icon_well(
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

pub(super) fn render_explorer_refresh_banner(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
) {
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

pub(super) fn render_manage_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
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
            let generic_pub = item.publisher.is_empty()
                || item.publisher == "COM Shell Extension"
                || candykit_core::i18n::Lang::ALL.iter().any(|&lang| {
                    item.publisher
                        == candykit_core::i18n::get(
                            lang,
                            candykit_core::i18n::MsgKey::CtxmPubSystemReg,
                        )
                        || item.publisher
                            == candykit_core::i18n::get(
                                lang,
                                candykit_core::i18n::MsgKey::CtxmPubCurrentUser,
                            )
                });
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
                            render_entry_icon_well(ui, p, item, 28.0, 20.0);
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
                                        render_entry_icon_well(ui, p, &entry, 32.0, 24.0);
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
