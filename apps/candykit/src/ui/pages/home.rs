//! Page 1: Home — Overview header, two Bento dashboard cards (Stay Awake +
//! Day/Night), a 3-row Quick Toggles card (Idle Monitoring / Automatic Tasks /
//! Context Menu), and a 3-column More Tools card row (Screen HUD / Startup /
//! Project Updates). Fits cleanly inside the fixed `860 × 540` window without scroll.
//!
//! Business redlines:
//! - NEVER re-add the removed Lock / Turn off display / Sleep quick buttons.
//! - Timed Stay Awake is a runtime countdown (auto-clears permanent Stay Awake if currently on).

use candykit_core::i18n::MsgKey;
use cpui::{IconName, Sizing, Ui};

use crate::ui::state::{Page, ToastKind, UiState};
use crate::ui::tokens::{
    CandyPalette, FS_BODY, FS_CARD, FS_CTRL, FS_META, FS_SUB, R_CARD, R_ROW, decel,
};
use crate::ui::widgets::{
    ContainerDynExt, TagTone, animated_icon_badge, chip_button, draw_solar_micro_bar,
    ghost_accent_btn, l1_card, pill_tag, row_divider, vertical_row_divider,
};
use crate::{cfg_map, t_args, t_pub};

fn fmt_mm_ss(secs: u64) -> String {
    let mins = secs / 60;
    let rem = secs % 60;
    format!("{mins:02}:{rem:02}")
}

use crate::ui::widgets::local_now_minutes;

pub fn render_topbar_pill(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let threshold = cfg_map(|c| c.power.battery_threshold);
    let (on_ac, bat_pct) = crate::power_supply_snapshot();
    // Only show the power-supply pill on battery-equipped devices
    // (desktops without a battery are always on AC power).
    let Some(pct) = bat_pct else {
        return;
    };
    let supply_text = if on_ac {
        t_args(MsgKey::HomeSupplyAcPct, &[&pct.to_string()])
    } else {
        t_args(MsgKey::HomeSupplyBatteryPct, &[&pct.to_string()])
    };
    let low_bat = !on_ac && pct < threshold.max(15);
    let warn_t = ui.animate_with(
        "home_supply_warn",
        if low_bat { 1.0 } else { 0.0 },
        decel(0.15, state.reduced_motion),
    );
    let supply_dot = p.success.mix(p.warning, warn_t);
    let pill_resp = ui
        .row()
        .h(24.0)
        .items_center()
        .gap(6.0)
        .px(10.0)
        .rounded(99.0)
        .bg(p.l1)
        .border(1.0, p.outline)
        .hover(move |s| s.bg(p.row_hover).border(1.0, p.outline_hover))
        .active(move |s| s.bg(p.row_active).border(1.0, p.outline_hover))
        .body_with_response(|ui| {
            ui.container(
                cpui::Style::default()
                    .w(6.0)
                    .h(6.0)
                    .rounded(99.0)
                    .bg(supply_dot),
            );
            ui.text(&supply_text)
                .text_size(FS_SUB)
                .font_medium()
                .tabular_nums(true)
                .text_color(p.text2);
        });
    ui.tooltip_with(&pill_resp, t_pub(MsgKey::TipHomePowerSupply));
    if pill_resp.clicked() {
        state.navigate_to(Page::Power);
    }
}

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let cfg = crate::runtime::cfg_snapshot();
    let power = crate::effective_power_state();
    let timed = crate::timed_nosleep_state();
    let timed_secs = timed.map(|(d, _)| d.as_secs()).unwrap_or(0);
    let awake = power.awake || cfg.power.stay_awake || timed.is_some();
    let reduced = state.reduced_motion;

    // ---- Top 2-column Bento grid -------------------------------------------
    ui.grid_cols(2).w_fill().gap(11.0).body(|ui| {
        // ---- Bento 1: Stay Awake -------------------------------------------
        {
            let awake_border_t = ui.animate_with(
                "home_awake_border",
                if awake { 1.0 } else { 0.0 },
                decel(0.16, reduced),
            );
            let hc = crate::theme::contrast::active();
            let card_border = if hc {
                p.outline
            } else {
                p.outline
                    .mix(p.primary, awake_border_t * if p.dark { 0.34 } else { 0.24 })
            };
            let mut card = ui
                .column()
                .w_fill()
                .h_fill()
                .bg(p.l1)
                .border(1.0, card_border)
                .rounded(R_CARD)
                .px(14.0)
                .py(10.0)
                .gap(8.0);
            if !p.dark {
                card = card.shadow(4.0, 1.0, p.shadow_card);
            }
            card.body(|ui| {
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .gap(8.0)
                    .body(|ui| {
                        ui.row()
                            .w(Sizing::FILL)
                            .items_center()
                            .gap(10.0)
                            .body(|ui| {
                                animated_icon_badge(
                                    ui,
                                    "home_awake",
                                    p,
                                    IconName::Zap,
                                    awake,
                                    reduced,
                                );
                                ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                                    ui.text(crate::t_str(MsgKey::PowerNosleep))
                                        .text_size(FS_CARD)
                                        .font_semibold()
                                        .text_color(p.text1);
                                    let sub = if timed_secs > 0 {
                                        t_args(MsgKey::HomeAwakeTimed, &[&fmt_mm_ss(timed_secs)])
                                    } else if power.requested && power.paused {
                                        t_pub(MsgKey::StatusPausedByAutomation)
                                    } else if power.requested && power.lock_paused {
                                        t_pub(MsgKey::StatusPausedByLock)
                                    } else if power.requested && !power.battery_allowed {
                                        t_pub(MsgKey::StatusPaused)
                                    } else if cfg.power.stay_awake {
                                        if cfg.power.keep_screen_on {
                                            t_pub(MsgKey::HomeAwakeOnScreen)
                                        } else {
                                            t_pub(MsgKey::HomeAwakeOn)
                                        }
                                    } else if power.awake {
                                        t_pub(MsgKey::HomeAwakeOn)
                                    } else {
                                        t_pub(MsgKey::HomeAwakeOff)
                                    };
                                    ui.text(sub)
                                        .text_size(FS_SUB)
                                        .tabular_nums(true)
                                        .text_color(p.text2)
                                        .truncate();
                                });
                            });

                        let mut on = cfg.power.stay_awake;
                        if ui
                            .switch(&mut on, "")
                            .min_h(28.0)
                            .tooltip(crate::t_str(MsgKey::TipNosleep))
                            .changed()
                        {
                            toggle_nosleep(state, on);
                        }
                    });

                // Timed preset chips (pure runtime overlay)
                let timed_tip = t_pub(MsgKey::TipNosleepTimedPresets);
                let armed_mins = crate::timed_armed_minutes();
                ui.row().w_fill().items_center().gap(5.0).body(|ui| {
                    ui.text(crate::t_str(MsgKey::HomeTimedPrefix))
                        .text_size(FS_META)
                        .text_color(p.text3)
                        .mr(1.0);
                    for (mins, key) in [
                        (30u64, MsgKey::Chip30mShort),
                        (60, MsgKey::Chip1hShort),
                        (120, MsgKey::Chip2hShort),
                    ] {
                        let active = timed.is_some() && armed_mins == Some(mins);
                        if chip_button(
                            ui,
                            ("timed", mins),
                            p,
                            &t_pub(key),
                            active,
                            Some(&timed_tip),
                            false,
                            reduced,
                        ) {
                            if active {
                                crate::clear_timed_nosleep();
                            } else {
                                crate::set_timed_nosleep_preset(mins);
                            }
                        }
                    }
                });

                ui.spacer();
                ui.separator();

                // In-place bottom micro-strip: fixed 40px height locks both
                // Bento dividers onto one horizontal axis and eliminates height
                // jumps when toggling timed countdown.
                let awake_strip_raw = ui.animate_with(
                    "home_awake_strip",
                    if timed_secs > 0 { 1.0 } else { 0.0 },
                    decel(0.14, reduced),
                );
                let awake_strip_t = if timed_secs > 0 {
                    awake_strip_raw
                } else {
                    1.0 - awake_strip_raw
                };
                let awake_strip_op = 0.35 + 0.65 * awake_strip_t;
                ui.column()
                    .w_fill()
                    .h(40.0)
                    .justify_center()
                    .opacity(awake_strip_op)
                    .body(|ui| {
                        if timed_secs > 0 {
                            let total = crate::timed_nosleep_total_secs().max(timed_secs).max(1);
                            let frac = (timed_secs as f64 / total as f64).clamp(0.0, 1.0);
                            ui.column().w_fill().gap(5.0).body(|ui| {
                                ui.row()
                                    .w_fill()
                                    .justify_between()
                                    .items_center()
                                    .body(|ui| {
                                        ui.text(t_args(
                                            MsgKey::HomeTimedLeft,
                                            &[&fmt_mm_ss(timed_secs)],
                                        ))
                                        .text_size(FS_META)
                                        .font_medium()
                                        .tabular_nums(true)
                                        .text_color(p.primary_variant);
                                        if ghost_accent_btn(
                                            ui,
                                            p,
                                            crate::t_str(MsgKey::MenuNosleepTimedCancel),
                                            None,
                                        ) {
                                            crate::clear_timed_nosleep();
                                        }
                                    });
                                ui.progress(frac).w_fill();
                            });
                        } else {
                            let policy_val = t_pub(if cfg.power.keep_screen_on {
                                MsgKey::HomePolicyScreenOn
                            } else {
                                MsgKey::HomePolicySystemOnly
                            });
                            let battery_val = if cfg.power.allow_on_battery {
                                t_args(
                                    MsgKey::HomeBatteryThreshold,
                                    &[&cfg.power.battery_threshold.to_string()],
                                )
                            } else {
                                t_pub(MsgKey::HomeBatteryAcOnly)
                            };
                            ui.column().w_fill().gap(3.0).body(|ui| {
                                ui.row()
                                    .w_fill()
                                    .justify_between()
                                    .items_center()
                                    .body(|ui| {
                                        ui.text(crate::t_str(MsgKey::HomePolicyLabel))
                                            .text_size(FS_META)
                                            .text_color(p.text3);
                                        ui.text(&policy_val)
                                            .text_size(FS_META)
                                            .font_medium()
                                            .text_color(p.text2);
                                    });
                                ui.row()
                                    .w_fill()
                                    .justify_between()
                                    .items_center()
                                    .body(|ui| {
                                        ui.text(crate::t_str(MsgKey::HomeBatteryLabel))
                                            .text_size(FS_META)
                                            .text_color(p.text3);
                                        ui.text(&battery_val)
                                            .text_size(FS_META)
                                            .tabular_nums(true)
                                            .text_color(p.text2);
                                    });
                            });
                        }
                    });
            });
        }

        // ---- Bento 2: Day / Night ------------------------------------------
        {
            let theme_border_t = ui.animate_with(
                "home_theme_border",
                if cfg.theme.enabled { 1.0 } else { 0.0 },
                decel(0.16, reduced),
            );
            let hc = crate::theme::contrast::active();
            let card_border = if hc {
                p.outline
            } else {
                p.outline
                    .mix(p.primary, theme_border_t * if p.dark { 0.34 } else { 0.24 })
            };
            let mut card = ui
                .column()
                .w_fill()
                .h_fill()
                .bg(p.l1)
                .border(1.0, card_border)
                .rounded(R_CARD)
                .px(14.0)
                .py(10.0)
                .gap(8.0);
            if !p.dark {
                card = card.shadow(4.0, 1.0, p.shadow_card);
            }
            card.body(|ui| {
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .gap(8.0)
                    .body(|ui| {
                        ui.row()
                            .w(Sizing::FILL)
                            .items_center()
                            .gap(10.0)
                            .body(|ui| {
                                let icon = if state.dark {
                                    IconName::Moon
                                } else {
                                    IconName::Sun
                                };
                                animated_icon_badge(
                                    ui,
                                    "home_theme",
                                    p,
                                    icon,
                                    cfg.theme.enabled,
                                    reduced,
                                );
                                ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                                    ui.text(crate::t_str(MsgKey::MenuThemeSwitch))
                                        .text_size(FS_CARD)
                                        .font_semibold()
                                        .text_color(p.text1);
                                    ui.text(home_theme_subtitle(&cfg, state.dark))
                                        .text_size(FS_SUB)
                                        .tabular_nums(true)
                                        .text_color(p.text2)
                                        .truncate();
                                });
                            });

                        let mut auto_on = cfg.theme.enabled;
                        if ui.switch(&mut auto_on, "").min_h(28.0).changed() {
                            crate::theme::engine::toggle_enabled();
                            crate::refresh_status();
                        }
                    });

                let snooze_tip = t_pub(MsgKey::TipThemeSnoozePresets);
                let snooze_armed = crate::snooze_armed_kind();
                let snooze_disabled = !cfg.theme.enabled;
                let snooze_until = crate::theme::engine::snooze_deadline_text();
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .gap(6.0)
                    .body(|ui| {
                        let switch_lbl = t_pub(if state.dark {
                            MsgKey::BtnSwitchLight
                        } else {
                            MsgKey::BtnSwitchDark
                        });
                        if ui
                            .button(switch_lbl)
                            .primary()
                            .small()
                            .tooltip(crate::t_str(MsgKey::TipThemeSwitch))
                            .clicked()
                        {
                            crate::theme::engine::manual_switch();
                        }

                        // Single native disable dim (no parent opacity double-dimming)
                        ui.row().gap(5.0).body(|ui| {
                            for (kind, key) in
                                [(1u8, MsgKey::ChipSnooze30m), (2, MsgKey::Chip1hShort)]
                            {
                                let active = snooze_until.is_some() && snooze_armed == Some(kind);
                                if chip_button(
                                    ui,
                                    ("home_snooze", kind),
                                    p,
                                    &t_pub(key),
                                    active,
                                    Some(&snooze_tip),
                                    snooze_disabled,
                                    reduced,
                                ) {
                                    if active {
                                        crate::clear_theme_snooze();
                                    } else {
                                        crate::set_theme_snooze_preset(kind);
                                    }
                                }
                            }
                        });
                    });

                ui.spacer();
                ui.separator();

                // Compute 24h light/dark window for the compact solar micro-bar
                let is_sunrise = cfg.theme.mode == candykit_core::schema::ThemeMode::Sunrise;
                let (rise_min, set_min) = if is_sunrise {
                    crate::theme::engine::solar_window(cfg.theme.ip_location).unwrap_or_else(|| {
                        (
                            candykit_core::automation::parse_hhmm(&cfg.theme.light_time)
                                .unwrap_or(420),
                            candykit_core::automation::parse_hhmm(&cfg.theme.dark_time)
                                .unwrap_or(1140),
                        )
                    })
                } else {
                    (
                        candykit_core::automation::parse_hhmm(&cfg.theme.light_time).unwrap_or(420),
                        candykit_core::automation::parse_hhmm(&cfg.theme.dark_time).unwrap_or(1140),
                    )
                };
                let now_min = local_now_minutes();

                // In-place bottom micro-strip: fixed 40px height matches Bento 1
                // so both separators stay aligned and toggling snooze never
                // resizes either card.
                let snooze_on = snooze_until.is_some() && cfg.theme.enabled;
                let theme_strip_raw = ui.animate_with(
                    "home_theme_strip",
                    if snooze_on { 1.0 } else { 0.0 },
                    decel(0.14, reduced),
                );
                let theme_strip_t = if snooze_on {
                    theme_strip_raw
                } else {
                    1.0 - theme_strip_raw
                };
                let theme_strip_op = 0.35 + 0.65 * theme_strip_t;
                ui.column()
                    .w_fill()
                    .h(40.0)
                    .justify_center()
                    .opacity(theme_strip_op)
                    .body(|ui| {
                        if let Some(ref until_str) = snooze_until
                            && cfg.theme.enabled
                        {
                            ui.column().w_fill().gap(5.0).body(|ui| {
                                ui.row()
                                    .w_fill()
                                    .justify_between()
                                    .items_center()
                                    .body(|ui| {
                                        ui.text(t_args(MsgKey::HomeSnoozeUntil, &[until_str]))
                                            .text_size(FS_META)
                                            .font_medium()
                                            .tabular_nums(true)
                                            .text_color(p.primary_variant);
                                        if ghost_accent_btn(
                                            ui,
                                            p,
                                            crate::t_str(MsgKey::BtnCancelSnooze),
                                            None,
                                        ) {
                                            crate::clear_theme_snooze();
                                        }
                                    });
                                draw_solar_micro_bar(ui, p, rise_min, set_min, now_min, reduced);
                            });
                        } else {
                            let solar_op = ui.animate_with(
                                "home_solar_op",
                                if cfg.theme.enabled { 1.0 } else { 0.54 },
                                decel(0.15, reduced),
                            );
                            let rise_hhmm = format!("{:02}:{:02}", rise_min / 60, rise_min % 60);
                            let set_hhmm = format!("{:02}:{:02}", set_min / 60, set_min % 60);
                            let now_hhmm = format!(
                                "{:02}:{:02}",
                                (now_min / 60).clamp(0, 23),
                                (now_min % 60).clamp(0, 59)
                            );
                            let rise_lbl = format!(
                                "{rise_hhmm} {}",
                                t_pub(if is_sunrise {
                                    MsgKey::ThemeSunriseShort
                                } else {
                                    MsgKey::ThemeLightShort
                                })
                            );
                            let set_lbl = format!(
                                "{set_hhmm} {}",
                                t_pub(if is_sunrise {
                                    MsgKey::ThemeSunsetShort
                                } else {
                                    MsgKey::ThemeDarkShort
                                })
                            );
                            let now_lbl = t_args(MsgKey::ThemeSolarNow, &[&now_hhmm]);
                            let time_op = if cfg.theme.enabled { 1.0 } else { 0.80 };
                            ui.column().w_fill().gap(4.0).body(|ui| {
                                ui.row().w_fill().opacity(solar_op).body(|ui| {
                                    draw_solar_micro_bar(
                                        ui, p, rise_min, set_min, now_min, reduced,
                                    );
                                });
                                ui.row()
                                    .w_fill()
                                    .opacity(time_op)
                                    .justify_between()
                                    .items_center()
                                    .body(|ui| {
                                        ui.text(&rise_lbl)
                                            .text_size(FS_META)
                                            .tabular_nums(true)
                                            .text_color(p.text3);
                                        ui.text(&now_lbl)
                                            .text_size(FS_META)
                                            .font_medium()
                                            .tabular_nums(true)
                                            .text_color(p.text2);
                                        ui.text(&set_lbl)
                                            .text_size(FS_META)
                                            .tabular_nums(true)
                                            .text_color(p.text3);
                                    });
                            });
                        }
                    });
            });
        }
    });

    // ---- Optional AI Quota compact summary card (hidden when disabled) -----
    if crate::ui::pages::agents::is_active_for_surfaces(state) {
        render_home_agents_card(ui, p, state);
    }

    // ---- Section 1: Quick toggles (3 uniform split-rows with switches) -----
    ui.text(crate::t_str(MsgKey::SectionQuickToggles))
        .text_size(FS_CTRL)
        .font_semibold()
        .text_color(p.text3)
        .mt(10.0)
        .mb(5.0)
        .ml(2.0);
    l1_card(ui, p, |ui| {
        // Row 1: Idle Monitoring
        let paused_by_nosleep = power.idle_requested && awake;
        let (idle_tag, idle_tone) = if let Some(left) = crate::warning::active_seconds_left() {
            (
                t_args(
                    MsgKey::StatusMonitorWarning,
                    &[
                        &left.to_string(),
                        &crate::menu_action_label(cfg.idle.action.as_str()),
                    ],
                ),
                TagTone::Warning,
            )
        } else if paused_by_nosleep {
            (t_pub(MsgKey::StatusPaused), TagTone::Neutral)
        } else if power.idle_requested {
            (t_pub(MsgKey::HomeIdleRunning), TagTone::Primary)
        } else {
            (t_pub(MsgKey::HomeAwakeOff), TagTone::Neutral)
        };
        let idle_sub = if paused_by_nosleep {
            t_pub(MsgKey::StatusPausedByNosleep)
        } else {
            t_args(
                MsgKey::HomeIdleSub,
                &[
                    &cfg.idle.timeout_minutes.to_string(),
                    &crate::menu_action_label(cfg.idle.action.as_str()),
                ],
            )
        };
        let (nav, tog) = home_feature_row(
            ui,
            p,
            "idle",
            IconName::Hourglass,
            crate::t_str(MsgKey::PowerIdle),
            &idle_tag,
            idle_tone,
            &idle_sub,
            crate::t_str(MsgKey::TipIdle),
            cfg.idle.enabled,
            false,
            reduced,
        );
        if nav {
            state.navigate_to(Page::Power);
        }
        if let Some(next) = tog {
            toggle_idle(state, next);
        }

        row_divider(ui, p);

        // Row 2: Automatic Tasks (keeps aligned right switch; disabled when 0 tasks)
        let (auto_total, auto_enabled) = {
            let rules = crate::runtime::lock(&crate::automation::RULES);
            (rules.len(), rules.iter().filter(|r| r.enabled).count())
        };
        let (auto_tag, auto_tone, auto_sub, auto_checked, auto_disabled, auto_tip) =
            if auto_total == 0 {
                let empty_tag = if cfg.automation.enabled {
                    t_pub(MsgKey::HomeAutoEmptyTag)
                } else {
                    t_pub(MsgKey::HomeAutoPaused)
                };
                (
                    empty_tag,
                    TagTone::Neutral,
                    t_pub(MsgKey::AutoEnableSub),
                    false,
                    true,
                    t_pub(MsgKey::TipHomeAutoEmpty),
                )
            } else {
                let (tag, tone) = if cfg.automation.enabled {
                    (
                        t_args(MsgKey::StatusAutomationCount, &[&auto_enabled.to_string()]),
                        TagTone::Primary,
                    )
                } else {
                    (t_pub(MsgKey::HomeAutoPaused), TagTone::Neutral)
                };
                let sub = if !cfg.automation.enabled {
                    t_args(MsgKey::AutomationOverviewPaused, &[&auto_total.to_string()])
                } else if let Some(next) = crate::automation::next_scheduled() {
                    t_args(MsgKey::AutomationNextFormat, &[&next])
                } else {
                    t_pub(MsgKey::AutomationNoUpcoming)
                };
                (tag, tone, sub, cfg.automation.enabled, false, String::new())
            };
        let (nav, tog) = home_feature_row(
            ui,
            p,
            "auto",
            IconName::Repeat,
            crate::t_str(MsgKey::MenuAutomationSection),
            &auto_tag,
            auto_tone,
            &auto_sub,
            &auto_tip,
            auto_checked,
            auto_disabled,
            reduced,
        );
        if nav {
            state.navigate_to(Page::Auto);
        }
        if let Some(next) = tog {
            if let Err(err) = crate::edit_config(|c| c.automation.enabled = next) {
                state.toast(ToastKind::Error, err);
            } else {
                crate::apply_stay_awake();
                crate::refresh_status();
            }
        }

        row_divider(ui, p);

        // Row 3: Context Menu
        let ctx_rule_cnt = crate::runtime::lock(&crate::ctx::exec::CTX_RULES)
            .iter()
            .filter(|r| !r.separator)
            .count();
        let enh_cnt = [
            cfg.ctx.copy.enabled,
            cfg.ctx.enhance.copy_content,
            cfg.ctx.enhance.file_hash,
            cfg.ctx.enhance.perm_delete,
            cfg.ctx.enhance.unblock,
            cfg.ctx.enhance.open_terminal,
            cfg.ctx.enhance.open_admin_terminal,
            cfg.ctx.enhance.copy_tree,
            cfg.ctx.enhance.take_ownership,
            cfg.ctx.enhance.toggle_hidden,
            cfg.ctx.enhance.reg_dll,
        ]
        .into_iter()
        .filter(|&v| v)
        .count();
        let (ctx_tag, ctx_tone) = if cfg.ctx.enabled {
            (t_pub(MsgKey::StatusEnabled), TagTone::Primary)
        } else {
            (t_pub(MsgKey::HomeAwakeOff), TagTone::Neutral)
        };
        let ctx_sub = if !cfg.ctx.enabled {
            t_pub(MsgKey::HomeCtxOffSub)
        } else if enh_cnt == 0 && ctx_rule_cnt == 0 {
            t_pub(MsgKey::HomeCtxEmpty)
        } else if ctx_rule_cnt == 0 {
            t_args(MsgKey::HomeCtxEnhOnly, &[&enh_cnt.to_string()])
        } else if enh_cnt == 0 {
            t_args(MsgKey::HomeCtxSubRulesOnly, &[&ctx_rule_cnt.to_string()])
        } else {
            t_args(
                MsgKey::HomeCtxEnhAndRules,
                &[&enh_cnt.to_string(), &ctx_rule_cnt.to_string()],
            )
        };
        let (nav, tog) = home_feature_row(
            ui,
            p,
            "ctx",
            IconName::Menu,
            crate::t_str(MsgKey::CtxManagerTitle),
            &ctx_tag,
            ctx_tone,
            &ctx_sub,
            crate::t_str(MsgKey::TipHomeCtxSwitch),
            cfg.ctx.enabled,
            false,
            reduced,
        );
        if nav {
            state.navigate_to(Page::Ctx);
        }
        if let Some(next) = tog {
            if let Err(err) = crate::edit_config(|c| c.ctx.enabled = next) {
                state.toast(ToastKind::Error, err);
            } else {
                crate::ctx::menu::sync("home-toggle");
                crate::refresh_status();
            }
        }
    });

    // ---- Section 2: More tools (2x2 navigation cards) ----------------------
    ui.text(crate::t_str(MsgKey::SectionMoreTools))
        .text_size(FS_CTRL)
        .font_semibold()
        .text_color(p.text3)
        .mt(10.0)
        .mb(5.0)
        .ml(2.0);
    ui.grid_cols(2).w_fill().gap(10.0).body(|ui| {
        // Tile 1: Screen HUD
        let mut active_parts: Vec<String> = Vec::new();
        if cfg.hud.lock_keys.enabled {
            active_parts.push(t_pub(MsgKey::HudSectionLock));
        }
        if cfg.hud.key_cast.enabled {
            active_parts.push(t_pub(MsgKey::HudSectionKey));
        }
        if cfg.hud.find_mouse.enabled {
            active_parts.push(t_pub(MsgKey::FmmSection));
        }
        let any_hud_on = !active_parts.is_empty();
        let hud_tag: Option<String> = if active_parts.len() >= 2 {
            Some(t_args(
                MsgKey::HomeHudActiveCount,
                &[&active_parts.len().to_string()],
            ))
        } else if cfg.hud.key_cast.enabled {
            Some(t_pub(MsgKey::HomeHudKeyActive))
        } else if cfg.hud.find_mouse.enabled {
            Some(t_pub(MsgKey::FmmSection))
        } else if cfg.hud.lock_keys.enabled {
            let any_lock =
                cfg.hud.lock_keys.caps || cfg.hud.lock_keys.num || cfg.hud.lock_keys.scroll;
            Some(t_pub(if any_lock {
                MsgKey::HomeHudLockShort
            } else {
                MsgKey::HudKeysNoneTag
            }))
        } else {
            None
        };
        let hud_sub = if !any_hud_on {
            t_pub(MsgKey::HomeHudOffSub)
        } else if active_parts.len() >= 2 {
            active_parts.join(" · ")
        } else if cfg.hud.key_cast.enabled {
            t_pub(MsgKey::HomeHudKeyOnlySub)
        } else if cfg.hud.find_mouse.enabled {
            t_pub(match cfg.hud.find_mouse.trigger.as_str() {
                "shake" => MsgKey::FmmTriggerShake,
                "both" => MsgKey::FmmTriggerBoth,
                _ => MsgKey::FmmTriggerCtrl,
            })
        } else {
            t_pub(MsgKey::HomeHudLockOnSub)
        };
        if home_tool_card(
            ui,
            p,
            "hud",
            IconName::Keyboard,
            crate::t_str(MsgKey::PageHud),
            hud_tag.as_deref(),
            if any_hud_on {
                TagTone::Primary
            } else {
                TagTone::Neutral
            },
            &hud_sub,
            any_hud_on,
            reduced,
        ) {
            state.navigate_to(Page::Hud);
        }

        // Tile 2: Startup & Services
        let startup_pending = state.startup.pending_ops.len();
        let startup_tag = (startup_pending > 0).then(|| {
            t_args(
                MsgKey::HomeStartupPendingTag,
                &[&startup_pending.to_string()],
            )
        });
        if home_tool_card(
            ui,
            p,
            "startup",
            IconName::Rocket,
            crate::t_str(MsgKey::PageStartup),
            startup_tag.as_deref(),
            if startup_pending > 0 {
                TagTone::Warning
            } else {
                TagTone::Neutral
            },
            crate::t_str(MsgKey::HomeStartupSub),
            false,
            reduced,
        ) {
            state.navigate_to(Page::Startup);
        }

        // Tile 3: Project Updates
        let mon_updatable = state.monitor.updatable_count();
        let mon_tag = (mon_updatable > 0)
            .then(|| t_args(MsgKey::HomeMonitorUpdatesTag, &[&mon_updatable.to_string()]));
        if home_tool_card(
            ui,
            p,
            "monitor",
            IconName::Download,
            crate::t_str(MsgKey::PageMonitor),
            mon_tag.as_deref(),
            if mon_updatable > 0 {
                TagTone::Primary
            } else {
                TagTone::Neutral
            },
            crate::t_str(MsgKey::HomeMonitorSub),
            mon_updatable > 0,
            reduced,
        ) {
            state.navigate_to(Page::Monitor);
        }

        // Tile 4: Hosts Manager
        let hosts_pending = state.hosts.pending_count();
        let hosts_tag = (hosts_pending > 0)
            .then(|| t_args(MsgKey::HomeStartupPendingTag, &[&hosts_pending.to_string()]));
        if home_tool_card(
            ui,
            p,
            "hosts",
            IconName::Globe,
            crate::t_str(MsgKey::PageHosts),
            hosts_tag.as_deref(),
            if hosts_pending > 0 {
                TagTone::Warning
            } else {
                TagTone::Neutral
            },
            crate::t_str(MsgKey::HomeHostsSub),
            false,
            reduced,
        ) {
            state.navigate_to(Page::Hosts);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn render_home_agents_card(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let providers = cfg_map(|c| c.agent_usage.enabled_providers.clone());
    let urgent: Vec<candykit_core::agent_usage::ProviderSnapshot> = state
        .agents
        .store
        .urgent_snapshots(&providers, 4)
        .into_iter()
        .cloned()
        .collect();
    if urgent.is_empty() {
        return;
    }
    let low_cnt = state.agents.store.low_count(&providers);
    let now = crate::agent_usage::logs::now_unix_secs();

    let mut open_page = false;
    let mut open_detail_req: Option<(candykit_core::agent_usage::AgentProviderId, String)> = None;

    ui.column().w_fill().mt(10.0).body(|ui| {
        l1_card(ui, p, |ui| {
            // Compact single-row header (32px) with 3px concentric inset
            ui.row().w_fill().p(3.0).body(|ui| {
                let hdr_resp = ui
                    .row()
                    .w_fill()
                    .h(30.0)
                    .px(9.0)
                    .rounded(R_ROW)
                    .items_center()
                    .justify_between()
                    .gap(8.0)
                    .hover(|s| s.bg(p.row_hover))
                    .active(|s| s.bg(p.row_active))
                    .body_with_response(|ui| {
                        ui.row().items_center().gap(6.0).body(|ui| {
                            ui.text(crate::t_str(MsgKey::PageAgents))
                                .text_size(FS_CTRL)
                                .font_semibold()
                                .text_color(p.text1);
                            if low_cnt > 0 {
                                let low_lbl =
                                    t_args(MsgKey::AgentsTopbarLow, &[&low_cnt.to_string()]);
                                pill_tag(ui, p, &low_lbl, TagTone::Warning);
                            }
                        });
                        ui.row().items_center().gap(3.0).body(|ui| {
                            ui.text(crate::t_str(MsgKey::AgentsHomeViewAll))
                                .text_size(FS_SUB)
                                .font_medium()
                                .text_color(p.primary_variant);
                            ui.icon(IconName::ChevronRight)
                                .size(12.0)
                                .text_color(p.primary_variant);
                        });
                    });
                if hdr_resp.clicked() {
                    open_page = true;
                }
            });

            row_divider(ui, p);

            // Adaptive 1..=4 column mini-meter strip (urgent first)
            let cols = urgent.len().clamp(1, 4) as u32;
            ui.grid_cols(cols)
                .w_fill()
                .gap(6.0)
                .px(5.0)
                .py(5.0)
                .body(|ui| {
                    for snap in &urgent {
                        let win = snap.windows.first();
                        let pct = win.map(|w| w.remain_pct).unwrap_or(0);
                        let metric = win
                            .map(|w| w.detail.clone())
                            .unwrap_or_else(|| "—".to_string());
                        let is_low = snap.status == candykit_core::agent_usage::ProviderStatus::Low;
                        let reset = win
                            .map(|w| {
                                if let Some(ts) = w.reset_at_unix {
                                    t_args(
                                        MsgKey::AgentsResetIn,
                                        &[&candykit_core::agent_usage::format_countdown(ts, now)],
                                    )
                                } else {
                                    w.reset_hint.clone()
                                }
                            })
                            .unwrap_or_default();
                        let same_id_cnt = urgent.iter().filter(|x| x.id == snap.id).count();
                        let title = if same_id_cnt >= 2 && !snap.account.is_empty() {
                            let tag: String = snap.account.chars().take(6).collect();
                            format!("{} · {tag}", snap.id.short_name())
                        } else {
                            snap.id.short_name().to_string()
                        };

                        let resp = ui
                            .column()
                            .w_fill()
                            .rounded(R_ROW)
                            .px(7.0)
                            .py(6.0)
                            .gap(4.0)
                            .hover(|s| s.bg(p.row_hover))
                            .active(|s| s.bg(p.row_active))
                            .body_with_response(|ui| {
                                ui.row()
                                    .w_fill()
                                    .justify_between()
                                    .items_center()
                                    .gap(4.0)
                                    .body(|ui| {
                                        ui.text(&title)
                                            .text_size(FS_CTRL)
                                            .font_medium()
                                            .text_color(p.text1)
                                            .truncate();
                                        ui.text(&metric)
                                            .text_size(FS_CTRL)
                                            .font_semibold()
                                            .tabular_nums(true)
                                            .text_color(if is_low { p.warning } else { p.text1 });
                                    });
                                let frac = (f64::from(pct) / 100.0).clamp(0.0, 1.0);
                                let mut bar_th = ui.theme();
                                let track = p.text1.alpha(if p.dark { 0.14 } else { 0.10 });
                                bar_th.accent = if is_low { p.warning } else { p.primary };
                                bar_th.muted = track;
                                bar_th.secondary = track;
                                ui.with_theme(bar_th, |ui| {
                                    ui.progress(frac).w_fill();
                                });
                                if !reset.is_empty() {
                                    ui.text(&reset)
                                        .text_size(FS_META)
                                        .tabular_nums(true)
                                        .text_color(p.text3)
                                        .truncate();
                                }
                            });
                        if resp.clicked() {
                            open_detail_req = Some((snap.id, snap.store_key()));
                        }
                    }
                });
        });
    });

    if let Some((id, key)) = open_detail_req {
        state.navigate_to(Page::Agents);
        crate::ui::pages::agents::open_detail_key(state, id, key);
    } else if open_page {
        state.navigate_to(Page::Agents);
    }
}

#[allow(clippy::too_many_arguments)]
fn home_tool_card(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    id: &'static str,
    icon: IconName,
    title: &str,
    tag_text: Option<&str>,
    tag_tone: TagTone,
    sub: &str,
    highlight: bool,
    reduced: bool,
) -> bool {
    let mut card = ui
        .column()
        .w_fill()
        .h_fill()
        .bg(p.l1)
        .border(1.0, p.outline)
        .rounded(R_CARD)
        .px(12.0)
        .py(9.0)
        .gap(6.0)
        .hover(move |s| s.bg(p.row_hover).border(1.0, p.outline_hover))
        .active(move |s| s.bg(p.row_active).border(1.0, p.outline_hover));
    if !p.dark {
        card = card.shadow(4.0, 1.0, p.shadow_card);
    }
    let resp = card.body_with_response(|ui| {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .gap(6.0)
            .body(|ui| {
                animated_icon_badge(ui, ("home_tool", id), p, icon, highlight, reduced);
                ui.row().items_center().gap(5.0).body(|ui| {
                    if let Some(tag) = tag_text {
                        pill_tag(ui, p, tag, tag_tone);
                    }
                    ui.icon(IconName::ChevronRight)
                        .size(13.0)
                        .text_color(p.text3);
                });
            });
        ui.column().w_fill().gap(1.0).body(|ui| {
            ui.text(title)
                .text_size(FS_BODY)
                .font_semibold()
                .text_color(p.text1)
                .truncate();
            ui.text(sub)
                .text_size(FS_SUB)
                .tabular_nums(true)
                .text_color(p.text2)
                .truncate();
        });
    });
    resp.clicked()
}

#[allow(clippy::too_many_arguments)]
fn home_feature_row(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    id: &'static str,
    icon: IconName,
    title: &str,
    tag_text: &str,
    tag_tone: TagTone,
    sub: &str,
    tip: &str,
    mut checked: bool,
    switch_disabled: bool,
    reduced: bool,
) -> (bool, Option<bool>) {
    let mut navigated = false;
    let mut toggled = None;
    let tag_active = !matches!(tag_tone, TagTone::Neutral);
    let raw_pill = ui.animate_with(
        ("home_pill", id),
        if tag_active { 1.0 } else { 0.0 },
        decel(0.14, reduced),
    );
    let pill_t = if tag_active { raw_pill } else { 1.0 - raw_pill };
    let pill_op = 0.40 + 0.60 * pill_t;
    // Split-row pattern: navigable left zone with subtle chevron + vertical
    // divider separating the independent right-hand Switch.
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(8.0)
        .pl(3.0)
        .pr(12.0)
        .py(2.0)
        .body(|ui| {
            let lead_resp = ui
                .row()
                .w(Sizing::FILL)
                .items_center()
                .gap(11.0)
                .px(9.0)
                .py(5.0)
                .rounded(R_ROW)
                .row_interactive(p)
                .body_with_response(|ui| {
                    animated_icon_badge(
                        ui,
                        ("home_row", id),
                        p,
                        icon,
                        checked && !switch_disabled,
                        reduced,
                    );
                    ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                        ui.row().items_center().gap(7.0).body(|ui| {
                            ui.text(title)
                                .text_size(FS_BODY)
                                .font_medium()
                                .text_color(p.text1);
                            ui.row().opacity(pill_op).body(|ui| {
                                pill_tag(ui, p, tag_text, tag_tone);
                            });
                        });
                        ui.text(sub)
                            .text_size(FS_SUB)
                            .tabular_nums(true)
                            .text_color(p.text2)
                            .truncate();
                    });
                    ui.icon(IconName::ChevronRight)
                        .size(13.0)
                        .text_color(p.text3);
                });
            if lead_resp.clicked() {
                navigated = true;
            }
            vertical_row_divider(ui, p);
            let mut sw = ui.switch(&mut checked, "").min_h(28.0);
            if switch_disabled {
                sw = sw.disabled(true);
            }
            if !tip.is_empty() {
                sw = sw.tooltip(tip);
            }
            if !switch_disabled && sw.changed() {
                toggled = Some(checked);
            }
        });
    (navigated, toggled)
}

fn home_theme_subtitle(cfg: &candykit_core::schema::AppConfig, dark: bool) -> String {
    if !cfg.theme.enabled {
        return t_pub(if dark {
            MsgKey::HomeThemeOffDark
        } else {
            MsgKey::HomeThemeOffLight
        });
    }
    if let Some(manual) = crate::theme::engine::manual_override_status() {
        return manual;
    }
    if cfg.theme.mode == candykit_core::schema::ThemeMode::Sunrise
        && let Some((rise, set)) = crate::theme::engine::solar_window(cfg.theme.ip_location)
    {
        let (key, mins) = if dark {
            (MsgKey::HomeThemeDarkRise, rise)
        } else {
            (MsgKey::HomeThemeLightSet, set)
        };
        let hhmm = format!("{:02}:{:02}", mins / 60, mins % 60);
        return t_args(key, &[&hhmm]);
    }
    let (key, hhmm) = if dark {
        (MsgKey::HomeThemeDarkFixed, cfg.theme.light_time.as_str())
    } else {
        (MsgKey::HomeThemeLightFixed, cfg.theme.dark_time.as_str())
    };
    t_args(key, &[hhmm])
}

/// Shared Stay Awake toggle enforcing mutual exclusion with Idle Monitoring.
pub fn toggle_nosleep(state: &mut UiState, next: bool) {
    let was_idle = cfg_map(|c| c.idle.enabled);
    if let Err(err) = crate::edit_config(|c| {
        c.power.stay_awake = next;
        if next {
            c.idle.enabled = false;
        }
    }) {
        state.toast(ToastKind::Error, err);
        return;
    }
    if next {
        crate::clear_timed_nosleep();
    }
    if next && was_idle {
        state.toast(ToastKind::Warning, t_pub(MsgKey::ToastNosleepPausedIdle));
    }
    crate::apply_stay_awake();
    crate::refresh_status();
}

/// Shared Idle Monitoring toggle enforcing mutual exclusion with Stay Awake.
pub fn toggle_idle(state: &mut UiState, next: bool) {
    let was_awake = cfg_map(|c| c.power.stay_awake) || crate::timed_nosleep_state().is_some();
    if let Err(err) = crate::edit_config(|c| {
        c.idle.enabled = next;
        if next {
            c.power.stay_awake = false;
        }
    }) {
        state.toast(ToastKind::Error, err);
        return;
    }
    if next {
        crate::clear_timed_nosleep();
        if was_awake {
            state.toast(ToastKind::Warning, t_pub(MsgKey::ToastIdlePausedNosleep));
        }
    }
    crate::apply_stay_awake();
    crate::refresh_status();
}
