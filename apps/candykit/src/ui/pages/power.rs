//! Page 2: Power Management — Stay Awake settings & Idle Monitoring settings.

use candykit_core::i18n::MsgKey;
use cpui::{Sizing, Ui};

const IDLE_ACTIONS: [&str; 7] = [
    candykit_core::automation::ACTION_SLEEP,
    candykit_core::automation::ACTION_HIBERNATE,
    candykit_core::automation::ACTION_SCREEN_OFF,
    candykit_core::automation::ACTION_LOCK,
    candykit_core::automation::ACTION_SHUTDOWN,
    candykit_core::automation::ACTION_RESTART,
    candykit_core::automation::ACTION_LOGOFF,
];
use crate::ui::pages::home::{toggle_idle, toggle_nosleep};
use crate::ui::state::{ToastKind, UiState};
use crate::ui::tokens::{CandyPalette, W_CTRL_SM};
use crate::ui::widgets::{
    MenuChoice, TagTone, int_input_gated, l1_card, menu_select, pill_tag, row_divider,
    section_label, section_label_first, setting_row, setting_switch_row,
};
use crate::{t_args, t_pub};

pub fn render_topbar_pill(ui: &mut Ui<'_>, p: &CandyPalette) {
    let power = crate::effective_power_state();
    // Only show a pause-reason warning pill here; normal running states are
    // directly visible on the Stay Awake switch row below.
    let pause_pill = if !power.awake && power.requested && power.paused {
        Some(t_pub(MsgKey::StatusPausedByAutomation))
    } else if !power.awake && power.requested && power.lock_paused {
        Some(t_pub(MsgKey::StatusPausedByLock))
    } else if !power.awake && power.requested && !power.battery_allowed {
        Some(t_pub(MsgKey::StatusPaused))
    } else {
        None
    };

    if let Some(ref lbl) = pause_pill {
        pill_tag(ui, p, lbl, TagTone::Warning);
    }
}

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let cfg = crate::runtime::cfg_snapshot();
    let timed = crate::timed_nosleep_state();
    let awake = cfg.power.stay_awake || timed.is_some();

    // ---- Section 1: Stay Awake ---------------------------------------------
    section_label_first(ui, p, crate::t_str(MsgKey::SettingsPowerTitle));
    l1_card(ui, p, |ui| {
        let mut nosleep = cfg.power.stay_awake;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::PowerEnableAwake),
            Some(crate::t_str(MsgKey::PowerEnableAwakeSub)),
            false,
            &mut nosleep,
            Some(crate::t_str(MsgKey::TipNosleep)),
        ) {
            toggle_nosleep(state, nosleep);
        }

        row_divider(ui, p);
        let mut keep_screen = cfg.power.keep_screen_on;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::PowerKeepScreen),
            None,
            !awake,
            &mut keep_screen,
            None,
        ) {
            if let Err(err) = crate::edit_config(|c| c.power.keep_screen_on = keep_screen) {
                state.toast(ToastKind::Error, err);
            } else {
                crate::apply_stay_awake();
                crate::refresh_status();
            }
        }

        row_divider(ui, p);
        let mut pause_lock = cfg.power.pause_on_lock;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::PowerPauseLock),
            Some(crate::t_str(MsgKey::PowerPauseLockSub)),
            !awake,
            &mut pause_lock,
            None,
        ) {
            if let Err(err) = crate::edit_config(|c| c.power.pause_on_lock = pause_lock) {
                state.toast(ToastKind::Error, err);
            } else {
                crate::apply_stay_awake();
                crate::refresh_status();
            }
        }

        row_divider(ui, p);
        let mut on_battery = cfg.power.allow_on_battery;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::SettingsBatteryAllowed),
            Some(crate::t_str(MsgKey::PowerBatterySub)),
            !awake,
            &mut on_battery,
            None,
        ) {
            if let Err(err) = crate::edit_config(|c| c.power.allow_on_battery = on_battery) {
                state.toast(ToastKind::Error, err);
            } else {
                crate::apply_stay_awake();
                crate::refresh_status();
            }
        }

        row_divider(ui, p);
        let mut threshold = cfg.power.battery_threshold;
        let threshold_disabled = !awake || !cfg.power.allow_on_battery;
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::SettingsBatteryThreshold),
            Some(crate::t_str(MsgKey::PowerThresholdSub)),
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
                    if let Err(err) = crate::edit_config(|c| c.power.battery_threshold = threshold)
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
    section_label(ui, p, crate::t_str(MsgKey::SettingsIdleTitle));
    l1_card(ui, p, |ui| {
        let mut idle_on = cfg.idle.enabled;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::PowerEnableIdle),
            Some(crate::t_str(MsgKey::PowerEnableIdleSub)),
            false,
            &mut idle_on,
            Some(crate::t_str(MsgKey::TipIdle)),
        ) {
            toggle_idle(state, idle_on);
        }

        let idle_disabled = !cfg.idle.enabled;
        row_divider(ui, p);
        let mut enhanced = cfg.idle.enhanced_monitor;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::MenuIdleEnhanced),
            Some(crate::t_str(MsgKey::PowerEnhancedSub)),
            idle_disabled,
            &mut enhanced,
            Some(crate::t_str(MsgKey::TipIdleEnhanced)),
        ) && let Err(err) = crate::edit_config(|c| c.idle.enhanced_monitor = enhanced)
        {
            state.toast(ToastKind::Error, err);
        }

        row_divider(ui, p);
        let mut pause_fs = cfg.idle.pause_fullscreen;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::SettingsIdlePauseFullscreen),
            Some(crate::t_str(MsgKey::PowerFullscreenSub)),
            idle_disabled,
            &mut pause_fs,
            None,
        ) && let Err(err) = crate::edit_config(|c| c.idle.pause_fullscreen = pause_fs)
        {
            state.toast(ToastKind::Error, err);
        }

        row_divider(ui, p);
        let mut timeout_min = cfg.idle.timeout_minutes;
        let mut warn_sec = cfg.idle.warning_seconds;
        let mut t_changed = false;
        let mut w_changed = false;
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::PowerIdleTimeoutLabel),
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
            crate::t_str(MsgKey::PowerIdleWarningLabel),
            None,
            idle_disabled,
            |ui| {
                w_changed = int_input_gated(
                    ui,
                    "power_idle_warn",
                    &mut warn_sec,
                    10,
                    3600,
                    Some(crate::t_str(MsgKey::TipIdleWarningSeconds)),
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
                    t_args(MsgKey::SettingsWarnWarningClamped, &[&max_warn.to_string()]),
                );
            }
            if let Err(err) = crate::edit_config(|c| {
                c.idle.timeout_minutes = timeout_min;
                c.idle.warning_seconds = warn_sec;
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
                label: crate::menu_action_label(key),
            });
        }
        let cur_action = if IDLE_ACTIONS.contains(&cfg.idle.action.as_str()) {
            cfg.idle.action.as_str().to_string()
        } else {
            IDLE_ACTIONS[0].to_string()
        };
        let cur_action_label = crate::menu_action_label(&cur_action);
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::SettingsIdleAction),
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
                    if let Err(err) = crate::edit_config(|c| {
                        c.idle.action =
                            candykit_core::schema::SystemAction::from_str_lossy(&next_action)
                    }) {
                        state.toast(ToastKind::Error, err);
                    } else {
                        crate::refresh_status();
                    }
                }
            },
        );
    });
}
