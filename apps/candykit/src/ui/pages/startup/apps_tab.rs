use super::*;

pub(super) fn render_apps_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let loc_labels = [
        t_pub("startup_loc_all"),
        t_pub("startup_loc_hkcu"),
        t_pub("startup_loc_hklm"),
        t_pub("startup_loc_folder"),
        t_pub("startup_loc_uwp"),
    ];
    let loc_refs: Vec<&str> = loc_labels.iter().map(String::as_str).collect();

    ui.row()
        .w_fill()
        .items_center()
        .gap(8.0)
        .mb(8.0)
        .body(|ui| {
            ui.text_input(&mut state.startup.app_query)
                .placeholder(t_pub("startup_apps_search_ph"))
                .small()
                .w(Sizing::FILL);
            if let Some(next) = select_index(
                ui,
                state.startup.app_loc_idx,
                &loc_refs,
                Sizing::Fixed(W_CTRL_SM),
                false,
                None,
            ) {
                state.startup.app_loc_idx = next;
            }
        });

    let q_low = state.startup.app_query.trim().to_lowercase();
    let scoped: Vec<usize> = state
        .startup
        .snapshot
        .apps
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            match state.startup.app_loc_idx {
                1 if item.location != StartupLocation::HkcuRun => return false,
                2 if item.location != StartupLocation::HklmRun => return false,
                3 if item.location != StartupLocation::StartupFolder => return false,
                4 if item.location != StartupLocation::Uwp => return false,
                _ => {}
            }
            if !q_low.is_empty() {
                let hit = item.name.to_lowercase().contains(&q_low)
                    || item.publisher.to_lowercase().contains(&q_low)
                    || item.command.to_lowercase().contains(&q_low);
                if !hit {
                    return false;
                }
            }
            true
        })
        .map(|(i, _)| i)
        .collect();

    let total_cnt = scoped.len();
    let enabled_cnt = scoped
        .iter()
        .filter(|&&i| state.startup.snapshot.apps[i].enabled)
        .count();
    let disabled_cnt = total_cnt.saturating_sub(enabled_cnt);
    let broken_cnt = scoped
        .iter()
        .filter(|&&i| state.startup.snapshot.apps[i].broken)
        .count();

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
                    true,
                ),
                (
                    3,
                    format!("{} {broken_cnt}", t_pub("startup_status_broken")),
                    broken_cnt > 0 || state.startup.app_status_idx == 3,
                ),
            ];
            for (idx, lbl, show) in chips {
                if show
                    && chip_button(
                        ui,
                        ("app_st", idx),
                        p,
                        &lbl,
                        state.startup.app_status_idx == idx,
                        None,
                        false,
                        state.reduced_motion,
                    )
                {
                    state.startup.app_status_idx = idx;
                }
            }
        });

    let filtered: Vec<usize> = scoped
        .into_iter()
        .filter(|&i| {
            let item = &state.startup.snapshot.apps[i];
            match state.startup.app_status_idx {
                1 => item.enabled,
                2 => !item.enabled,
                3 => item.broken,
                _ => true,
            }
        })
        .collect();

    if filtered.is_empty() {
        l1_card(ui, p, |ui| {
            let has_flt = !state.startup.app_query.is_empty()
                || state.startup.app_loc_idx != 0
                || state.startup.app_status_idx != 0;
            let mut clear = false;
            ui.empty(t_pub("startup_apps_empty"))
                .icon(IconName::Rocket)
                .children(|ui| {
                    if has_flt && ui.button(t_pub("btn_clear_filters")).small().clicked() {
                        clear = true;
                    }
                });
            if clear {
                state.startup.app_query.clear();
                state.startup.app_loc_idx = 0;
                state.startup.app_status_idx = 0;
            }
        });
        return;
    }

    let mut open_id: Option<String> = None;
    let mut toggle_req: Option<usize> = None;

    const ROW_H: f32 = 52.0;
    let uac_h = if !state.ctx_mgr.pending_hklm.is_empty() || !state.startup.pending_ops.is_empty() {
        48.0
    } else {
        0.0
    };
    let max_h = (state.last_window_h - 226.0 - uac_h).max(160.0);
    let list_h = (filtered.len() as f32 * ROW_H).min(max_h);

    l1_card(ui, p, |ui| {
        ui.list(filtered.len())
            .row_height(ROW_H)
            .h(list_h)
            .show(|ui, pos| {
                let idx = filtered[pos];
                let item = &state.startup.snapshot.apps[idx];
                let toggle_key = format!("app_toggle:{}", item.id);
                let del_key = format!("app_del:{}", item.id);
                let pending_toggle = state.startup.pending_ops.get(&toggle_key);
                let pending_del = state.startup.pending_ops.contains_key(&del_key);
                let shown_on = match pending_toggle {
                    Some(PendingStartupOp::ToggleApp { enable, .. }) => *enable,
                    _ => item.enabled,
                };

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
                                    let icon_bg = if item.broken {
                                        p.warning_bg
                                    } else if item.location == StartupLocation::Uwp {
                                        p.primary_container
                                    } else {
                                        p.l2
                                    };
                                    let icon_fg = if item.broken {
                                        p.warning
                                    } else if item.location == StartupLocation::Uwp {
                                        p.on_primary_container
                                    } else {
                                        p.text2
                                    };
                                    let ic = if item.broken {
                                        IconName::Warning
                                    } else if item.location == StartupLocation::Uwp {
                                        IconName::Package
                                    } else {
                                        IconName::FileBinary
                                    };
                                    render_app_icon(
                                        ui,
                                        p,
                                        item.icon.as_ref(),
                                        item.icon_light_glyph,
                                        item.icon_dark_glyph,
                                        AppIconStyle::filled(ic, icon_bg, icon_fg),
                                    );

                                    let mut text_col = ui.column().w(Sizing::FILL).gap(1.0);
                                    if !item.enabled {
                                        text_col = text_col.opacity(0.54);
                                    }
                                    text_col.body(|ui| {
                                        ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                            ui.text(&item.name)
                                                .text_size(FS_BODY)
                                                .font_medium()
                                                .text_color(p.text1)
                                                .truncate();
                                            pill_tag(
                                                ui,
                                                p,
                                                &loc_label(item.location),
                                                TagTone::Neutral,
                                            );
                                            if item.broken {
                                                pill_tag(
                                                    ui,
                                                    p,
                                                    &t_pub("startup_status_broken"),
                                                    TagTone::Warning,
                                                );
                                            }
                                            if pending_del {
                                                pill_tag(
                                                    ui,
                                                    p,
                                                    &t_pub("stage_pending_delete"),
                                                    TagTone::Warning,
                                                );
                                            } else if pending_toggle.is_some() {
                                                let badge = if shown_on {
                                                    t_pub("stage_pending_enable")
                                                } else {
                                                    t_pub("stage_pending_disable")
                                                };
                                                pill_tag(ui, p, &badge, TagTone::Warning);
                                            }
                                        });
                                        let sub = format!("{} · {}", item.publisher, item.command);
                                        ui.text(sub)
                                            .text_size(FS_SUB)
                                            .text_color(p.text3)
                                            .truncate();
                                    });
                                });
                            if row_resp.clicked() {
                                open_id = Some(item.id.clone());
                            }

                            ui.row().items_center().gap(6.0).pr(9.0).body(|ui| {
                                vertical_row_divider(ui, p);
                                let mut on = shown_on;
                                let mut sw = ui.switch(&mut on, "").min_h(28.0);
                                if state.startup.op_busy || pending_del {
                                    sw = sw.disabled(true);
                                }
                                if sw.changed() && !state.startup.op_busy && !pending_del {
                                    toggle_req = Some(idx);
                                }
                            });
                        });
                });
            });
    });

    if let Some(id) = open_id {
        state.startup.detail = Some(StartupDetailTarget::App(id));
        state.startup.detail_closing = false;
        state.open_dialog_queue.push("startup_detail_drawer");
    }
    if let Some(idx) = toggle_req {
        let item = state.startup.snapshot.apps[idx].clone();
        if !item.requires_admin {
            let next = !item.enabled;
            match crate::startup::apps::set_startup_enabled(
                item.location,
                &item.key_id,
                item.is_wow64,
                next,
            ) {
                Ok(()) => {
                    state.startup.snapshot.apps[idx].enabled = next;
                }
                Err(err) => {
                    state.toast(ToastKind::Error, err);
                }
            }
        } else {
            let key = format!("app_toggle:{}", item.id);
            match state.startup.pending_ops.entry(key) {
                std::collections::btree_map::Entry::Occupied(e) => {
                    e.remove();
                }
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(PendingStartupOp::ToggleApp {
                        id: item.id,
                        location: item.location,
                        key_id: item.key_id,
                        is_wow64: item.is_wow64,
                        enable: !item.enabled,
                    });
                }
            }
        }
    }
}

// ============================================================================
// Tab 2: Scheduled Tasks
// ============================================================================
