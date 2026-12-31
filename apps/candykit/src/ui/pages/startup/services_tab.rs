use super::*;

fn ensure_service_cache(state: &mut UiState) {
    let cache_hit = state.startup.svc_cache.valid
        && state.startup.svc_cache.version == state.startup.snapshot_version
        && state.startup.svc_cache.start_type_idx == state.startup.svc_start_type_idx
        && state.startup.svc_cache.hide_ms == state.startup.svc_hide_ms
        && state.startup.svc_cache.state_idx == state.startup.svc_state_idx
        && state.startup.svc_cache.query == state.startup.svc_query;
    if cache_hit {
        return;
    }
    let q_low = state.startup.svc_query.trim().to_lowercase();
    let mut scoped_total = 0usize;
    let mut run_cnt = 0usize;
    let mut filtered = Vec::new();
    for (i, s) in state.startup.snapshot.services.iter().enumerate() {
        if state.startup.svc_hide_ms && s.is_microsoft {
            continue;
        }
        match state.startup.svc_start_type_idx {
            1 if s.start_type != ServiceStartType::Auto => continue,
            2 if s.start_type != ServiceStartType::DelayedAuto => continue,
            3 if s.start_type != ServiceStartType::Manual => continue,
            4 if s.start_type != ServiceStartType::Disabled => continue,
            _ => {}
        }
        if !q_low.is_empty() {
            let hit = s.display_name.to_lowercase().contains(&q_low)
                || s.service_name.to_lowercase().contains(&q_low)
                || s.publisher.to_lowercase().contains(&q_low)
                || s.description.to_lowercase().contains(&q_low);
            if !hit {
                continue;
            }
        }
        scoped_total += 1;
        if s.running {
            run_cnt += 1;
        }
        let state_ok = match state.startup.svc_state_idx {
            1 => s.running,
            2 => !s.running,
            _ => true,
        };
        if state_ok {
            filtered.push(i);
        }
    }
    let cache = &mut state.startup.svc_cache;
    cache.version = state.startup.snapshot_version;
    cache.query.clone_from(&state.startup.svc_query);
    cache.start_type_idx = state.startup.svc_start_type_idx;
    cache.hide_ms = state.startup.svc_hide_ms;
    cache.state_idx = state.startup.svc_state_idx;
    cache.total_cnt = scoped_total;
    cache.run_cnt = run_cnt;
    cache.filtered = filtered;
    cache.valid = true;
}

pub(super) fn render_services_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let type_labels = [
        t_pub(MsgKey::StartupSvcTypeAll),
        t_pub(MsgKey::StartupSvcAuto),
        t_pub(MsgKey::StartupSvcDelayed),
        t_pub(MsgKey::StartupSvcManual),
        t_pub(MsgKey::StartupSvcDisabled),
    ];
    let type_refs: Vec<&str> = type_labels.iter().map(String::as_str).collect();

    ui.row()
        .w_fill()
        .items_center()
        .gap(8.0)
        .mb(8.0)
        .body(|ui| {
            ui.text_input(&mut state.startup.svc_query)
                .placeholder(crate::t_str(MsgKey::StartupSvcSearchPh))
                .small()
                .w(Sizing::FILL);
            if let Some(next) = select_index(
                ui,
                state.startup.svc_start_type_idx,
                &type_refs,
                Sizing::Fixed(W_CTRL_SM),
                false,
                None,
            ) {
                state.startup.svc_start_type_idx = next;
            }
        });

    ensure_service_cache(state);

    let total_cnt = state.startup.svc_cache.total_cnt;
    let run_cnt = state.startup.svc_cache.run_cnt;
    let stop_cnt = total_cnt.saturating_sub(run_cnt);

    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(8.0)
        .mb(10.0)
        .body(|ui| {
            ui.row().items_center().gap(5.0).body(|ui| {
                for (idx, lbl) in [
                    (
                        0usize,
                        format!("{} {total_cnt}", t_pub(MsgKey::CtxmFilterAll)),
                    ),
                    (
                        1,
                        format!("{} {run_cnt}", t_pub(MsgKey::StartupStateRunning)),
                    ),
                    (
                        2,
                        format!("{} {stop_cnt}", t_pub(MsgKey::StartupStateStopped)),
                    ),
                ] {
                    if chip_button(
                        ui,
                        ("svc_st", idx),
                        p,
                        &lbl,
                        state.startup.svc_state_idx == idx,
                        None,
                        false,
                        state.reduced_motion,
                    ) {
                        state.startup.svc_state_idx = idx;
                    }
                }
            });
            ui.checkbox(
                &mut state.startup.svc_hide_ms,
                t_pub(MsgKey::StartupHideMsSvcs),
            );
        });

    // Re-sync in the same frame if the user just clicked a state chip or checkbox.
    ensure_service_cache(state);
    let filtered = state.startup.svc_cache.filtered.clone();

    if filtered.is_empty() {
        l1_card(ui, p, |ui| {
            let has_flt = !state.startup.svc_query.is_empty()
                || state.startup.svc_state_idx != 0
                || state.startup.svc_start_type_idx != 0
                || state.startup.svc_hide_ms;
            let mut clear = false;
            ui.empty(crate::t_str(MsgKey::StartupSvcEmpty))
                .icon(IconName::Server)
                .body(|ui| {
                    if has_flt && ui.button(crate::t_str(MsgKey::BtnClearFilters)).small().clicked() {
                        clear = true;
                    }
                });
            if clear {
                state.startup.svc_query.clear();
                state.startup.svc_state_idx = 0;
                state.startup.svc_start_type_idx = 0;
                state.startup.svc_hide_ms = false;
            }
        });
        return;
    }

    let mut open_id: Option<String> = None;

    const ROW_H: f32 = 52.0;
    l1_virtual_list(
        ui,
        p,
        "list_avail_h:startup_services",
        filtered.len(),
        ROW_H,
        |ui, pos| {
            let idx = filtered[pos];
            let s = &state.startup.snapshot.services[idx];
            let pending_run = state.startup.pending_ops.get(&format!("svc_ctrl:{}", s.id));
            let pending_type = state.startup.pending_ops.get(&format!("svc_type:{}", s.id));

            ui.column().w_fill().h(ROW_H).body(|ui| {
                if pos > 0 {
                    row_divider(ui, p);
                }
                ui.row()
                    .w_fill()
                    .h(Sizing::FILL)
                    .px(3.0)
                    .py(2.0)
                    .body(|ui| {
                        let row_resp = ui
                            .row()
                            .w_fill()
                            .items_center()
                            .gap(10.0)
                            .px(9.0)
                            .py(6.0)
                            .rounded(R_ROW)
                            .row_interactive(p)
                            .body_with_response(|ui| {
                                let (icon_bg, icon_fg) = if s.running {
                                    (p.success_bg, p.success)
                                } else {
                                    (p.l2, p.text3)
                                };
                                render_app_icon(
                                    ui,
                                    p,
                                    s.icon.as_ref(),
                                    s.icon_light_glyph,
                                    s.icon_dark_glyph,
                                    AppIconStyle::filled(IconName::Server, icon_bg, icon_fg),
                                );

                                ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                                    ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                        let mut n_el = ui
                                            .text(&s.display_name)
                                            .text_size(FS_BODY)
                                            .font_medium()
                                            .text_color(p.text1)
                                            .truncate();
                                        if text_display_cols(&s.display_name) >= 18 {
                                            n_el = n_el.tooltip(&s.display_name);
                                        }
                                        drop(n_el);
                                        if s.is_protected {
                                            pill_tag(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupBadgeProtected),
                                                TagTone::Warning,
                                            );
                                        } else if s.is_microsoft {
                                            pill_tag(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupBadgeSystem),
                                                TagTone::Neutral,
                                            );
                                        }
                                        if let Some(PendingStartupOp::ServiceControl {
                                            action,
                                            ..
                                        }) = pending_run
                                        {
                                            let b = match action {
                                                ServiceAction::Start => {
                                                    t_pub(MsgKey::StagePendingStart)
                                                }
                                                ServiceAction::Stop => {
                                                    t_pub(MsgKey::StagePendingStop)
                                                }
                                                ServiceAction::Restart => {
                                                    t_pub(MsgKey::StagePendingRestart)
                                                }
                                            };
                                            pill_tag(ui, p, &b, TagTone::Warning);
                                        }
                                        if let Some(PendingStartupOp::ServiceStartType {
                                            start_type,
                                            ..
                                        }) = pending_type
                                        {
                                            let b = t_args(
                                                MsgKey::StagePendingType,
                                                &[&start_type_label(*start_type)],
                                            );
                                            pill_tag(ui, p, &b, TagTone::Warning);
                                        }
                                    });
                                    let start_lbl = start_type_label(s.start_type);
                                    let sub = if let Some(pid) = s.pid {
                                        format!(
                                            "{} · {} · {} · PID {pid}",
                                            s.service_name, s.publisher, start_lbl
                                        )
                                    } else {
                                        format!(
                                            "{} · {} · {}",
                                            s.service_name, s.publisher, start_lbl
                                        )
                                    };
                                    let mut s_el = ui
                                        .text(&sub)
                                        .text_size(FS_SUB)
                                        .tabular_nums(true)
                                        .text_color(p.text3)
                                        .truncate();
                                    if text_display_cols(&sub) >= 24 {
                                        s_el = s_el.tooltip(&sub);
                                    }
                                    drop(s_el);
                                });

                                ui.row().items_center().gap(6.0).body(|ui| {
                                    let (run_lbl, run_tone) = if s.running {
                                        (t_pub(MsgKey::StartupStateRunning), TagTone::Success)
                                    } else {
                                        (t_pub(MsgKey::StartupStateStopped), TagTone::Neutral)
                                    };
                                    pill_tag(ui, p, &run_lbl, run_tone);
                                });
                            });
                        if row_resp.clicked() {
                            open_id = Some(s.id.clone());
                        }
                    });
            });
        },
    );

    if let Some(id) = open_id {
        state.startup.detail = Some(StartupDetailTarget::Service(id));
        state.startup.detail_closing = false;
        state.open_dialog_queue.push("startup_detail_drawer");
    }
}

// ============================================================================
// Right Inspector Detail Drawer (404px Sheet)
// ============================================================================
