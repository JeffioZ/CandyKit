//! Page 4: Automatic Tasks — master toggle, paused banner, next-run summary,
//! 8-template creation menu, task list (edit / duplicate / undoable delete /
//! toggle), grouped L1-card right sheet, and inline Process Picker subview.

use std::sync::mpsc;

use candykit_core::automation as auto;
use cpui::{Align, FileDialog, IconName, Side, Sizing, Ui};

use crate::automation::processes;
use crate::automation::rules;
use crate::ui::state::{AutoDrawer, ConfirmModal, ToastKind, UiState, UndoPayload};
use crate::ui::tokens::{
    CandyPalette, FS_BODY, FS_CTRL, FS_MODAL, FS_SUB, R_ROW, R_SHEET_CARD, W_CTRL_SM, decel,
};
use crate::ui::widgets::{
    AppIconStyle, ContainerDynExt, MenuChoice, SheetDynExt, TagTone, UiDynExt,
    animated_paused_banner, chip_button, day_chip, format_cpui_date, ghost_accent_btn,
    ghost_icon_btn, int_input, l1_card, loading_state, menu_select, page_header, parse_cpui_date,
    pill_tag, render_app_icon, row_divider, select_index, sheet_canvas_theme, sheet_card,
    sheet_inner_theme, time_hhmm_input, vertical_row_divider,
};
use crate::{cfg_map, t_args, t_pub};

const WEEKDAYS: [(&str, &str); 7] = [
    ("mon", "automation_day_mon"),
    ("tue", "automation_day_tue"),
    ("wed", "automation_day_wed"),
    ("thu", "automation_day_thu"),
    ("fri", "automation_day_fri"),
    ("sat", "automation_day_sat"),
    ("sun", "automation_day_sun"),
];

pub fn render_header(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let master_on = cfg_map(|c| c.automation_enabled);
    let next_text = match crate::automation::next_scheduled() {
        Some(next) => t_args("automation_next_format", &[&next]),
        None => t_pub("automation_no_upcoming"),
    };
    let text_op = ui.animate_with(
        "auto_header_op",
        if master_on { 1.0 } else { 0.54 },
        decel(0.15, state.reduced_motion),
    );

    ui.column().w_fill().gap(10.0).body(|ui| {
        // ---- Top header: Title + Master switch -----------------------------
        page_header(ui, p, &t_pub("page_auto"), |ui| {
            let mut on = master_on;
            if ui.switch(&mut on, "").min_h(28.0).changed() {
                if let Err(err) = crate::edit_config(|c| c.automation_enabled = on) {
                    state.toast(ToastKind::Error, err);
                } else {
                    crate::apply_stay_awake();
                    crate::refresh_status();
                }
            }
        });

        // ---- Sub-toolbar: Next scheduled + 8-template New Task dropdown ----
        let mut toolbar = ui.row().w_fill().justify_between().items_center();
        if !master_on {
            toolbar = toolbar.disabled(true);
        }
        toolbar.body(|ui| {
            ui.row().opacity(text_op).body(|ui| {
                ui.text(&next_text)
                    .text_size(FS_CTRL)
                    .tabular_nums(true)
                    .text_color(p.text2);
            });

            let btn = ui
                .button(t_pub("auto_new_task"))
                .primary()
                .small()
                .icon(IconName::Plus)
                .icon_end(IconName::ChevronDown)
                .response();
            ui.dropdown_menu(&btn)
                .side(Side::Bottom)
                .align(Align::End)
                .children(|ui| {
                    // Group 1: Blank starting point
                    if ui.menu_item(t_pub("automation_template_blank")).clicked() {
                        state.open_auto_drawer(None, rules::default_rule());
                    }
                    ui.menu_separator();
                    // Group 2: Stay Awake state rules
                    for (idx, key) in [
                        (0usize, "automation_template_process_awake"),
                        (2, "automation_template_work_awake"),
                    ] {
                        if ui.menu_item(t_pub(key)).clicked() {
                            state.open_auto_drawer(None, rules::template_rule(idx));
                        }
                    }
                    ui.menu_separator();
                    // Group 3: Scheduled & battery power rules
                    for (idx, key) in [
                        (1usize, "automation_template_night_shutdown"),
                        (3, "automation_template_low_battery"),
                    ] {
                        if ui.menu_item(t_pub(key)).clicked() {
                            state.open_auto_drawer(None, rules::template_rule(idx));
                        }
                    }
                    ui.menu_separator();
                    // Group 4: Quick one-shot countdowns (lightest -> heaviest)
                    for (idx, key) in [
                        (6usize, "automation_template_sleep_30"),
                        (4, "automation_template_shutdown_30"),
                        (5, "automation_template_shutdown_60"),
                    ] {
                        if ui.menu_item(t_pub(key)).clicked() {
                            state.open_auto_drawer(None, rules::template_rule(idx));
                        }
                    }
                });
        });
    });
}

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let master_on = cfg_map(|c| c.automation_enabled);

    animated_paused_banner(
        ui,
        "auto",
        p,
        !master_on,
        &t_pub("automation_manager_paused"),
        state.reduced_motion,
    );

    // ---- Task list card ----------------------------------------------------
    let current_rules = crate::runtime::lock(&crate::automation::RULES).clone();
    let issues = crate::runtime::lock(&crate::automation::ISSUES).clone();
    let mut list_wrap = ui.column().w_fill();
    if !master_on {
        list_wrap = list_wrap.disabled(true);
    }
    list_wrap.body(|ui| {
        if !current_rules.is_empty() {
            let total_cnt = current_rules.len();
            let enabled_cnt = current_rules.iter().filter(|r| r.enabled).count();
            let disabled_cnt = total_cnt.saturating_sub(enabled_cnt);
            let invalid_cnt = current_rules
                .iter()
                .filter(|r| issues.iter().any(|i| i.rule_id == r.id))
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
                            disabled_cnt > 0 || state.auto_filter_idx == 2,
                        ),
                        (
                            3,
                            format!("{} {invalid_cnt}", t_pub("automation_rule_invalid")),
                            invalid_cnt > 0 || state.auto_filter_idx == 3,
                        ),
                    ];
                    for (idx, lbl, show) in chips {
                        if show
                            && chip_button(
                                ui,
                                ("auto_flt", idx),
                                p,
                                &lbl,
                                state.auto_filter_idx == idx,
                                None,
                                false,
                                state.reduced_motion,
                            )
                        {
                            state.auto_filter_idx = idx;
                        }
                    }
                });
        }

        l1_card(ui, p, |ui| {
            if current_rules.is_empty() {
                ui.column()
                    .w_fill()
                    .py(24.0)
                    .items_center()
                    .gap(10.0)
                    .body(|ui| {
                        ui.empty(t_pub("automation_empty_title"))
                            .icon(IconName::Clock)
                            .description(t_pub("automation_empty_body"));
                        if master_on {
                            ui.row().items_center().gap(8.0).body(|ui| {
                                if ui
                                    .button(t_pub("automation_template_process_awake"))
                                    .small()
                                    .clicked()
                                {
                                    state.open_auto_drawer(None, rules::template_rule(0));
                                }
                                if ui
                                    .button(t_pub("automation_template_night_shutdown"))
                                    .small()
                                    .clicked()
                                {
                                    state.open_auto_drawer(None, rules::template_rule(1));
                                }
                            });
                        }
                    });
                return;
            }

            let visible_indices: Vec<usize> = current_rules
                .iter()
                .enumerate()
                .filter(|(_, r)| match state.auto_filter_idx {
                    1 => r.enabled,
                    2 => !r.enabled,
                    3 => issues.iter().any(|i| i.rule_id == r.id),
                    _ => true,
                })
                .map(|(i, _)| i)
                .collect();

            if visible_indices.is_empty() {
                let mut clear = false;
                ui.empty(t_pub("auto_filter_empty"))
                    .icon(IconName::Clock)
                    .children(|ui| {
                        if ui.button(t_pub("btn_clear_filters")).small().clicked() {
                            clear = true;
                        }
                    });
                if clear {
                    state.auto_filter_idx = 0;
                }
                return;
            }

            let mut to_edit: Option<auto::Rule> = None;
            let mut to_dup: Option<auto::Rule> = None;
            let mut to_del: Option<usize> = None;
            let mut to_toggle: Option<(usize, bool)> = None;

            for (pos, idx) in visible_indices.into_iter().enumerate() {
                let rule = &current_rules[idx];
                if pos > 0 {
                    row_divider(ui, p);
                }
                let invalid = issues.iter().any(|i| i.rule_id == rule.id);
                let title = crate::automation::display_name(rule);
                let summary = rules::rule_summary(rule);
                let (tag_lbl, tag_tone) = if invalid {
                    (t_pub("automation_rule_invalid"), TagTone::Warning)
                } else if rule.enabled && master_on {
                    (t_pub("automation_enable"), TagTone::Success)
                } else {
                    (t_pub("automation_disable"), TagTone::Neutral)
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
                        let mut info_col = ui
                            .column()
                            .w(Sizing::FILL)
                            .gap(2.0)
                            .px(9.0)
                            .py(7.0)
                            .rounded(R_ROW);
                        if master_on {
                            info_col = info_col
                                .hover(move |s| s.bg(p.row_hover))
                                .active(move |s| s.bg(p.row_active));
                        }
                        let info_resp = info_col.body_with_response(|ui| {
                            ui.row().items_center().gap(7.0).body(|ui| {
                                ui.text(&title)
                                    .text_size(FS_BODY)
                                    .font_medium()
                                    .text_color(p.text1)
                                    .truncate();
                                pill_tag(ui, p, &tag_lbl, tag_tone);
                            });
                            ui.text(&summary)
                                .text_size(FS_SUB)
                                .text_color(p.text2)
                                .truncate();
                        });
                        if master_on && info_resp.clicked() {
                            to_edit = Some(rule.clone());
                        }

                        ui.row().items_center().gap(3.0).body(|ui| {
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::Copy,
                                &t_pub("automation_duplicate"),
                                false,
                                false,
                            ) {
                                to_dup = Some(rule.clone());
                            }
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::Trash,
                                &t_pub("tip_automation_delete"),
                                true,
                                false,
                            ) {
                                to_del = Some(idx);
                            }
                            ui.row().px(4.0).body(|ui| {
                                vertical_row_divider(ui, p);
                            });
                            let mut on = rule.enabled;
                            if ui.switch(&mut on, "").min_h(28.0).changed() {
                                to_toggle = Some((idx, on));
                            }
                        });
                    });
            }

            if let Some(rule) = to_edit {
                let id = rule.id.clone();
                state.open_auto_drawer(Some(id), rule);
            } else if let Some(rule) = to_dup {
                let mut copy = rule.clone();
                copy.id = format!(
                    "rule-{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis())
                        .unwrap_or(0)
                );
                let base_name = crate::automation::display_name(&rule);
                copy.name = t_args("automation_copy_name", &[&base_name]);
                let mut next = current_rules.clone();
                next.insert(0, copy);
                if let Err(err) = rules::save_rules_to_config(&current_rules, next) {
                    state.toast(ToastKind::Error, err);
                } else {
                    crate::apply_stay_awake();
                    crate::refresh_status();
                }
            } else if let Some(idx) = to_del {
                let mut next = current_rules.clone();
                let removed = next.remove(idx);
                let removed_name = crate::automation::display_name(&removed);
                if let Err(err) = rules::save_rules_to_config(&current_rules, next) {
                    state.toast(ToastKind::Error, err);
                } else {
                    crate::apply_stay_awake();
                    crate::refresh_status();
                    state.toast_undo(
                        t_args("toast_auto_deleted", &[&removed_name]),
                        UndoPayload::RestoreAutoRule {
                            index: idx,
                            rule: removed,
                        },
                    );
                }
            } else if let Some((idx, enabled)) = to_toggle {
                let mut next = current_rules.clone();
                next[idx].enabled = enabled;
                if let Err(err) = rules::save_rules_to_config(&current_rules, next) {
                    state.toast(ToastKind::Error, err);
                } else {
                    crate::apply_stay_awake();
                    crate::refresh_status();
                }
            }
        });
    });
}

/// Renders the Automation Rule Editor right-side `cpui::Sheet` (including the
/// inline Process Picker subview where `←` replaces `×` and `Esc` returns to
/// the edit form first).
pub fn render_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    // Poll async process-list worker if running
    if let Some(drawer) = state.auto_drawer.as_mut()
        && let Some(rx) = &drawer.picker_rx
    {
        let mut done = false;
        loop {
            match rx.try_recv() {
                Ok(res) => {
                    drawer.picker_loading = false;
                    match res {
                        Ok(items) => {
                            drawer.picker_items = items;
                            drawer.picker_cache_dirty = true;
                            drawer.picker_error = None;
                        }
                        Err(err) => {
                            drawer.picker_error = Some(err);
                            done = true;
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    drawer.picker_loading = false;
                    done = true;
                    break;
                }
            }
        }
        if done {
            drawer.picker_rx = None;
        }
    }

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
                        "process_picker_limit",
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
                d.picker_rx = None;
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
                            .pb(10.0)
                            .body(|ui| {
                                ui.row().items_center().gap(6.0).body(|ui| {
                                    if drawer.picker_open {
                                        let back_tip = t_pub("btn_back_edit");
                                        if ui
                                            .button(&back_tip)
                                            .ghost()
                                            .small()
                                            .icon(IconName::ChevronLeft)
                                            .icon_only()
                                            .tooltip(&back_tip)
                                            .clicked()
                                        {
                                            drawer.draft.processes = drawer.picker_backup.clone();
                                            drawer.picker_open = false;
                                            drawer.picker_flip = !drawer.picker_flip;
                                            drawer.picker_rx = None;
                                        }
                                        ui.text(t_pub("process_picker_heading"))
                                            .text_size(FS_MODAL)
                                            .font_semibold()
                                            .text_color(p.text1);
                                    } else {
                                        let title = if drawer.editing_id.is_some() {
                                            t_pub("automation_edit_title")
                                        } else {
                                            t_pub("automation_new_title")
                                        };
                                        ui.text(title)
                                            .text_size(FS_MODAL)
                                            .font_semibold()
                                            .text_color(p.text1);
                                    }
                                });

                                if !drawer.picker_open
                                    && ghost_icon_btn(
                                        ui,
                                        p,
                                        IconName::Close,
                                        &t_pub("btn_close"),
                                        true,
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
            .title(t_pub("process_picker_browse_title"))
            .filter(t_pub("process_picker_exe_filter"), &["exe"]);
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
            sheet_card(ui, p, &t_pub("automation_basics"), |ui| {
                ui.column().w_fill().gap(4.0).body(|ui| {
                    ui.text(t_pub("automation_name"))
                        .text_size(FS_SUB)
                        .font_medium()
                        .text_color(p.text2);
                    ui.text_input(&mut drawer.draft.name)
                        .small()
                        .w_fill()
                        .max_length(80)
                        .placeholder(t_pub("automation_name_placeholder"));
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
                        ui.text(t_pub("automation_action"))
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
                            Some(&t_pub("tip_automation_action")),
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
                        ui.text(t_pub("automation_trigger"))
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
                sheet_card(ui, p, &t_pub("automation_trigger_conditions"), |ui| {
                    if is_once {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .gap(6.0)
                            .body(|ui| {
                                ui.text(t_pub("auto_date_time"))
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
                                ui.text(t_pub("auto_exec_time_24"))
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
                                ui.text(t_pub("auto_active_window"))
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
                                    ui.text(t_pub("auto_weekdays"))
                                        .text_size(FS_SUB)
                                        .font_medium()
                                        .text_color(p.text2);
                                    ui.row().gap(4.0).body(|ui| {
                                        if ghost_accent_btn(
                                            ui,
                                            p,
                                            &t_pub("automation_days_workdays"),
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
                                            &t_pub("automation_days_everyday"),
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
                                ui.text(t_pub("automation_battery_level"))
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
                                ui.text(t_pub("auto_match_logic"))
                                    .text_size(FS_CTRL)
                                    .font_medium()
                                    .text_color(p.text1);
                                if let Some(next) = select_index(
                                    ui,
                                    logic_idx,
                                    &logic_refs,
                                    Sizing::Fixed(W_CTRL_SM),
                                    false,
                                    Some(&t_pub("tip_process_logic")),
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
                                    ui.text(t_pub("automation_no_processes"))
                                        .mono()
                                        .text_size(FS_SUB)
                                        .text_color(p.text2)
                                        .w(Sizing::FILL)
                                        .truncate();
                                    if ui
                                        .button(t_pub("automation_choose_processes"))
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
                                        .button(t_pub("automation_choose_processes"))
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
                sheet_card(ui, p, &t_pub("automation_action_options"), |ui| {
                    if d.action == auto::ACTION_STAY_AWAKE {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .body(|ui| {
                                ui.text(t_pub("automation_keep_screen"))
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
                                ui.text(t_pub("automation_idle_minutes"))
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
                                ui.text(t_pub("automation_warning_seconds"))
                                    .text_size(FS_CTRL)
                                    .font_medium()
                                    .text_color(p.text1);
                                if int_input(
                                    ui,
                                    "auto_warn_secs",
                                    &mut warn,
                                    auto::MIN_WARNING_SECONDS,
                                    3600,
                                    Some(&t_pub("tip_warning_seconds")),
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
                                        ui.text(t_pub("automation_optional_process"))
                                            .text_size(FS_CTRL)
                                            .font_medium()
                                            .text_color(p.text1);
                                        ui.row().items_center().gap(4.0).body(|ui| {
                                            if !d.processes.is_empty()
                                                && ghost_icon_btn(
                                                    ui,
                                                    p,
                                                    IconName::Close,
                                                    &t_pub("tip_clear_processes"),
                                                    true,
                                                    false,
                                                )
                                            {
                                                d.processes.clear();
                                            }
                                            if ui
                                                .button(t_pub("automation_choose_processes"))
                                                .small()
                                                .tooltip(t_pub("tip_choose_processes"))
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
                                            ui.text(t_pub("auto_match_logic"))
                                                .text_size(FS_CTRL)
                                                .font_medium()
                                                .text_color(p.text1);
                                            if let Some(next) = select_index(
                                                ui,
                                                logic_idx,
                                                &logic_refs,
                                                Sizing::Fixed(W_CTRL_SM),
                                                false,
                                                Some(&t_pub("tip_process_logic")),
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
                                    ui.text(t_pub("automation_blocked_policy"))
                                        .text_size(FS_CTRL)
                                        .font_medium()
                                        .text_color(p.text1);
                                    if let Some(next) = select_index(
                                        ui,
                                        blocked_idx,
                                        &blocked_refs,
                                        Sizing::Fixed(W_CTRL_SM),
                                        false,
                                        Some(&t_pub("tip_blocked_policy")),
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
                                        ui.text(t_pub("automation_max_wait"))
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
                t_pub("auto_drawer_preview"),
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
        ui.column().w_fill().pt(4.0).pb(10.0).body(|ui| {
            ui.alert(err).danger();
        });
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
                .button(t_pub("common_cancel"))
                .outline()
                .small()
                .clicked()
            {
                *close_now = true;
            }
            if ui.button(t_pub("common_save")).primary().small().clicked() {
                *save_now = true;
            }
        });

    if want_open_picker {
        open_inline_picker(drawer);
    }
}

fn render_selected_process_chips(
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

fn open_inline_picker(drawer: &mut AutoDrawer) {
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
    let (tx, rx) = mpsc::channel();
    drawer.picker_rx = Some(rx);
    let _ = std::thread::Builder::new()
        .name("proc-picker".into())
        .spawn(move || {
            let res = processes::list_running_processes(&selected);
            match res {
                Ok(mut items) => {
                    let _ = tx.send(Ok(items.clone()));
                    crate::ui::notify_refresh();
                    processes::enrich_descriptions(&mut items);
                    let _ = tx.send(Ok(items));
                    crate::ui::notify_refresh();
                }
                Err(err) => {
                    let _ = tx.send(Err(err));
                    crate::ui::notify_refresh();
                }
            }
        });
}

fn render_inline_process_picker(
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
                .placeholder(t_pub("process_picker_search_hint"));
            let refresh_tip = t_pub("tip_process_refresh");
            if ui
                .button(&refresh_tip)
                .outline()
                .small()
                .icon(IconName::Refresh)
                .icon_only()
                .tooltip(&refresh_tip)
                .clicked()
            {
                spawn_process_refresh(drawer);
            }
            if ui
                .button(t_pub("process_picker_browse"))
                .outline()
                .small()
                .tooltip(t_pub("tip_process_browse"))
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
                    loading_state(ui, p, &t_pub("process_picker_loading"));
                    return;
                }
                if drawer.picker_cached_indices.is_empty() {
                    ui.column().w_fill().py(20.0).body(|ui| {
                        ui.empty(t_pub("process_picker_no_results_title"))
                            .icon(IconName::Search)
                            .description(t_pub("process_picker_no_results_sub"));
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
                                .hover(move |s| s.bg(p.row_hover))
                                .active(move |s| s.bg(p.row_active))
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
                                                ui.text(&item.name)
                                                    .mono()
                                                    .text_size(FS_CTRL)
                                                    .font_medium()
                                                    .text_color(p.text1)
                                                    .truncate();
                                                if item.count > 0 {
                                                    pill_tag(
                                                        ui,
                                                        p,
                                                        &t_args(
                                                            "auto_proc_instances",
                                                            &[&item.count.to_string()],
                                                        ),
                                                        TagTone::Neutral,
                                                    );
                                                }
                                            });
                                            if !item.description.is_empty() {
                                                ui.text(&item.description)
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text2)
                                                    .truncate();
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
                ui.text(t_args("process_picker_selected", &[&sel_count.to_string()]))
                    .text_size(FS_SUB)
                    .tabular_nums(true)
                    .text_color(p.text2);
                if sel_count > 0 && ghost_accent_btn(ui, p, &t_pub("btn_clear_selection"), None) {
                    drawer.draft.processes.clear();
                }
            });
            ui.row().items_center().gap(8.0).body(|ui| {
                if ui
                    .button(t_pub("common_cancel"))
                    .outline()
                    .small()
                    .clicked()
                {
                    drawer.draft.processes = drawer.picker_backup.clone();
                    drawer.picker_open = false;
                    drawer.picker_flip = !drawer.picker_flip;
                    drawer.picker_rx = None;
                }
                let confirm_lbl = if sel_count > 0 {
                    t_args("process_picker_confirm_count", &[&sel_count.to_string()])
                } else {
                    t_pub("process_picker_confirm")
                };
                if ui.button(confirm_lbl).primary().small().clicked() {
                    drawer.picker_open = false;
                    drawer.picker_flip = !drawer.picker_flip;
                    drawer.picker_rx = None;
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
                    "process_picker_limit",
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
