use std::cell::RefCell;

use super::*;

#[derive(Default)]
struct TasksFilterCache {
    valid: bool,
    version: u64,
    query: String,
    hide_ms: bool,
    trigger_idx: usize,
    status_idx: usize,
    total_cnt: usize,
    run_cnt: usize,
    ready_cnt: usize,
    dis_cnt: usize,
    filtered: Vec<usize>,
}

thread_local! {
    static TASKS_FILTER_CACHE: RefCell<TasksFilterCache> = RefCell::new(TasksFilterCache::default());
}

pub(super) fn clear_frame_cache() {
    TASKS_FILTER_CACHE.with(|cell| {
        *cell.borrow_mut() = TasksFilterCache::default();
    });
}

fn ensure_tasks_cache(state: &UiState, cache: &mut TasksFilterCache) {
    if cache.valid
        && cache.version == state.startup.snapshot_version
        && cache.hide_ms == state.startup.task_hide_ms
        && cache.trigger_idx == state.startup.task_trigger_idx
        && cache.status_idx == state.startup.task_status_idx
        && cache.query == state.startup.task_query
    {
        return;
    }
    let q_low = state.startup.task_query.trim().to_lowercase();
    let mut total_cnt = 0usize;
    let mut run_cnt = 0usize;
    let mut ready_cnt = 0usize;
    let mut dis_cnt = 0usize;
    cache.filtered.clear();
    for (i, t) in state.startup.snapshot.tasks.iter().enumerate() {
        if state.startup.task_hide_ms && t.is_microsoft {
            continue;
        }
        match state.startup.task_trigger_idx {
            1 if t.trigger_kind != TaskTriggerKind::Logon => continue,
            2 if t.trigger_kind != TaskTriggerKind::Boot => continue,
            3 if t.trigger_kind != TaskTriggerKind::Schedule => continue,
            _ => {}
        }
        if !q_low.is_empty() {
            let hit = t.name.to_lowercase().contains(&q_low)
                || t.folder.to_lowercase().contains(&q_low)
                || t.author.to_lowercase().contains(&q_low)
                || t.command.to_lowercase().contains(&q_low);
            if !hit {
                continue;
            }
        }
        total_cnt += 1;
        match t.state {
            TaskRunState::Running => run_cnt += 1,
            TaskRunState::Ready => ready_cnt += 1,
            TaskRunState::Disabled => dis_cnt += 1,
        }
        let status_ok = match state.startup.task_status_idx {
            1 => t.state == TaskRunState::Running,
            2 => t.state == TaskRunState::Ready,
            3 => t.state == TaskRunState::Disabled,
            _ => true,
        };
        if status_ok {
            cache.filtered.push(i);
        }
    }
    cache.version = state.startup.snapshot_version;
    cache.query.clone_from(&state.startup.task_query);
    cache.hide_ms = state.startup.task_hide_ms;
    cache.trigger_idx = state.startup.task_trigger_idx;
    cache.status_idx = state.startup.task_status_idx;
    cache.total_cnt = total_cnt;
    cache.run_cnt = run_cnt;
    cache.ready_cnt = ready_cnt;
    cache.dis_cnt = dis_cnt;
    cache.valid = true;
}

pub(super) fn render_tasks_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let trig_labels = [
        t_pub(MsgKey::StartupTrigAll),
        t_pub(MsgKey::StartupTrigLogon),
        t_pub(MsgKey::StartupTrigBoot),
        t_pub(MsgKey::StartupTrigSchedule),
    ];
    let trig_refs: Vec<&str> = trig_labels.iter().map(String::as_str).collect();

    ui.row()
        .w_fill()
        .items_center()
        .gap(8.0)
        .mb(8.0)
        .body(|ui| {
            crate::ui::widgets::search_input(
                ui,
                &mut state.startup.task_query,
                crate::t_str(MsgKey::StartupTasksSearchPh),
                Sizing::FILL,
            );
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

    let (total_cnt, run_cnt, ready_cnt, dis_cnt) = TASKS_FILTER_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        ensure_tasks_cache(state, &mut cache);
        (
            cache.total_cnt,
            cache.run_cnt,
            cache.ready_cnt,
            cache.dis_cnt,
        )
    });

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
                        format!("{} {total_cnt}", crate::t_str(MsgKey::CtxmFilterAll)),
                        true,
                    ),
                    (
                        1,
                        format!("{} {run_cnt}", crate::t_str(MsgKey::StartupStateRunning)),
                        run_cnt > 0 || state.startup.task_status_idx == 1,
                    ),
                    (
                        2,
                        format!("{} {ready_cnt}", crate::t_str(MsgKey::StartupStateReady)),
                        true,
                    ),
                    (
                        3,
                        format!("{} {dis_cnt}", crate::t_str(MsgKey::StartupStatusDisabled)),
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
                crate::t_str(MsgKey::StartupHideMsTasks),
            );
        });

    let filtered: Vec<usize> = TASKS_FILTER_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        ensure_tasks_cache(state, &mut cache);
        cache.filtered.clone()
    });

    if filtered.is_empty() {
        let has_flt = !state.startup.task_query.is_empty()
            || state.startup.task_trigger_idx != 0
            || state.startup.task_status_idx != 0
            || state.startup.task_hide_ms;
        if empty_filter_card(
            ui,
            p,
            IconName::Clock,
            crate::t_str(MsgKey::StartupTasksEmpty),
            has_flt,
            crate::t_str(MsgKey::BtnClearFilters),
        ) {
            state.startup.task_query.clear();
            state.startup.task_trigger_idx = 0;
            state.startup.task_status_idx = 0;
            state.startup.task_hide_ms = false;
        }
        return;
    }

    let mut open_id: Option<String> = None;
    let mut toggle_req: Option<usize> = None;

    const ROW_H: f32 = 52.0;
    l1_virtual_list(
        ui,
        p,
        "list_avail_h:startup_tasks",
        filtered.len(),
        ROW_H,
        |ui, pos| {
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
                                        crate::ui::widgets::truncated_text(
                                            ui, &t.name, FS_BODY, p.text1, true, false, 18,
                                        );
                                        let (st_lbl, st_tone) = match t.state {
                                            TaskRunState::Running => (
                                                t_pub(MsgKey::StartupStateRunning),
                                                TagTone::Success,
                                            ),
                                            TaskRunState::Ready => {
                                                (t_pub(MsgKey::StartupStateReady), TagTone::Neutral)
                                            }
                                            TaskRunState::Disabled => (
                                                t_pub(MsgKey::StartupStatusDisabled),
                                                TagTone::Neutral,
                                            ),
                                        };
                                        pill_tag(ui, p, &st_lbl, st_tone);
                                        if t.is_microsoft {
                                            pill_tag(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupBadgeSystem),
                                                TagTone::Neutral,
                                            );
                                        }
                                        if pending.is_some() {
                                            let b = if shown_on {
                                                t_pub(MsgKey::StagePendingEnable)
                                            } else {
                                                t_pub(MsgKey::StagePendingDisable)
                                            };
                                            pill_tag(ui, p, &b, TagTone::Warning);
                                        }
                                    });
                                    let sub = format!(
                                        "{} · {} {}",
                                        t.trigger_text,
                                        t_pub(MsgKey::StartupLastRunPrefix),
                                        t.last_run
                                    );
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
        },
    );

    if let Some(id) = open_id {
        state.startup.detail = Some(StartupDetailTarget::Task(id));
        state.startup.detail_closing = false;
        state.open_dialog_queue.push("startup_detail_drawer");
    }
    if let Some(idx) = toggle_req {
        let t = state.startup.snapshot.tasks[idx].clone();
        let next = !t.enabled;
        if !t.requires_admin {
            match crate::startup::tasks::set_task_enabled(&t.full_path, next) {
                Ok(()) => {
                    state.startup.snapshot.tasks[idx].enabled = next;
                    state.startup.snapshot.tasks[idx].state = if next {
                        TaskRunState::Ready
                    } else {
                        TaskRunState::Disabled
                    };
                    state.startup.snapshot_version = state.startup.snapshot_version.wrapping_add(1);
                }
                Err(err) => {
                    state.toast(crate::ui::state::ToastKind::Error, err);
                }
            }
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
