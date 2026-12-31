//! Automation Rules feature module — split by responsibility:
//! - `mod`: Rule list page, header actions, quick toggles
//! - `drawer`: Rule editor drawer & structured form fields
//! - `process_picker`: Inline process picker & selected process chips

mod drawer;
mod process_picker;

pub use drawer::render_drawer;
pub(crate) use process_picker::{SLOT_AUTO_PICKER, on_picker_finished};
use process_picker::{
    open_inline_picker, render_inline_process_picker, render_selected_process_chips,
};

use candykit_core::automation as auto;
use candykit_core::i18n::MsgKey;
use cpui::{Align, FileDialog, IconName, Side, Sizing, Ui};

use crate::automation::processes;
use crate::automation::rules;
use crate::ui::state::{AutoDrawer, ConfirmModal, ToastKind, UiState, UndoPayload};
use crate::ui::tokens::{
    CandyPalette, FS_BODY, FS_CTRL, FS_MODAL, FS_SUB, R_ROW, R_SHEET_CARD, W_CTRL_SM, decel,
};
use crate::ui::widgets::{
    AppIconStyle, ContainerDynExt, DropdownMenuDynExt, EmptyDynExt, MenuChoice, SheetDynExt,
    TagTone, UiDynExt, animated_paused_banner, chip_button, day_chip, format_cpui_date,
    ghost_accent_btn, ghost_icon_btn, int_input, l1_card, loading_state, menu_select,
    outline_icon_btn, parse_cpui_date, pill_tag, render_app_icon, row_divider, select_index,
    setting_switch_row, sheet_canvas_theme, sheet_card, sheet_inner_theme, time_hhmm_input,
    vertical_row_divider,
};
use crate::{cfg_map, t_args, t_pub};

const WEEKDAYS: [(&str, MsgKey); 7] = [
    ("mon", MsgKey::AutomationDayMon),
    ("tue", MsgKey::AutomationDayTue),
    ("wed", MsgKey::AutomationDayWed),
    ("thu", MsgKey::AutomationDayThu),
    ("fri", MsgKey::AutomationDayFri),
    ("sat", MsgKey::AutomationDaySat),
    ("sun", MsgKey::AutomationDaySun),
];

pub fn render_header(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let master_on = cfg_map(|c| c.automation.enabled);
    let next_text = match crate::automation::next_scheduled() {
        Some(next) => t_args(MsgKey::AutomationNextFormat, &[&next]),
        None => t_pub(MsgKey::AutomationNoUpcoming),
    };
    let text_op = ui.animate_with(
        "auto_header_op",
        if master_on { 1.0 } else { 0.54 },
        decel(0.15, state.reduced_motion),
    );

    // ---- Sub-toolbar: Next scheduled + 8-template New Task dropdown ----
    // Avoid parent `.disabled(true)` stacking with `text_op` (prevents double-dimming).
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .body(|ui| {
            ui.row().opacity(text_op).body(|ui| {
                ui.text(&next_text)
                    .text_size(FS_CTRL)
                    .tabular_nums(true)
                    .text_color(p.text2);
            });

            let btn = ui
                .button(t_pub(MsgKey::AutoNewTask))
                .primary()
                .small()
                .icon(IconName::Plus)
                .icon_end(IconName::ChevronDown)
                .disabled(!master_on)
                .response();
            ui.dropdown_menu(&btn)
                .side(Side::Bottom)
                .align(Align::End)
                .body(|ui| {
                    // Group 1: Blank starting point
                    if ui
                        .menu_item(t_pub(MsgKey::AutomationTemplateBlank))
                        .clicked()
                    {
                        state.open_auto_drawer(None, rules::default_rule());
                    }
                    ui.menu_separator();
                    // Group 2: Stay Awake state rules
                    for (idx, key) in [
                        (0usize, MsgKey::AutomationTemplateProcessAwake),
                        (2, MsgKey::AutomationTemplateWorkAwake),
                    ] {
                        if ui.menu_item(t_pub(key)).clicked() {
                            state.open_auto_drawer(None, rules::template_rule(idx));
                        }
                    }
                    ui.menu_separator();
                    // Group 3: Scheduled & battery power rules
                    for (idx, key) in [
                        (1usize, MsgKey::AutomationTemplateNightShutdown),
                        (3, MsgKey::AutomationTemplateLowBattery),
                    ] {
                        if ui.menu_item(t_pub(key)).clicked() {
                            state.open_auto_drawer(None, rules::template_rule(idx));
                        }
                    }
                    ui.menu_separator();
                    // Group 4: Quick one-shot countdowns (lightest -> heaviest)
                    for (idx, key) in [
                        (6usize, MsgKey::AutomationTemplateSleep30),
                        (4, MsgKey::AutomationTemplateShutdown30),
                        (5, MsgKey::AutomationTemplateShutdown60),
                    ] {
                        if ui.menu_item(t_pub(key)).clicked() {
                            state.open_auto_drawer(None, rules::template_rule(idx));
                        }
                    }
                });
        });
}

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let master_on = cfg_map(|c| c.automation.enabled);

    // ---- Master toggle card (left-label / right-switch matching app norms) --
    ui.column().w_fill().mb(10.0).body(|ui| {
        l1_card(ui, p, |ui| {
            let mut on = master_on;
            if setting_switch_row(
                ui,
                p,
                crate::t_str(MsgKey::AutoEnableTitle),
                Some(crate::t_str(MsgKey::AutoEnableSub)),
                false,
                &mut on,
                None,
            ) {
                if let Err(err) = crate::edit_config(|c| c.automation.enabled = on) {
                    state.toast(ToastKind::Error, err);
                } else {
                    crate::apply_stay_awake();
                    crate::refresh_status();
                }
            }
        });
    });

    animated_paused_banner(
        ui,
        "auto",
        p,
        !master_on,
        crate::t_str(MsgKey::AutomationManagerPaused),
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
                            format!("{} {total_cnt}", t_pub(MsgKey::CtxmFilterAll)),
                            true,
                        ),
                        (
                            1,
                            format!("{} {enabled_cnt}", t_pub(MsgKey::StartupStatusEnabled)),
                            true,
                        ),
                        (
                            2,
                            format!("{} {disabled_cnt}", t_pub(MsgKey::StartupStatusDisabled)),
                            disabled_cnt > 0 || state.auto_filter_idx == 2,
                        ),
                        (
                            3,
                            format!("{} {invalid_cnt}", t_pub(MsgKey::AutomationRuleInvalid)),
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
                        ui.empty(crate::t_str(MsgKey::AutomationEmptyTitle))
                            .icon(IconName::Repeat)
                            .description(t_pub(MsgKey::AutomationEmptyBody));
                        if master_on {
                            ui.row().items_center().gap(8.0).body(|ui| {
                                if ui
                                    .button(t_pub(MsgKey::AutomationTemplateProcessAwake))
                                    .small()
                                    .clicked()
                                {
                                    state.open_auto_drawer(None, rules::template_rule(0));
                                }
                                if ui
                                    .button(t_pub(MsgKey::AutomationTemplateNightShutdown))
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
                ui.empty(crate::t_str(MsgKey::AutoFilterEmpty))
                    .icon(IconName::Repeat)
                    .body(|ui| {
                        if ui.button(crate::t_str(MsgKey::BtnClearFilters)).small().clicked() {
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
                            info_col = info_col.row_interactive(p);
                            if !rule.enabled {
                                info_col = info_col.opacity(0.54);
                            }
                        }
                        let info_resp = info_col.body_with_response(|ui| {
                            ui.row().items_center().gap(7.0).body(|ui| {
                                let mut t_el = ui
                                    .text(&title)
                                    .text_size(FS_BODY)
                                    .font_medium()
                                    .text_color(p.text1)
                                    .truncate();
                                if crate::ui::widgets::text_display_cols(&title) >= 18 {
                                    t_el = t_el.tooltip(&title);
                                }
                                drop(t_el);
                                if invalid {
                                    pill_tag(
                                        ui,
                                        p,
                                        crate::t_str(MsgKey::AutomationRuleInvalid),
                                        TagTone::Warning,
                                    );
                                }
                            });
                            let mut s_el = ui
                                .text(&summary)
                                .text_size(FS_SUB)
                                .text_color(p.text2)
                                .truncate();
                            if crate::ui::widgets::text_display_cols(&summary) >= 24 {
                                s_el = s_el.tooltip(&summary);
                            }
                            drop(s_el);
                        });
                        if master_on && info_resp.clicked() {
                            to_edit = Some(rule.clone());
                        }

                        ui.row().items_center().gap(3.0).body(|ui| {
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::Copy,
                                crate::t_str(MsgKey::AutomationDuplicate),
                                false,
                                false,
                            ) {
                                to_dup = Some(rule.clone());
                            }
                            if ghost_icon_btn(
                                ui,
                                p,
                                IconName::Trash,
                                crate::t_str(MsgKey::TipAutomationDelete),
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
                copy.name = t_args(MsgKey::AutomationCopyName, &[&base_name]);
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
                        t_args(MsgKey::ToastAutoDeleted, &[&removed_name]),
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
