use super::*;
use processes::PickItem;

pub(super) fn render_selected_process_chips(
    ui: &mut Ui<'_>,
    processes: &mut Vec<auto::ProcessTarget>,
    full_width: bool,
) {
    let mut flow = ui.flow().gap(6.0);
    flow = if full_width {
        flow.w_fill()
    } else {
        flow.w(Sizing::FILL).pt(2.0)
    };
    flow.body(|ui| {
        processes.retain(|target| !ui.badge(&target.executable).closable().closed());
    });
}

pub(crate) const SLOT_AUTO_PICKER: &str = "auto.picker";

pub(super) fn open_inline_picker(drawer: &mut AutoDrawer) {
    drawer.picker_backup = drawer.draft.processes.clone();
    drawer.picker_query.clear();
    drawer.picker_open = true;
    drawer.picker_flip = !drawer.picker_flip;
    drawer.picker_error = None;
    spawn_process_refresh(drawer);
}

fn spawn_process_refresh(drawer: &mut AutoDrawer) {
    drawer.picker_loading = true;
    let selected = drawer.draft.processes.clone();
    let rt = crate::app::AppRuntime::global();
    rt.tasks().spawn_latest(SLOT_AUTO_PICKER, move |token| {
        let res = processes::list_running_processes(&selected);
        match res {
            Ok(mut items) => {
                if !token.is_cancelled() {
                    crate::app::AppRuntime::global().bus().publish(
                        crate::app::AppEvent::TaskFinished {
                            slot: SLOT_AUTO_PICKER.to_string(),
                            generation: token.generation(),
                            payload: Box::new(Ok::<Vec<PickItem>, String>(items.clone())),
                        },
                    );
                }
                if !token.is_cancelled() {
                    processes::enrich_descriptions(&mut items);
                }
                Ok::<Vec<PickItem>, String>(items)
            }
            Err(err) => Err(err),
        }
    });
}

pub(crate) fn on_picker_finished(state: &mut UiState, res: Result<Vec<PickItem>, String>) {
    let Some(drawer) = state.auto_drawer.as_mut() else {
        return;
    };
    drawer.picker_loading = false;
    match res {
        Ok(items) => {
            drawer.picker_items = items;
            drawer.picker_cache_dirty = true;
            drawer.picker_error = None;
        }
        Err(err) => {
            drawer.picker_error = Some(err);
        }
    }
}

pub(super) fn render_inline_process_picker(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    drawer: &mut AutoDrawer,
    want_browse_exe: &mut bool,
) {
    // Search bar + Refresh + Browse EXE
    ui.row()
        .w_fill()
        .items_center()
        .gap(6.0)
        .py(10.0)
        .body(|ui| {
            ui.text_input(&mut drawer.picker_query)
                .small()
                .w(Sizing::FILL)
                .max_length(128)
                .icon(IconName::Search)
                .clearable()
                .placeholder(crate::t_str(MsgKey::ProcessPickerSearchHint));
            let refresh_tip = t_pub(MsgKey::TipProcessRefresh);
            if outline_icon_btn(ui, IconName::Refresh, &refresh_tip, false) {
                spawn_process_refresh(drawer);
            }
            if ui
                .button(t_pub(MsgKey::ProcessPickerBrowse))
                .outline()
                .small()
                .tooltip(crate::t_str(MsgKey::TipProcessBrowse))
                .clicked()
            {
                *want_browse_exe = true;
            }
        });

    if let Some(err) = &drawer.picker_error {
        ui.column().w_fill().pb(8.0).body(|ui| {
            ui.alert(err).danger();
        });
    }

    drawer.refresh_picker_cache();
    let selected_keys: std::collections::HashSet<String> =
        drawer.draft.processes.iter().map(|t| t.key()).collect();

    ui.scroll()
        .w_fill()
        .h(Sizing::FILL)
        .pb(10.0)
        .pr(10.0)
        .body(|ui| {
            l1_card(ui, p, |ui| {
                if drawer.picker_loading && drawer.picker_items.is_empty() {
                    loading_state(ui, p, crate::t_str(MsgKey::ProcessPickerLoading));
                    return;
                }
                if drawer.picker_cached_indices.is_empty() {
                    ui.column().w_fill().py(20.0).body(|ui| {
                        ui.empty(crate::t_str(MsgKey::ProcessPickerNoResultsTitle))
                            .icon(IconName::Search)
                            .description(t_pub(MsgKey::ProcessPickerNoResultsSub));
                    });
                    return;
                }
                let mut toggle_action: Option<(auto::ProcessTarget, bool)> = None;
                for (pos, &item_idx) in drawer.picker_cached_indices.iter().enumerate() {
                    let item = &drawer.picker_items[item_idx];
                    if pos > 0 {
                        row_divider(ui, p);
                    }
                    let key = item.target.key();
                    let mut checked = selected_keys.contains(&key);
                    let mut row_clicked = false;
                    let mut cb_changed = false;
                    ui.row().w_fill().px(3.0).py(3.0).body(|ui| {
                        row_clicked =
                            ui.row()
                                .w_fill()
                                .h(42.0)
                                .justify_between()
                                .items_center()
                                .gap(8.0)
                                .px(8.0)
                                .rounded(R_ROW)
                                .row_interactive(p)
                                .body_with_response(|ui| {
                                    render_app_icon(
                                        ui,
                                        p,
                                        item.icon.as_ref(),
                                        item.icon_light_glyph,
                                        item.icon_dark_glyph,
                                        AppIconStyle::filled(IconName::Terminal, p.l2, p.text3),
                                    );
                                    ui.column().w(Sizing::FILL).justify_center().gap(1.0).body(
                                        |ui| {
                                            ui.row().items_center().gap(6.0).body(|ui| {
                                                let mut nm_el = ui
                                                    .text(&item.name)
                                                    .mono()
                                                    .text_size(FS_CTRL)
                                                    .font_medium()
                                                    .text_color(p.text1)
                                                    .truncate();
                                                if crate::ui::widgets::text_display_cols(&item.name)
                                                    >= 14
                                                {
                                                    nm_el = nm_el.tooltip(&item.name);
                                                }
                                                drop(nm_el);
                                                if item.count > 0 {
                                                    pill_tag(
                                                        ui,
                                                        p,
                                                        &t_args(
                                                            MsgKey::AutoProcInstances,
                                                            &[&item.count.to_string()],
                                                        ),
                                                        TagTone::Neutral,
                                                    );
                                                }
                                            });
                                            if !item.description.is_empty() {
                                                let mut d_el = ui
                                                    .text(&item.description)
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text2)
                                                    .truncate();
                                                if crate::ui::widgets::text_display_cols(
                                                    &item.description,
                                                ) >= 16
                                                {
                                                    d_el = d_el.tooltip(&item.description);
                                                }
                                                drop(d_el);
                                            }
                                        },
                                    );
                                    cb_changed = ui.checkbox(&mut checked, "").changed();
                                    if cb_changed {
                                        toggle_action = Some((item.target.clone(), checked));
                                    }
                                })
                                .clicked();
                    });
                    if row_clicked && !cb_changed {
                        toggle_action = Some((item.target.clone(), !selected_keys.contains(&key)));
                    }
                }
                if let Some((target, next)) = toggle_action {
                    toggle_draft_proc(drawer, &target, next);
                }
            });
        });

    ui.separator();
    let sel_count = drawer.draft.processes.len();
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(8.0)
        .pt(10.0)
        .body(|ui| {
            ui.row().items_center().gap(6.0).body(|ui| {
                ui.text(t_args(
                    MsgKey::ProcessPickerSelected,
                    &[&sel_count.to_string()],
                ))
                .text_size(FS_SUB)
                .tabular_nums(true)
                .text_color(p.text2);
                if sel_count > 0 && ghost_accent_btn(ui, p, crate::t_str(MsgKey::BtnClearSelection), None)
                {
                    drawer.draft.processes.clear();
                }
            });
            ui.row().items_center().gap(8.0).body(|ui| {
                if ui
                    .button(t_pub(MsgKey::CommonCancel))
                    .outline()
                    .small()
                    .clicked()
                {
                    drawer.draft.processes = drawer.picker_backup.clone();
                    drawer.picker_open = false;
                    drawer.picker_flip = !drawer.picker_flip;
                    crate::app::AppRuntime::global()
                        .tasks()
                        .cancel(SLOT_AUTO_PICKER);
                }
                let confirm_lbl = if sel_count > 0 {
                    t_args(MsgKey::ProcessPickerConfirmCount, &[&sel_count.to_string()])
                } else {
                    t_pub(MsgKey::ProcessPickerConfirm)
                };
                if ui.button(confirm_lbl).primary().small().clicked() {
                    drawer.picker_open = false;
                    drawer.picker_flip = !drawer.picker_flip;
                    crate::app::AppRuntime::global()
                        .tasks()
                        .cancel(SLOT_AUTO_PICKER);
                }
            });
        });
}

fn toggle_draft_proc(drawer: &mut AutoDrawer, target: &auto::ProcessTarget, enable: bool) {
    let key = target.key();
    if enable {
        if !drawer.draft.processes.iter().any(|t| t.key() == key) {
            if drawer.draft.processes.len() >= auto::MAX_PROCESSES_PER_RULE {
                drawer.picker_error = Some(t_args(
                    MsgKey::ProcessPickerLimit,
                    &[&auto::MAX_PROCESSES_PER_RULE.to_string()],
                ));
                return;
            }
            drawer.draft.processes.push(target.clone());
        }
    } else {
        drawer.draft.processes.retain(|t| t.key() != key);
    }
    drawer.picker_error = None;
}
