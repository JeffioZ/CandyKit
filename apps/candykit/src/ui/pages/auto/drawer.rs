use super::*;

pub fn render_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    // Handle Browse EXE FileDialog result
    if let Some([path]) = ui.file_dialog_result("browse_process_exe")
        && let Some(drawer) = state.auto_drawer.as_mut()
    {
        match processes::validate_exe_path(path) {
            Ok(target) => {
                // Path target replaces equivalent name target
                drawer.draft.processes.retain(|t| {
                    !(t.kind == auto::MATCH_NAME
                        && t.executable.eq_ignore_ascii_case(&target.executable))
                        && t.key() != target.key()
                });
                if drawer.draft.processes.len() < auto::MAX_PROCESSES_PER_RULE {
                    drawer.draft.processes.push(target.clone());
                    if !drawer
                        .picker_items
                        .iter()
                        .any(|i| i.target.key() == target.key())
                    {
                        let desc = processes::file_description(&target.path).unwrap_or_default();
                        let mut tmp_cache = std::collections::HashMap::new();
                        let (icon, icon_light_glyph, icon_dark_glyph) =
                            crate::startup::extract_app_icon(&target.path, &mut tmp_cache);
                        drawer.picker_items.insert(
                            0,
                            processes::PickItem {
                                name: target.path.clone(),
                                description: desc,
                                count: 0,
                                icon,
                                icon_light_glyph,
                                icon_dark_glyph,
                                target,
                            },
                        );
                        drawer.picker_cache_dirty = true;
                    }
                    drawer.picker_error = None;
                } else {
                    drawer.picker_error = Some(t_args(
                        MsgKey::ProcessPickerLimit,
                        &[&auto::MAX_PROCESSES_PER_RULE.to_string()],
                    ));
                }
            }
            Err(err) => drawer.picker_error = Some(err),
        }
    }

    // Intercept Escape/scrim dismissal: if inside inline Process Picker, pop
    // back to the edit form first; if form has unsaved edits, confirm discard!
    if ui.dialog_dismissed("auto_drawer") && state.auto_drawer.as_ref().is_some_and(|d| !d.closing)
    {
        let picker_open = state.auto_drawer.as_ref().is_some_and(|d| d.picker_open);
        let dirty = state.auto_drawer.as_ref().is_some_and(AutoDrawer::is_dirty);
        if picker_open {
            if let Some(d) = state.auto_drawer.as_mut() {
                d.draft.processes = d.picker_backup.clone();
                d.picker_open = false;
                d.picker_flip = !d.picker_flip;
                crate::app::AppRuntime::global()
                    .tasks()
                    .cancel(SLOT_AUTO_PICKER);
            }
            ui.open_dialog("auto_drawer");
        } else if dirty {
            ui.open_dialog("auto_drawer");
            state.open_confirm(ConfirmModal::DiscardAutoDrawer);
        } else if let Some(d) = state.auto_drawer.as_mut() {
            d.closing = true;
        }
    }

    if state.auto_drawer.is_none() {
        return;
    }

    let mut request_close = false;
    let mut force_close = false;
    let mut save_now = false;
    let mut want_browse_exe = false;
    let mut drawn = false;

    let sheet_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);
    ui.with_theme_body(sheet_th, |ui| {
        ui.sheet("auto_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                drawn = true;
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        let Some(drawer) = state.auto_drawer.as_mut() else {
                            return;
                        };

                        // ---- Drawer Header ---------------------------------
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .gap(8.0)
                            .pb(10.0)
                            .body(|ui| {
                                ui.row().w(Sizing::FILL).items_center().gap(6.0).body(|ui| {
                                    if drawer.picker_open {
                                        let back_tip = t_pub(MsgKey::BtnBackEdit);
                                        if ghost_icon_btn(
                                            ui,
                                            p,
                                            IconName::ChevronLeft,
                                            &back_tip,
                                            false,
                                            false,
                                        ) {
                                            drawer.draft.processes = drawer.picker_backup.clone();
                                            drawer.picker_open = false;
                                            drawer.picker_flip = !drawer.picker_flip;
                                            crate::app::AppRuntime::global()
                                                .tasks()
                                                .cancel(SLOT_AUTO_PICKER);
                                        }
                                        let title = t_pub(MsgKey::ProcessPickerHeading);
                                        let mut t_el = ui
                                            .text(&title)
                                            .w(Sizing::FILL)
                                            .text_size(FS_MODAL)
                                            .font_semibold()
                                            .text_color(p.text1)
                                            .truncate();
                                        if crate::ui::widgets::text_display_cols(&title) >= 14 {
                                            t_el = t_el.tooltip(&title);
                                        }
                                        drop(t_el);
                                    } else {
                                        let title = if drawer.editing_id.is_some() {
                                            t_pub(MsgKey::AutomationEditTitle)
                                        } else {
                                            t_pub(MsgKey::AutomationNewTitle)
                                        };
                                        let mut t_el = ui
                                            .text(&title)
                                            .w(Sizing::FILL)
                                            .text_size(FS_MODAL)
                                            .font_semibold()
                                            .text_color(p.text1)
                                            .truncate();
                                        if crate::ui::widgets::text_display_cols(&title) >= 14 {
                                            t_el = t_el.tooltip(&title);
                                        }
                                        drop(t_el);
                                    }
                                });

                                if !drawer.picker_open
                                    && ghost_icon_btn(
                                        ui,
                                        p,
                                        IconName::Close,
                                        crate::t_str(MsgKey::BtnClose),
                                        false,
                                        false,
                                    )
                                {
                                    request_close = true;
                                }
                            });

                        ui.separator();

                        let raw_sub = ui.animate_with(
                            "auto_picker_subview",
                            if drawer.picker_flip { 1.0 } else { 0.0 },
                            decel(0.14, state.reduced_motion),
                        );
                        let sub_t = if drawer.picker_flip {
                            raw_sub
                        } else {
                            1.0 - raw_sub
                        };
                        let sub_opacity = (0.40 + 0.60 * sub_t).clamp(0.0, 1.0);
                        ui.column()
                            .w_fill()
                            .h(Sizing::FILL)
                            .opacity(sub_opacity)
                            .body(|ui| {
                                if drawer.picker_open {
                                    render_inline_process_picker(
                                        ui,
                                        p,
                                        drawer,
                                        &mut want_browse_exe,
                                    );
                                } else {
                                    render_auto_form(
                                        ui,
                                        p,
                                        drawer,
                                        &mut request_close,
                                        &mut save_now,
                                    );
                                }
                            });
                    });
                });
            });
    });

    if want_browse_exe {
        crate::ui::prepare_file_dialog(ui, state);
        let dlg = FileDialog::open_file()
            .title(t_pub(MsgKey::ProcessPickerBrowseTitle))
            .filter(t_pub(MsgKey::ProcessPickerExeFilter), &["exe"]);
        ui.show_file_dialog("browse_process_exe", dlg);
    }

    if save_now && let Some(drawer) = state.auto_drawer.as_mut() {
        if let Some((_, msg)) = rules::validate_draft(&drawer.draft, drawer.previous.as_ref()) {
            drawer.error = Some(msg);
        } else {
            let base = crate::runtime::lock(&crate::automation::RULES).clone();
            let mut proposed = base.clone();
            if let Some(id) = &drawer.editing_id {
                if let Some(slot) = proposed.iter_mut().find(|r| &r.id == id) {
                    *slot = drawer.draft.clone();
                } else {
                    proposed.insert(0, drawer.draft.clone());
                }
            } else {
                proposed.insert(0, drawer.draft.clone());
            }
            match rules::save_rules_to_config(&base, proposed) {
                Ok(()) => {
                    crate::apply_stay_awake();
                    crate::refresh_status();
                    force_close = true;
                }
                Err(err) => {
                    drawer.error = Some(err);
                }
            }
        }
    }

    if force_close {
        if let Some(d) = state.auto_drawer.as_mut() {
            d.closing = true;
        }
        ui.close_dialog("auto_drawer");
    } else if request_close {
        if state.auto_drawer.as_ref().is_some_and(AutoDrawer::is_dirty) {
            state.open_confirm(ConfirmModal::DiscardAutoDrawer);
        } else {
            if let Some(d) = state.auto_drawer.as_mut() {
                d.closing = true;
            }
            ui.close_dialog("auto_drawer");
        }
    } else if state.auto_drawer.as_ref().is_some_and(|d| d.closing) && !drawn {
        state.auto_drawer = None;
    }
}

fn render_auto_form(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    drawer: &mut AutoDrawer,
    close_now: &mut bool,
    save_now: &mut bool,
) {
    let is_state_action = auto::is_state_action(&drawer.draft.action);
    let is_proc_trig = matches!(
        drawer.draft.trigger.as_str(),
        auto::TRIGGER_PROCESS_RUNNING
            | auto::TRIGGER_PROCESS_STARTED
            | auto::TRIGGER_PROCESS_EXITED
    );
    let is_time_window = drawer.draft.trigger == auto::TRIGGER_TIME_WINDOW;
    let is_once = drawer.draft.trigger == auto::TRIGGER_ONCE;
    let is_daily = drawer.draft.trigger == auto::TRIGGER_DAILY;
    let is_weekly = drawer.draft.trigger == auto::TRIGGER_WEEKLY;
    let is_battery = drawer.draft.trigger == auto::TRIGGER_BATTERY_BELOW;
    let has_trigger_fields =
        is_proc_trig || is_time_window || is_once || is_daily || is_weekly || is_battery;
    let has_options = drawer.draft.action == auto::ACTION_STAY_AWAKE
        || drawer.draft.action == auto::ACTION_ENABLE_IDLE
        || !is_state_action;

    let mut want_open_picker = false;
    let draft_before = drawer.error.is_some().then(|| drawer.draft.clone());

    // Scrollable grouped L1 cards (10px right gutter keeps cards clear of scrollbar)
    ui.scroll()
        .w_fill()
        .h(Sizing::FILL)
        .py(12.0)
        .pr(10.0)
        .gap(12.0)
        .body(|ui| {
            // ---- Card 1: Basic Settings ------------------------------------
            sheet_card(ui, p, crate::t_str(MsgKey::AutomationBasics), |ui| {
                ui.column().w_fill().gap(4.0).body(|ui| {
                    ui.text(crate::t_str(MsgKey::AutomationName))
                        .text_size(FS_SUB)
                        .font_medium()
                        .text_color(p.text2);
                    ui.text_input(&mut drawer.draft.name)
                        .small()
                        .w_fill()
                        .max_length(80)
                        .placeholder(crate::t_str(MsgKey::AutomationNamePlaceholder));
                });

                let mut action_choices = Vec::new();
                for k in rules::action_keys() {
                    if k == auto::ACTION_LOCK {
                        action_choices.push(MenuChoice::Sep);
                    }
                    action_choices.push(MenuChoice::Option {
                        value: k.to_string(),
                        label: rules::action_label(k),
                    });
                }
                let trig_keys = rules::trigger_keys_for(&drawer.draft.action);
                if !trig_keys.contains(&drawer.draft.trigger.as_str()) {
                    drawer.draft.trigger = trig_keys[0].to_string();
                }
                let mut trig_choices = Vec::new();
                let mut prev_group = 0u8;
                for (i, k) in trig_keys.iter().enumerate() {
                    let grp = match *k {
                        auto::TRIGGER_PROCESS_RUNNING
                        | auto::TRIGGER_PROCESS_STARTED
                        | auto::TRIGGER_PROCESS_EXITED => 1,
                        auto::TRIGGER_TIME_WINDOW
                        | auto::TRIGGER_ONCE
                        | auto::TRIGGER_DAILY
                        | auto::TRIGGER_WEEKLY => 2,
                        _ => 3,
                    };
                    if i > 0 && grp != prev_group {
                        trig_choices.push(MenuChoice::Sep);
                    }
                    prev_group = grp;
                    trig_choices.push(MenuChoice::Option {
                        value: (*k).to_string(),
                        label: rules::trigger_label(k),
                    });
                }

                ui.grid_cols(2).w_fill().gap(8.0).body(|ui| {
                    ui.column().w_fill().gap(4.0).body(|ui| {
                        ui.text(crate::t_str(MsgKey::AutomationAction))
                            .text_size(FS_SUB)
                            .font_medium()
                            .text_color(p.text2);
                        let cur_lbl = rules::action_label(&drawer.draft.action);
                        if let Some(picked) = menu_select(
                            ui,
                            p,
                            &cur_lbl,
                            &drawer.draft.action,
                            &action_choices,
                            Sizing::FILL,
                            false,
                            Some(crate::t_str(MsgKey::TipAutomationAction)),
                        ) {
                            drawer.draft.action = picked;
                            let valid = rules::trigger_keys_for(&drawer.draft.action);
                            if !valid.contains(&drawer.draft.trigger.as_str()) {
                                drawer.draft.trigger = valid[0].to_string();
                            }
                            drawer.error = None;
                        }
                    });
                    ui.column().w_fill().gap(4.0).body(|ui| {
                        ui.text(crate::t_str(MsgKey::AutomationTrigger))
                            .text_size(FS_SUB)
                            .font_medium()
                            .text_color(p.text2);
                        let cur_lbl = rules::trigger_label(&drawer.draft.trigger);
                        if let Some(picked) = menu_select(
                            ui,
                            p,
                            &cur_lbl,
                            &drawer.draft.trigger,
                            &trig_choices,
                            Sizing::FILL,
                            false,
                            None,
                        ) {
                            drawer.draft.trigger = picked;
                            if drawer.draft.trigger == auto::TRIGGER_ONCE
                                && drawer.draft.date.is_empty()
                                && let Some((date, time)) = rules::scheduled_after(30)
                            {
                                drawer.draft.date = date;
                                drawer.draft.time = time;
                            }
                            if drawer.draft.trigger == auto::TRIGGER_TIME_WINDOW
                                && drawer.draft.end_time.is_empty()
                            {
                                drawer.draft.end_time = "18:00".into();
                            }
                            if drawer.draft.trigger == auto::TRIGGER_BATTERY_BELOW
                                && drawer.draft.battery_level == 0
                            {
                                drawer.draft.battery_level = 15;
                            }
                            drawer.error = None;
                        }
                    });
                });
            });

            // ---- Card 2: Trigger Conditions --------------------------------
            if has_trigger_fields {
                let d = &mut drawer.draft;
                let err_slot = &mut drawer.error;
                sheet_card(ui, p, crate::t_str(MsgKey::AutomationTriggerConditions), |ui| {
                    if is_once {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .gap(6.0)
                            .body(|ui| {
                                ui.text(crate::t_str(MsgKey::AutoDateTime))
                                    .text_size(FS_CTRL)
                                    .font_medium()
                                    .text_color(p.text1);
                                ui.row().items_center().gap(6.0).body(|ui| {
                                    let mut date_opt = parse_cpui_date(&d.date);
                                    if ui.date_picker(&mut date_opt).w(124.0).changed()
                                        && let Some(dt) = date_opt
                                    {
                                        d.date = format_cpui_date(dt);
                                        *err_slot = None;
                                    }
                                    if time_hhmm_input(ui, &mut d.time, "23:30", None) {
                                        *err_slot = None;
                                    }
                                });
                            });
                    }

                    if is_daily || is_weekly {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .body(|ui| {
                                ui.text(crate::t_str(MsgKey::AutoExecTime24))
                                    .text_size(FS_CTRL)
                                    .font_medium()
                                    .text_color(p.text1);
                                if time_hhmm_input(ui, &mut d.time, "23:30", None) {
                                    *err_slot = None;
                                }
                            });
                    }

                    if is_time_window {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .body(|ui| {
                                ui.text(crate::t_str(MsgKey::AutoActiveWindow))
                                    .text_size(FS_CTRL)
                                    .font_medium()
                                    .text_color(p.text1);
                                ui.row().items_center().gap(6.0).body(|ui| {
                                    time_hhmm_input(ui, &mut d.time, "09:00", None);
                                    ui.text("–").text_color(p.text3);
                                    time_hhmm_input(ui, &mut d.end_time, "18:00", None);
                                });
                            });
                    }

                    if is_time_window || is_weekly {
                        ui.column().w_fill().gap(6.0).body(|ui| {
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .body(|ui| {
                                    ui.text(crate::t_str(MsgKey::AutoWeekdays))
                                        .text_size(FS_SUB)
                                        .font_medium()
                                        .text_color(p.text2);
                                    ui.row().gap(4.0).body(|ui| {
                                        if ghost_accent_btn(
                                            ui,
                                            p,
                                            crate::t_str(MsgKey::AutomationDaysWorkdays),
                                            None,
                                        ) {
                                            d.days = vec![
                                                "mon".into(),
                                                "tue".into(),
                                                "wed".into(),
                                                "thu".into(),
                                                "fri".into(),
                                            ];
                                        }
                                        if ghost_accent_btn(
                                            ui,
                                            p,
                                            crate::t_str(MsgKey::AutomationDaysEveryday),
                                            None,
                                        ) {
                                            d.days = WEEKDAYS
                                                .iter()
                                                .map(|(k, _)| (*k).to_string())
                                                .collect();
                                        }
                                    });
                                });
                            ui.flow().w_fill().gap(4.0).body(|ui| {
                                let reduced = ui.theme().motion == 0.0;
                                for (day_key, lbl_key) in WEEKDAYS {
                                    let on = d.days.iter().any(|x| x == day_key);
                                    if day_chip(ui, day_key, p, &t_pub(lbl_key), on, reduced) {
                                        if on {
                                            d.days.retain(|x| x != day_key);
                                        } else {
                                            d.days.push(day_key.to_string());
                                        }
                                    }
                                }
                            });
                        });
                    }

                    if is_battery {
                        let mut level = d.battery_level.clamp(1, 95);
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .body(|ui| {
                                ui.text(crate::t_str(MsgKey::AutomationBatteryLevel))
                                    .text_size(FS_CTRL)
                                    .font_medium()
                                    .text_color(p.text1);
                                if int_input(ui, "auto_bat_level", &mut level, 1, 95, None) {
                                    d.battery_level = level;
                                }
                            });
                    }

                    if is_proc_trig {
                        let logic_keys = rules::logic_keys();
                        let logic_labels: Vec<String> =
                            logic_keys.iter().map(|k| rules::logic_label(k)).collect();
                        let logic_refs: Vec<&str> =
                            logic_labels.iter().map(String::as_str).collect();
                        if d.process_logic.is_empty() {
                            d.process_logic = auto::LOGIC_ANY.into();
                        }
                        let logic_idx = logic_keys
                            .iter()
                            .position(|k| *k == d.process_logic)
                            .unwrap_or(0);
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .body(|ui| {
                                ui.text(crate::t_str(MsgKey::AutoMatchLogic))
                                    .text_size(FS_CTRL)
                                    .font_medium()
                                    .text_color(p.text1);
                                if let Some(next) = select_index(
                                    ui,
                                    logic_idx,
                                    &logic_refs,
                                    Sizing::Fixed(W_CTRL_SM),
                                    false,
                                    Some(crate::t_str(MsgKey::TipProcessLogic)),
                                ) {
                                    d.process_logic = logic_keys[next].into();
                                }
                            });
                        if d.processes.is_empty() {
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .gap(8.0)
                                .body(|ui| {
                                    let empty_proc = t_pub(MsgKey::AutomationNoProcesses);
                                    let mut ep_el = ui
                                        .text(&empty_proc)
                                        .text_size(FS_SUB)
                                        .text_color(p.text2)
                                        .w(Sizing::FILL)
                                        .truncate();
                                    if crate::ui::widgets::text_display_cols(&empty_proc) >= 16 {
                                        ep_el = ep_el.tooltip(&empty_proc);
                                    }
                                    drop(ep_el);
                                    if ui
                                        .button(t_pub(MsgKey::AutomationChooseProcesses))
                                        .small()
                                        .clicked()
                                    {
                                        want_open_picker = true;
                                    }
                                });
                        } else {
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_start()
                                .gap(8.0)
                                .body(|ui| {
                                    render_selected_process_chips(ui, &mut d.processes, false);
                                    if ui
                                        .button(t_pub(MsgKey::AutomationChooseProcesses))
                                        .small()
                                        .clicked()
                                    {
                                        want_open_picker = true;
                                    }
                                });
                        }
                    }
                });
            }

            // ---- Card 3: Action Options ------------------------------------
            if has_options {
                let d = &mut drawer.draft;
                sheet_card(ui, p, crate::t_str(MsgKey::AutomationActionOptions), |ui| {
                    if d.action == auto::ACTION_STAY_AWAKE {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .body(|ui| {
                                ui.text(crate::t_str(MsgKey::AutomationKeepScreen))
                                    .text_size(FS_CTRL)
                                    .font_medium()
                                    .text_color(p.text1);
                                ui.switch(&mut d.keep_screen_on, "").min_h(28.0);
                            });
                    }
                    if d.action == auto::ACTION_ENABLE_IDLE {
                        let mut mins = if d.idle_minutes <= 0 {
                            auto::DEFAULT_IDLE_MINUTES
                        } else {
                            d.idle_minutes
                        };
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .body(|ui| {
                                ui.text(crate::t_str(MsgKey::AutomationIdleMinutes))
                                    .text_size(FS_CTRL)
                                    .font_medium()
                                    .text_color(p.text1);
                                if int_input(
                                    ui,
                                    "auto_idle_mins",
                                    &mut mins,
                                    1,
                                    auto::MAX_IDLE_MINUTES,
                                    None,
                                ) {
                                    d.idle_minutes = mins;
                                }
                            });
                    }
                    if !is_state_action {
                        let mut warn = d.warning_seconds.clamp(auto::MIN_WARNING_SECONDS, 3600);
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .body(|ui| {
                                ui.text(crate::t_str(MsgKey::AutomationWarningSeconds))
                                    .text_size(FS_CTRL)
                                    .font_medium()
                                    .text_color(p.text1);
                                if int_input(
                                    ui,
                                    "auto_warn_secs",
                                    &mut warn,
                                    auto::MIN_WARNING_SECONDS,
                                    3600,
                                    Some(crate::t_str(MsgKey::TipWarningSeconds)),
                                ) {
                                    d.warning_seconds = warn;
                                }
                            });

                        // Optional process guard for scheduled / system-event triggers
                        if !is_proc_trig {
                            ui.column().w_fill().gap(6.0).body(|ui| {
                                ui.row()
                                    .w_fill()
                                    .justify_between()
                                    .items_center()
                                    .gap(8.0)
                                    .body(|ui| {
                                        ui.text(crate::t_str(MsgKey::AutomationOptionalProcess))
                                            .text_size(FS_CTRL)
                                            .font_medium()
                                            .text_color(p.text1);
                                        ui.row().items_center().gap(4.0).body(|ui| {
                                            if !d.processes.is_empty()
                                                && ghost_icon_btn(
                                                    ui,
                                                    p,
                                                    IconName::Close,
                                                    crate::t_str(MsgKey::TipClearProcesses),
                                                    true,
                                                    false,
                                                )
                                            {
                                                d.processes.clear();
                                            }
                                            if ui
                                                .button(t_pub(MsgKey::AutomationChooseProcesses))
                                                .small()
                                                .tooltip(crate::t_str(MsgKey::TipChooseProcesses))
                                                .clicked()
                                            {
                                                want_open_picker = true;
                                            }
                                        });
                                    });
                                if !d.processes.is_empty() {
                                    render_selected_process_chips(ui, &mut d.processes, true);
                                    let logic_keys = rules::logic_keys();
                                    let logic_labels: Vec<String> =
                                        logic_keys.iter().map(|k| rules::logic_label(k)).collect();
                                    let logic_refs: Vec<&str> =
                                        logic_labels.iter().map(String::as_str).collect();
                                    if d.process_logic.is_empty() {
                                        d.process_logic = auto::LOGIC_ANY.into();
                                    }
                                    let logic_idx = logic_keys
                                        .iter()
                                        .position(|k| *k == d.process_logic)
                                        .unwrap_or(0);
                                    ui.row()
                                        .w_fill()
                                        .justify_between()
                                        .items_center()
                                        .body(|ui| {
                                            ui.text(crate::t_str(MsgKey::AutoMatchLogic))
                                                .text_size(FS_CTRL)
                                                .font_medium()
                                                .text_color(p.text1);
                                            if let Some(next) = select_index(
                                                ui,
                                                logic_idx,
                                                &logic_refs,
                                                Sizing::Fixed(W_CTRL_SM),
                                                false,
                                                Some(crate::t_str(MsgKey::TipProcessLogic)),
                                            ) {
                                                d.process_logic = logic_keys[next].into();
                                            }
                                        });
                                }
                            });
                        }

                        if d.blocked_policy.is_empty() {
                            d.blocked_policy = auto::BLOCKED_SKIP.into();
                        }
                        let has_proc_guard = !is_proc_trig && !d.processes.is_empty();
                        if has_proc_guard {
                            let blocked_keys = rules::blocked_keys();
                            let blocked_labels: Vec<String> = blocked_keys
                                .iter()
                                .map(|k| rules::blocked_label(k))
                                .collect();
                            let blocked_refs: Vec<&str> =
                                blocked_labels.iter().map(String::as_str).collect();
                            let blocked_idx = blocked_keys
                                .iter()
                                .position(|k| *k == d.blocked_policy)
                                .unwrap_or(0);
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .body(|ui| {
                                    ui.text(crate::t_str(MsgKey::AutomationBlockedPolicy))
                                        .text_size(FS_CTRL)
                                        .font_medium()
                                        .text_color(p.text1);
                                    if let Some(next) = select_index(
                                        ui,
                                        blocked_idx,
                                        &blocked_refs,
                                        Sizing::Fixed(W_CTRL_SM),
                                        false,
                                        Some(crate::t_str(MsgKey::TipBlockedPolicy)),
                                    ) {
                                        d.blocked_policy = blocked_keys[next].into();
                                    }
                                });

                            if d.blocked_policy == auto::BLOCKED_WAIT {
                                let mut max_wait = if d.max_wait_minutes <= 0 {
                                    60
                                } else {
                                    d.max_wait_minutes
                                };
                                ui.row()
                                    .w_fill()
                                    .justify_between()
                                    .items_center()
                                    .body(|ui| {
                                        ui.text(crate::t_str(MsgKey::AutomationMaxWait))
                                            .text_size(FS_CTRL)
                                            .font_medium()
                                            .text_color(p.text1);
                                        if int_input(
                                            ui,
                                            "auto_max_wait",
                                            &mut max_wait,
                                            1,
                                            auto::MAX_IDLE_MINUTES,
                                            None,
                                        ) {
                                            d.max_wait_minutes = max_wait;
                                        }
                                    });
                            }
                        }
                    }
                });
            }

            // ---- Live Preview Box ------------------------------------------
            let preview_text = format!(
                "{}{}",
                t_pub(MsgKey::AutoDrawerPreview),
                rules::rule_summary(&drawer.draft)
            );
            ui.row()
                .w_fill()
                .bg(p.l2)
                .border(1.0, p.outline)
                .rounded(R_SHEET_CARD)
                .px(13.0)
                .py(10.0)
                .body(|ui| {
                    ui.text(preview_text).text_size(FS_SUB).text_color(p.text2);
                });
        });

    if draft_before
        .as_ref()
        .is_some_and(|before| *before != drawer.draft)
    {
        drawer.error = None;
    }

    // Validation error docked ABOVE the fixed footer so it is always visible!
    if let Some(err) = &drawer.error {
        crate::ui::widgets::drawer_error_dock(ui, err);
    }

    ui.separator();

    // ---- Drawer Footer -----------------------------------------------------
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
                *close_now = true;
            }
            if ui
                .button(t_pub(MsgKey::CommonSave))
                .primary()
                .small()
                .clicked()
            {
                *save_now = true;
            }
        });

    if want_open_picker {
        open_inline_picker(drawer);
    }
}
