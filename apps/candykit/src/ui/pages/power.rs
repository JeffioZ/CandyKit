//! Page 2: Power Management — Stay Awake settings & Idle Monitoring settings.

use cpui::{Sizing, Ui};

use crate::settings::model::IDLE_ACTIONS;
use crate::ui::pages::home::{toggle_idle, toggle_nosleep};
use crate::ui::state::{ToastKind, UiState};
use crate::ui::tokens::{CandyPalette, W_CTRL_SM};
use crate::ui::widgets::{
    MenuChoice, TagTone, int_input_gated, l1_card, menu_select, page_header, pill_tag, row_divider,
    section_label, section_label_first, setting_row,
};
use crate::{cfg_map, t_args, t_pub};

pub fn render_header(ui: &mut Ui<'_>, p: &CandyPalette) {
    let power = crate::effective_power_state();
    // Only show a pause-reason warning pill here (running states already live
    // in the global topbar badge — avoiding duplicate identical pills).
    let pause_pill = if !power.awake && power.requested && power.paused {
        Some(t_pub("status_paused_by_automation"))
    } else if !power.awake && power.requested && power.lock_paused {
        Some(t_pub("status_paused_by_lock"))
    } else if !power.awake && power.requested && !power.battery_allowed {
        Some(t_pub("status_paused"))
    } else {
        None
    };

    page_header(ui, p, &t_pub("page_power"), |ui| {
        if let Some(ref lbl) = pause_pill {
            pill_tag(ui, p, lbl, TagTone::Warning);
        }
    });
}

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let cfg = cfg_map(Clone::clone);
    let timed = crate::timed_nosleep_state();
    let awake = cfg.nosleep_enabled || timed.is_some();

    // ---- Section 1: Stay Awake ---------------------------------------------
    section_label_first(ui, p, &t_pub("settings_power_title"));
    l1_card(ui, p, |ui| {
        let mut nosleep = cfg.nosleep_enabled;
        setting_row(
            ui,
            p,
            &t_pub("power_enable_awake"),
            Some(&t_pub("power_enable_awake_sub")),
            false,
            |ui| {
                if ui
                    .switch(&mut nosleep, "")
                    .tooltip(t_pub("tip_nosleep"))
                    .changed()
                {
                    toggle_nosleep(state, nosleep);
                }
            },
        );

        row_divider(ui, p);
        let mut keep_screen = cfg.keep_screen_on;
        setting_row(ui, p, &t_pub("power_keep_screen"), None, !awake, |ui| {
            if ui.switch(&mut keep_screen, "").changed() {
                if let Err(err) = crate::edit_config(|c| c.keep_screen_on = keep_screen) {
                    state.toast(ToastKind::Error, err);
                } else {
                    crate::apply_stay_awake();
                    crate::refresh_status();
                }
            }
        });

        row_divider(ui, p);
        let mut pause_lock = cfg.nosleep_pause_on_lock;
        setting_row(
            ui,
            p,
            &t_pub("power_pause_lock"),
            Some(&t_pub("power_pause_lock_sub")),
            !awake,
            |ui| {
                if ui.switch(&mut pause_lock, "").changed() {
                    if let Err(err) = crate::edit_config(|c| c.nosleep_pause_on_lock = pause_lock) {
                        state.toast(ToastKind::Error, err);
                    } else {
                        crate::apply_stay_awake();
                        crate::refresh_status();
                    }
                }
            },
        );

        row_divider(ui, p);
        let mut on_battery = cfg.nosleep_on_battery;
        setting_row(
            ui,
            p,
            &t_pub("settings_battery_allowed"),
            Some(&t_pub("power_battery_sub")),
            !awake,
            |ui| {
                if ui.switch(&mut on_battery, "").changed() {
                    if let Err(err) = crate::edit_config(|c| c.nosleep_on_battery = on_battery) {
                        state.toast(ToastKind::Error, err);
                    } else {
                        crate::apply_stay_awake();
                        crate::refresh_status();
                    }
                }
            },
        );

        row_divider(ui, p);
        let mut threshold = cfg.nosleep_battery_threshold;
        let threshold_disabled = !awake || !cfg.nosleep_on_battery;
        setting_row(
            ui,
            p,
            &t_pub("settings_battery_threshold"),
            Some(&t_pub("power_threshold_sub")),
            threshold_disabled,
            |ui| {
                if int_input_gated(
                    ui,
                    "power_bat_threshold",
                    &mut threshold,
                    0,
                    100,
                    None,
                    threshold_disabled,
                ) {
                    if let Err(err) =
                        crate::edit_config(|c| c.nosleep_battery_threshold = threshold)
                    {
                        state.toast(ToastKind::Error, err);
                    } else {
                        crate::apply_stay_awake();
                        crate::refresh_status();
                    }
                }
            },
        );
    });

    // ---- Section 2: Idle Monitoring ----------------------------------------
    section_label(ui, p, &t_pub("settings_idle_title"));
    l1_card(ui, p, |ui| {
        let mut idle_on = cfg.idle_enabled;
        setting_row(
            ui,
            p,
            &t_pub("power_enable_idle"),
            Some(&t_pub("power_enable_idle_sub")),
            false,
            |ui| {
                if ui
                    .switch(&mut idle_on, "")
                    .tooltip(t_pub("tip_idle"))
                    .changed()
                {
                    toggle_idle(state, idle_on);
                }
            },
        );

        let idle_disabled = !cfg.idle_enabled;
        row_divider(ui, p);
        let mut enhanced = cfg.idle_enhanced_monitor;
        setting_row(
            ui,
            p,
            &t_pub("menu_idle_enhanced"),
            Some(&t_pub("power_enhanced_sub")),
            idle_disabled,
            |ui| {
                if ui
                    .switch(&mut enhanced, "")
                    .tooltip(t_pub("tip_idle_enhanced"))
                    .changed()
                    && let Err(err) = crate::edit_config(|c| c.idle_enhanced_monitor = enhanced)
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        row_divider(ui, p);
        let mut pause_fs = cfg.idle_pause_fullscreen;
        setting_row(
            ui,
            p,
            &t_pub("settings_idle_pause_fullscreen"),
            Some(&t_pub("power_fullscreen_sub")),
            idle_disabled,
            |ui| {
                if ui.switch(&mut pause_fs, "").changed()
                    && let Err(err) = crate::edit_config(|c| c.idle_pause_fullscreen = pause_fs)
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        row_divider(ui, p);
        let mut timeout_min = cfg.idle_timeout_minutes;
        let mut warn_sec = cfg.idle_warning_seconds;
        let mut t_changed = false;
        let mut w_changed = false;
        setting_row(
            ui,
            p,
            &t_pub("power_idle_timeout_label"),
            None,
            idle_disabled,
            |ui| {
                t_changed = int_input_gated(
                    ui,
                    "power_idle_timeout",
                    &mut timeout_min,
                    1,
                    10080,
                    None,
                    idle_disabled,
                );
            },
        );

        row_divider(ui, p);
        setting_row(
            ui,
            p,
            &t_pub("power_idle_warning_label"),
            None,
            idle_disabled,
            |ui| {
                w_changed = int_input_gated(
                    ui,
                    "power_idle_warn",
                    &mut warn_sec,
                    10,
                    3600,
                    Some(&t_pub("tip_idle_warning_seconds")),
                    idle_disabled,
                );
            },
        );

        if t_changed || w_changed {
            let max_warn = (timeout_min * 60 - 10).clamp(10, 3600);
            if warn_sec > max_warn {
                warn_sec = max_warn;
                state.toast(
                    ToastKind::Warning,
                    t_args("settings_warn_warning_clamped", &[&max_warn.to_string()]),
                );
            }
            if let Err(err) = crate::edit_config(|c| {
                c.idle_timeout_minutes = timeout_min;
                c.idle_warning_seconds = warn_sec;
            }) {
                state.toast(ToastKind::Error, err);
            } else {
                crate::refresh_status();
            }
        }

        row_divider(ui, p);
        let mut action_choices: Vec<MenuChoice<String>> =
            Vec::with_capacity(IDLE_ACTIONS.len() + 1);
        for key in IDLE_ACTIONS {
            if key == "logoff" {
                action_choices.push(MenuChoice::Sep);
            }
            action_choices.push(MenuChoice::Option {
                value: key.to_string(),
                label: t_pub(&format!("menu_action_{key}")),
            });
        }
        let cur_action = if IDLE_ACTIONS.contains(&cfg.idle_action.as_str()) {
            cfg.idle_action.clone()
        } else {
            IDLE_ACTIONS[0].to_string()
        };
        let cur_action_label = t_pub(&format!("menu_action_{cur_action}"));
        setting_row(
            ui,
            p,
            &t_pub("settings_idle_action"),
            None,
            idle_disabled,
            |ui| {
                if let Some(next_action) = menu_select(
                    ui,
                    p,
                    &cur_action_label,
                    &cur_action,
                    &action_choices,
                    Sizing::Fixed(W_CTRL_SM),
                    idle_disabled,
                    None,
                ) {
                    if let Err(err) = crate::edit_config(|c| c.idle_action = next_action) {
                        state.toast(ToastKind::Error, err);
                    } else {
                        crate::refresh_status();
                    }
                }
            },
        );
    });
}
