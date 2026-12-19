use super::*;

pub(super) fn render_tasks_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let trig_labels = [
        t_pub("startup_trig_all"),
        t_pub("startup_trig_logon"),
        t_pub("startup_trig_boot"),
        t_pub("startup_trig_schedule"),
    ];
    let trig_refs: Vec<&str> = trig_labels.iter().map(String::as_str).collect();

    ui.row()
        .w_fill()
        .items_center()
        .gap(8.0)
        .mb(8.0)
        .body(|ui| {
            ui.text_input(&mut state.startup.task_query)
                .placeholder(t_pub("startup_tasks_search_ph"))
                .small()
                .w(Sizing::FILL);
            if let Some(next) = select_index(
                ui,
                state.startup.task_trigger_idx,
                &trig_refs,
                Sizing::Fixed(W_CTRL_SM),
                false,
                None,
            ) {
                state.startup.task_trigger_idx = next;
            }
        });

    let q_low = state.startup.task_query.trim().to_lowercase();
    let scoped: Vec<usize> = state
        .startup
        .snapshot
        .tasks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            if state.startup.task_hide_ms && t.is_microsoft {
                return false;
            }
            match state.startup.task_trigger_idx {
                1 if t.trigger_kind != TaskTriggerKind::Logon => return false,
                2 if t.trigger_kind != TaskTriggerKind::Boot => return false,
                3 if t.trigger_kind != TaskTriggerKind::Schedule => return false,
                _ => {}
            }
            if !q_low.is_empty() {
                let hit = t.name.to_lowercase().contains(&q_low)
                    || t.folder.to_lowercase().contains(&q_low)
                    || t.author.to_lowercase().contains(&q_low)
                    || t.command.to_lowercase().contains(&q_low);
                if !hit {
                    return false;
                }
            }
            true
        })
        .map(|(i, _)| i)
        .collect();

    let total_cnt = scoped.len();
    let run_cnt = scoped
        .iter()
        .filter(|&&i| state.startup.snapshot.tasks[i].state == TaskRunState::Running)
        .count();
    let ready_cnt = scoped
        .iter()
        .filter(|&&i| state.startup.snapshot.tasks[i].state == TaskRunState::Ready)
        .count();
    let dis_cnt = scoped
        .iter()
        .filter(|&&i| state.startup.snapshot.tasks[i].state == TaskRunState::Disabled)
        .count();

    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(8.0)
        .mb(10.0)
        .body(|ui| {
            ui.row().items_center().gap(5.0).body(|ui| {
                let chips = [
                    (
                        0usize,
                        format!("{} {total_cnt}", t_pub("ctxm_filter_all")),
                        true,
                    ),
                    (
                        1,
                        format!("{} {run_cnt}", t_pub("startup_state_running")),
                        run_cnt > 0 || state.startup.task_status_idx == 1,
                    ),
                    (
                        2,
                        format!("{} {ready_cnt}", t_pub("startup_state_ready")),
                        true,
                    ),
                    (
                        3,
                        format!("{} {dis_cnt}", t_pub("startup_status_disabled")),
                        dis_cnt > 0 || state.startup.task_status_idx == 3,
                    ),
                ];
                for (idx, lbl, show) in chips {
                    if show
                        && chip_button(
                            ui,
                            ("task_st", idx),
                            p,
                            &lbl,
                            state.startup.task_status_idx == idx,
                            None,
                            false,
                            state.reduced_motion,
                        )
                    {
                        state.startup.task_status_idx = idx;
                    }
                }
            });
            ui.checkbox(
                &mut state.startup.task_hide_ms,
                t_pub("startup_hide_ms_tasks"),
            );
        });

    let filtered: Vec<usize> = scoped
        .into_iter()
        .filter(|&i| {
            let t = &state.startup.snapshot.tasks[i];
            match state.startup.task_status_idx {
                1 => t.state == TaskRunState::Running,
                2 => t.state == TaskRunState::Ready,
                3 => t.state == TaskRunState::Disabled,
                _ => true,
            }
        })
        .collect();

    if filtered.is_empty() {
        l1_card(ui, p, |ui| {
            let has_flt = !state.startup.task_query.is_empty()
                || state.startup.task_trigger_idx != 0
                || state.startup.task_status_idx != 0;
            let mut clear = false;
            ui.empty(t_pub("startup_tasks_empty"))
                .icon(IconName::Clock)
                .children(|ui| {
                    if has_flt && ui.button(t_pub("btn_clear_filters")).small().clicked() {
                        clear = true;
                    }
                });
            if clear {
                state.startup.task_query.clear();
                state.startup.task_trigger_idx = 0;
                state.startup.task_status_idx = 0;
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
                let t = &state.startup.snapshot.tasks[idx];
                let key = format!("task_toggle:{}", t.id);
                let pending = state.startup.pending_ops.get(&key);
                let shown_on = match pending {
                    Some(PendingStartupOp::ToggleTask { enable, .. }) => *enable,
                    _ => t.enabled,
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
                                    let icon_bg = if t.is_microsoft {
                                        p.l2
                                    } else {
                                        p.primary_container
                                    };
                                    let icon_fg = if t.is_microsoft {
                                        p.text2
                                    } else {
                                        p.on_primary_container
                                    };
                                    render_app_icon(
                                        ui,
                                        p,
                                        t.icon.as_ref(),
                                        t.icon_light_glyph,
                                        t.icon_dark_glyph,
                                        AppIconStyle::filled(IconName::Clock, icon_bg, icon_fg),
                                    );

                                    let mut text_col = ui.column().w(Sizing::FILL).gap(1.0);
                                    if !t.enabled {
                                        text_col = text_col.opacity(0.54);
                                    }
                                    text_col.body(|ui| {
                                        ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                            ui.text(&t.name)
                                                .text_size(FS_BODY)
                                                .font_medium()
                                                .text_color(p.text1)
                                                .truncate();
                                            let (st_lbl, st_tone) = match t.state {
                                                TaskRunState::Running => (
                                                    t_pub("startup_state_running"),
                                                    TagTone::Success,
                                                ),
                                                TaskRunState::Ready => {
                                                    (t_pub("startup_state_ready"), TagTone::Neutral)
                                                }
                                                TaskRunState::Disabled => (
                                                    t_pub("startup_status_disabled"),
                                                    TagTone::Neutral,
                                                ),
                                            };
                                            pill_tag(ui, p, &st_lbl, st_tone);
                                            if t.is_microsoft {
                                                pill_tag(
                                                    ui,
                                                    p,
                                                    &t_pub("startup_badge_system"),
                                                    TagTone::Neutral,
                                                );
                                            }
                                            if pending.is_some() {
                                                let b = if shown_on {
                                                    t_pub("stage_pending_enable")
                                                } else {
                                                    t_pub("stage_pending_disable")
                                                };
                                                pill_tag(ui, p, &b, TagTone::Warning);
                                            }
                                        });
                                        let sub = format!(
                                            "{} · {} {}",
                                            t.trigger_text,
                                            t_pub("startup_last_run_prefix"),
                                            t.last_run
                                        );
                                        ui.text(sub)
                                            .text_size(FS_SUB)
                                            .tabular_nums(true)
                                            .text_color(p.text3)
                                            .truncate();
                                    });
                                });
                            if row_resp.clicked() {
                                open_id = Some(t.id.clone());
                            }

                            ui.row().items_center().gap(6.0).pr(9.0).body(|ui| {
                                vertical_row_divider(ui, p);
                                let mut on = shown_on;
                                let mut sw = ui.switch(&mut on, "").min_h(28.0);
                                if state.startup.op_busy {
                                    sw = sw.disabled(true);
                                }
                                if sw.changed() && !state.startup.op_busy {
                                    toggle_req = Some(idx);
                                }
                            });
                        });
                });
            });
    });

    if let Some(id) = open_id {
        state.startup.detail = Some(StartupDetailTarget::Task(id));
        state.startup.detail_closing = false;
        state.open_dialog_queue.push("startup_detail_drawer");
    }
    if let Some(idx) = toggle_req {
        let t = state.startup.snapshot.tasks[idx].clone();
        let next = !t.enabled;
        if !t.requires_admin && crate::startup::tasks::set_task_enabled(&t.full_path, next).is_ok()
        {
            state.startup.snapshot.tasks[idx].enabled = next;
            state.startup.snapshot.tasks[idx].state = if next {
                TaskRunState::Ready
            } else {
                TaskRunState::Disabled
            };
        } else {
            let key = format!("task_toggle:{}", t.id);
            match state.startup.pending_ops.entry(key) {
                std::collections::btree_map::Entry::Occupied(e) => {
                    e.remove();
                }
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(PendingStartupOp::ToggleTask {
                        id: t.id,
                        full_path: t.full_path,
                        enable: next,
                    });
                }
            }
        }
    }
}

// ============================================================================
// Tab 3: Windows Services (Read-only list; mutations safely inside Sheet)
// ============================================================================
