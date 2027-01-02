use std::cell::RefCell;

use super::*;

#[derive(Default)]
struct AppsFilterCache {
    valid: bool,
    version: u64,
    query: String,
    loc_idx: usize,
    status_idx: usize,
    total_cnt: usize,
    enabled_cnt: usize,
    broken_cnt: usize,
    filtered: Vec<usize>,
}

thread_local! {
    static APPS_FILTER_CACHE: RefCell<AppsFilterCache> = RefCell::new(AppsFilterCache::default());
}

pub(super) fn clear_frame_cache() {
    APPS_FILTER_CACHE.with(|cell| {
        *cell.borrow_mut() = AppsFilterCache::default();
    });
}

fn ensure_apps_cache(state: &UiState, cache: &mut AppsFilterCache) {
    if cache.valid
        && cache.version == state.startup.snapshot_version
        && cache.loc_idx == state.startup.app_loc_idx
        && cache.status_idx == state.startup.app_status_idx
        && cache.query == state.startup.app_query
    {
        return;
    }
    let q_low = state.startup.app_query.trim().to_lowercase();
    let mut total_cnt = 0usize;
    let mut enabled_cnt = 0usize;
    let mut broken_cnt = 0usize;
    cache.filtered.clear();
    for (i, item) in state.startup.snapshot.apps.iter().enumerate() {
        match state.startup.app_loc_idx {
            1 if item.location != StartupLocation::HkcuRun => continue,
            2 if item.location != StartupLocation::HklmRun => continue,
            3 if item.location != StartupLocation::StartupFolder => continue,
            4 if item.location != StartupLocation::Uwp => continue,
            _ => {}
        }
        if !q_low.is_empty() {
            let hit = item.name.to_lowercase().contains(&q_low)
                || item.publisher.to_lowercase().contains(&q_low)
                || item.command.to_lowercase().contains(&q_low);
            if !hit {
                continue;
            }
        }
        total_cnt += 1;
        if item.enabled {
            enabled_cnt += 1;
        }
        if item.broken {
            broken_cnt += 1;
        }
        let status_ok = match state.startup.app_status_idx {
            1 => item.enabled,
            2 => !item.enabled,
            3 => item.broken,
            _ => true,
        };
        if status_ok {
            cache.filtered.push(i);
        }
    }
    cache.version = state.startup.snapshot_version;
    cache.query.clone_from(&state.startup.app_query);
    cache.loc_idx = state.startup.app_loc_idx;
    cache.status_idx = state.startup.app_status_idx;
    cache.total_cnt = total_cnt;
    cache.enabled_cnt = enabled_cnt;
    cache.broken_cnt = broken_cnt;
    cache.valid = true;
}

pub(super) fn render_apps_tab(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let loc_labels = [
        t_pub(MsgKey::StartupLocAll),
        t_pub(MsgKey::StartupLocHkcu),
        t_pub(MsgKey::StartupLocHklm),
        t_pub(MsgKey::StartupLocFolder),
        t_pub(MsgKey::StartupLocUwp),
    ];
    let loc_refs: Vec<&str> = loc_labels.iter().map(String::as_str).collect();

    ui.row()
        .w_fill()
        .items_center()
        .gap(8.0)
        .mb(8.0)
        .body(|ui| {
            crate::ui::widgets::search_input(
                ui,
                &mut state.startup.app_query,
                crate::t_str(MsgKey::StartupAppsSearchPh),
                Sizing::FILL,
            );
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

    let (total_cnt, enabled_cnt, broken_cnt) = APPS_FILTER_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        ensure_apps_cache(state, &mut cache);
        (cache.total_cnt, cache.enabled_cnt, cache.broken_cnt)
    });
    let disabled_cnt = total_cnt.saturating_sub(enabled_cnt);

    ui.row()
        .w_fill()
        .items_center()
        .gap(5.0)
        .mb(10.0)
        .body(|ui| {
            let chips = [
                (
                    0usize,
                    format!("{} {total_cnt}", crate::t_str(MsgKey::CtxmFilterAll)),
                    true,
                ),
                (
                    1,
                    format!(
                        "{} {enabled_cnt}",
                        crate::t_str(MsgKey::StartupStatusEnabled)
                    ),
                    true,
                ),
                (
                    2,
                    format!(
                        "{} {disabled_cnt}",
                        crate::t_str(MsgKey::StartupStatusDisabled)
                    ),
                    true,
                ),
                (
                    3,
                    format!("{} {broken_cnt}", crate::t_str(MsgKey::StartupStatusBroken)),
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

    let filtered: Vec<usize> = APPS_FILTER_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        ensure_apps_cache(state, &mut cache);
        cache.filtered.clone()
    });

    if filtered.is_empty() {
        let has_flt = !state.startup.app_query.is_empty()
            || state.startup.app_loc_idx != 0
            || state.startup.app_status_idx != 0;
        if empty_filter_card(
            ui,
            p,
            IconName::Rocket,
            crate::t_str(MsgKey::StartupAppsEmpty),
            has_flt,
            crate::t_str(MsgKey::BtnClearFilters),
        ) {
            state.startup.app_query.clear();
            state.startup.app_loc_idx = 0;
            state.startup.app_status_idx = 0;
        }
        return;
    }

    let mut open_id: Option<String> = None;
    let mut toggle_req: Option<usize> = None;

    const ROW_H: f32 = 52.0;
    l1_virtual_list(
        ui,
        p,
        "list_avail_h:startup_apps",
        filtered.len(),
        ROW_H,
        |ui, pos| {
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
                                        crate::ui::widgets::truncated_text(
                                            ui, &item.name, FS_BODY, p.text1, true, false, 18,
                                        );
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
                                                crate::t_str(MsgKey::StartupStatusBroken),
                                                TagTone::Warning,
                                            );
                                        }
                                        if pending_del {
                                            pill_tag(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StagePendingDelete),
                                                TagTone::Warning,
                                            );
                                        } else if pending_toggle.is_some() {
                                            let badge = if shown_on {
                                                t_pub(MsgKey::StagePendingEnable)
                                            } else {
                                                t_pub(MsgKey::StagePendingDisable)
                                            };
                                            pill_tag(ui, p, &badge, TagTone::Warning);
                                        }
                                    });
                                    let sub = format!("{} · {}", item.publisher, item.command);
                                    crate::ui::widgets::truncated_text(
                                        ui, &sub, FS_SUB, p.text3, false, false, 24,
                                    );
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
        },
    );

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
                    state.startup.snapshot_version = state.startup.snapshot_version.wrapping_add(1);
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
