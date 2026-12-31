//! Page 3: Day/Night Theme — Schedule (24h read-only solar timeline, snooze,
//! sunrise/fixed settings, theme repair) & Appearance Linking (wallpapers,
//! cursor schemes, restore previous / system defaults).

use candykit_core::i18n::MsgKey;
use cpui::{FileDialog, Sizing, Ui};

use crate::theme::AppearanceChanges;
use crate::ui::state::{ConfirmModal, ThemeSubTab, ToastKind, UiState, UndoPayload};
use crate::ui::tokens::{CandyPalette, FS_CARD, FS_SUB, R_ROW, W_CTRL_LG, W_CTRL_SM, decel};
use crate::ui::widgets::{
    ContainerDynExt, MenuChoice, chip_button, draw_solar_timeline, l1_card, local_now_minutes,
    menu_select, row_divider, section_label, segmented_choice, select_index, setting_row,
    setting_switch_row, time_hhmm_input,
};
use crate::{cfg_map, t_args, t_pub};

const ACTION_BROWSE_WALL: &str = "__action_browse_wall__";
const ACTION_REMOVE_WALL: &str = "__action_remove_wall__";
const ACTION_INSTALL_INF: &str = "__action_install_inf__";

pub fn render_header(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    // ---- Sub-toolbar: Segmented tabs + Repair & Switch Now actions ---------
    let repairing = crate::theme::engine::repair_running();
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .body(|ui| {
            if segmented_choice(
                ui,
                p,
                &mut state.theme_tab,
                &[
                    (
                        ThemeSubTab::Schedule,
                        crate::t_str(MsgKey::ThemeTabSchedule),
                    ),
                    (
                        ThemeSubTab::Appearance,
                        crate::t_str(MsgKey::ThemeTabAppearance),
                    ),
                ],
            ) {
                state.reset_scroll = true;
            }
            ui.row().items_center().gap(6.0).body(|ui| {
                let repair_lbl = if repairing {
                    t_pub(MsgKey::ThemeRepairStarted)
                } else {
                    t_pub(MsgKey::ThemeRepairTitle)
                };
                if ui
                    .button(repair_lbl)
                    .outline()
                    .small()
                    .disabled(repairing)
                    .focusable_when_disabled(true)
                    .tooltip(crate::t_str(MsgKey::TipThemeRepair))
                    .clicked()
                {
                    crate::theme::engine::repair();
                }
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
            });
        });
}

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let cfg = crate::runtime::cfg_snapshot();

    // Handle async FileDialog results for wallpaper browse & cursor .inf install
    if let Some([path]) = ui.file_dialog_result("browse_wallpaper") {
        let path_str = path.to_string_lossy().to_string();
        let dark_side = state.browse_wallpaper_dark;
        let result = crate::edit_config(|c| {
            c.theme
                .wallpapers
                .retain(|p| !p.eq_ignore_ascii_case(&path_str));
            c.theme.wallpapers.push(path_str.clone());
            if c.theme.wallpapers.len() > 8 {
                let extra = c.theme.wallpapers.len() - 8;
                c.theme.wallpapers.drain(..extra);
            }
            if dark_side {
                c.theme.dark_wallpaper = path_str.clone();
            } else {
                c.theme.light_wallpaper = path_str.clone();
            }
        });
        match result {
            Ok(()) => {
                let mut changes = AppearanceChanges::default();
                changes.wallpaper[usize::from(dark_side)] = true;
                crate::theme::engine::apply_current_side(changes);
            }
            Err(err) => state.toast(ToastKind::Error, err),
        }
    }
    if let Some([path]) = ui.file_dialog_result("install_cursor_inf") {
        let path_str = path.to_string_lossy().to_string();
        crate::appearance::install_cursor_inf(&path_str);
        state.cursor_schemes_loaded = false;
    }

    ui.column().w_fill().body(|ui| {
        // ---- Master toggle card (shared across Schedule & Appearance tabs) -
        ui.column().w_fill().mb(10.0).body(|ui| {
            l1_card(ui, p, |ui| {
                let mut enabled = cfg.theme.enabled;
                if setting_switch_row(
                    ui,
                    p,
                    crate::t_str(MsgKey::ThemeEnableTitle),
                    Some(crate::t_str(MsgKey::ThemeEnableSub)),
                    false,
                    &mut enabled,
                    None,
                ) {
                    crate::theme::engine::toggle_enabled();
                    crate::refresh_status();
                }
            });
        });

        match state.theme_tab {
            ThemeSubTab::Schedule => render_schedule(ui, p, state, &cfg),
            ThemeSubTab::Appearance => render_appearance(ui, p, state, &cfg),
        }
    });
}

fn render_schedule(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    cfg: &candykit_core::schema::AppConfig,
) {
    let disabled = !cfg.theme.enabled;
    let is_sunrise = cfg.theme.mode == candykit_core::schema::ThemeMode::Sunrise;

    // Compute light/dark boundary minutes for headline + solar timeline
    let (rise_min, set_min) = if is_sunrise {
        crate::theme::engine::solar_window(cfg.theme.ip_location).unwrap_or_else(|| {
            (
                candykit_core::automation::parse_hhmm(&cfg.theme.light_time).unwrap_or(420),
                candykit_core::automation::parse_hhmm(&cfg.theme.dark_time).unwrap_or(1140),
            )
        })
    } else {
        (
            candykit_core::automation::parse_hhmm(&cfg.theme.light_time).unwrap_or(420),
            candykit_core::automation::parse_hhmm(&cfg.theme.dark_time).unwrap_or(1140),
        )
    };
    let rise_hhmm = format!("{:02}:{:02}", rise_min / 60, rise_min % 60);
    let set_hhmm = format!("{:02}:{:02}", set_min / 60, set_min % 60);
    let headline = if is_sunrise {
        format!(
            "{} {rise_hhmm} · {} {set_hhmm}",
            t_pub(MsgKey::ThemeSunriseShort),
            t_pub(MsgKey::ThemeSunsetShort)
        )
    } else {
        format!(
            "{} {rise_hhmm} · {} {set_hhmm}",
            t_pub(MsgKey::ThemeLightShort),
            t_pub(MsgKey::ThemeDarkShort)
        )
    };
    let loc_status = location_status_text(cfg);

    // ---- Top Solar Card ----------------------------------------------------
    l1_card(ui, p, |ui| {
        ui.column().w_fill().px(16.0).py(14.0).gap(10.0).body(|ui| {
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .gap(8.0)
                .body(|ui| {
                    ui.text(&headline)
                        .text_size(FS_CARD)
                        .font_semibold()
                        .tabular_nums(true)
                        .text_color(p.text1);
                    ui.text(&loc_status)
                        .text_size(FS_SUB)
                        .text_color(p.text2)
                        .truncate();
                });

            let solar_op = ui.animate_with(
                "theme_solar_op",
                if disabled { 0.54 } else { 1.0 },
                decel(0.15, state.reduced_motion),
            );
            let rise_tag = if is_sunrise {
                format!("{rise_hhmm} {}", t_pub(MsgKey::ThemeSunriseShort))
            } else {
                format!("{rise_hhmm} {}", t_pub(MsgKey::ThemeLightShort))
            };
            let set_tag = if is_sunrise {
                format!("{set_hhmm} {}", t_pub(MsgKey::ThemeSunsetShort))
            } else {
                format!("{set_hhmm} {}", t_pub(MsgKey::ThemeDarkShort))
            };
            ui.column().w_fill().gap(10.0).body(|ui| {
                ui.column().w_fill().opacity(solar_op).body(|ui| {
                    draw_solar_timeline(
                        ui,
                        p,
                        rise_min,
                        set_min,
                        local_now_minutes(),
                        rise_tag,
                        set_tag,
                        "",
                        state.reduced_motion,
                    );
                });

                ui.separator();

                let snooze_tip = t_pub(MsgKey::TipThemeSnoozePresets);
                let armed = crate::snooze_armed_kind();
                let snooze_active = crate::theme::engine::snooze_deadline().is_some();
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .body(|ui| {
                        let snooze_lbl = crate::theme::engine::snooze_deadline_text()
                            .map(|until| t_args(MsgKey::ThemeScheduleSnoozedLine, &[&until]))
                            .unwrap_or_else(|| t_pub(MsgKey::ThemeSnoozeLabel));
                        ui.row().opacity(solar_op).body(|ui| {
                            ui.text(snooze_lbl).text_size(FS_SUB).text_color(p.text2);
                        });
                        // Chips rely on cpui's single native `.disabled(disabled)` dim
                        ui.row().gap(5.0).body(|ui| {
                            for (kind, key) in [
                                (1u8, MsgKey::Chip30mShort),
                                (2, MsgKey::Chip1hShort),
                                (3, MsgKey::ChipSnoozeMorning),
                            ] {
                                let is_on = snooze_active && armed == Some(kind);
                                if chip_button(
                                    ui,
                                    ("theme_snooze", kind),
                                    p,
                                    &t_pub(key),
                                    is_on,
                                    Some(&snooze_tip),
                                    disabled,
                                    state.reduced_motion,
                                ) {
                                    if is_on {
                                        crate::clear_theme_snooze();
                                    } else {
                                        crate::set_theme_snooze_preset(kind);
                                    }
                                }
                            }
                        });
                    });
            });
        });
    });

    // ---- Auto-switch Settings Card -----------------------------------------
    section_label(ui, p, crate::t_str(MsgKey::SectionAutoSwitch));
    l1_card(ui, p, |ui| {
        let mut mode_idx: u8 = if is_sunrise { 0 } else { 1 };
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::SettingsThemeMode),
            None,
            disabled,
            |ui| {
                if segmented_choice(
                    ui,
                    p,
                    &mut mode_idx,
                    &[
                        (0u8, crate::t_str(MsgKey::SettingsThemeSunrise)),
                        (1u8, crate::t_str(MsgKey::SettingsThemeFixed)),
                    ],
                ) {
                    let next_mode = if mode_idx == 0 { "sunrise" } else { "fixed" };
                    if let Err(err) = crate::edit_config(|c| {
                        c.theme.mode = candykit_core::schema::ThemeMode::from_str_lossy(next_mode)
                    }) {
                        state.toast(ToastKind::Error, err);
                    } else {
                        crate::refresh_status();
                    }
                }
            },
        );

        row_divider(ui, p);
        if is_sunrise {
            let loc_labels = [
                t_pub(MsgKey::SettingsLocationAuto),
                t_pub(MsgKey::SettingsLocationIp),
            ];
            let loc_refs = [loc_labels[0].as_str(), loc_labels[1].as_str()];
            let loc_idx = usize::from(cfg.theme.ip_location);
            setting_row(
                ui,
                p,
                crate::t_str(MsgKey::SettingsLocationSource),
                Some(crate::t_str(MsgKey::SettingsThemeHint)),
                disabled,
                |ui| {
                    if let Some(next) = select_index(
                        ui,
                        loc_idx,
                        &loc_refs,
                        Sizing::Fixed(W_CTRL_SM),
                        false,
                        Some(crate::t_str(MsgKey::TipThemeLocationSource)),
                    ) {
                        let ip_on = next == 1;
                        if let Err(err) = crate::edit_config(|c| c.theme.ip_location = ip_on) {
                            state.toast(ToastKind::Error, err);
                        } else {
                            if ip_on {
                                let _ = crate::iplocate::request();
                            }
                            crate::refresh_status();
                        }
                    }
                },
            );
        } else {
            let mut light_time = cfg.theme.light_time.clone();
            let mut dark_time = cfg.theme.dark_time.clone();
            setting_row(
                ui,
                p,
                crate::t_str(MsgKey::ThemeFixedTimes),
                None,
                disabled,
                |ui| {
                    ui.row().items_center().gap(6.0).body(|ui| {
                        let c1 = time_hhmm_input(ui, &mut light_time, "07:00", None);
                        ui.text("/").text_color(p.text3);
                        let c2 = time_hhmm_input(ui, &mut dark_time, "19:00", None);
                        if c1 || c2 {
                            if light_time == dark_time {
                                state.toast(ToastKind::Error, t_pub(MsgKey::SettingsErrorSameTime));
                            } else if let Err(err) = crate::edit_config(|c| {
                                c.theme.light_time = light_time.clone();
                                c.theme.dark_time = dark_time.clone();
                            }) {
                                state.toast(ToastKind::Error, err);
                            } else {
                                crate::refresh_status();
                            }
                        }
                    });
                },
            );
        }

        row_divider(ui, p);
        let mut dark_bat = cfg.theme.dark_on_battery;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::MenuThemeBatteryDark),
            None,
            disabled,
            &mut dark_bat,
            Some(crate::t_str(MsgKey::TipBatteryTheme)),
        ) && let Err(err) = crate::edit_config(|c| c.theme.dark_on_battery = dark_bat)
        {
            state.toast(ToastKind::Error, err);
        }

        row_divider(ui, p);
        let mut skip_fs = cfg.theme.skip_fullscreen;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::MenuThemeSkipFullscreen),
            None,
            disabled,
            &mut skip_fs,
            None,
        ) && let Err(err) = crate::edit_config(|c| c.theme.skip_fullscreen = skip_fs)
        {
            state.toast(ToastKind::Error, err);
        }
    });
}

fn wallpaper_label(path: &str) -> String {
    if path.trim().is_empty() {
        return t_pub(MsgKey::SettingsAppearanceNone);
    }
    std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

fn cursor_label(scheme: &str) -> String {
    if scheme.trim().is_empty() {
        t_pub(MsgKey::SettingsAppearanceNone)
    } else {
        scheme.to_string()
    }
}

fn remove_wallpaper_from_library(state: &mut UiState, path: &str) {
    let (light_was, dark_was) = cfg_map(|c| {
        (
            c.theme.light_wallpaper.eq_ignore_ascii_case(path),
            c.theme.dark_wallpaper.eq_ignore_ascii_case(path),
        )
    });
    if let Err(err) = crate::edit_config(|c| {
        c.theme.wallpapers.retain(|p| !p.eq_ignore_ascii_case(path));
        if c.theme.light_wallpaper.eq_ignore_ascii_case(path) {
            c.theme.light_wallpaper.clear();
        }
        if c.theme.dark_wallpaper.eq_ignore_ascii_case(path) {
            c.theme.dark_wallpaper.clear();
        }
    }) {
        state.toast(ToastKind::Error, err);
    } else {
        state.toast_undo(
            t_args(MsgKey::ToastWallpaperRemoved, &[&wallpaper_label(path)]),
            UndoPayload::RestoreWallpaper {
                path: path.to_string(),
                light_was,
                dark_was,
            },
        );
    }
}

fn render_appearance(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    cfg: &candykit_core::schema::AppConfig,
) {
    if !state.cursor_schemes_loaded {
        state.cursor_schemes = crate::appearance::cursor_schemes();
        state.cursor_schemes_loaded = true;
    }

    let disabled = !cfg.theme.enabled;
    let light_wall_choices = build_wallpaper_choices(cfg, &cfg.theme.light_wallpaper);
    let dark_wall_choices = build_wallpaper_choices(cfg, &cfg.theme.dark_wallpaper);
    let cursor_choices = build_cursor_choices(&state.cursor_schemes);

    if disabled {
        let hc = crate::theme::contrast::active();
        let (bg, border, fg) = if hc {
            (p.l0, p.outline, p.text1)
        } else {
            (p.l2, p.divider, p.text2)
        };
        ui.row()
            .w_fill()
            .items_center()
            .bg(bg)
            .border(1.0, border)
            .rounded(R_ROW)
            .px(12.0)
            .py(8.0)
            .mb(10.0)
            .body(|ui| {
                ui.text(crate::t_str(MsgKey::ThemeAppearanceOffHint))
                    .w(Sizing::FILL)
                    .text_size(FS_SUB)
                    .text_color(fg);
            });
    }

    l1_card(ui, p, |ui| {
        // Light wallpaper (grouped dropdown: None + library --- Browse / Remove)
        let cur_lw = cfg.theme.light_wallpaper.clone();
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::ThemeLightWall),
            None,
            disabled,
            |ui| {
                if let Some(picked) = menu_select(
                    ui,
                    p,
                    &wallpaper_label(&cur_lw),
                    &cur_lw,
                    &light_wall_choices,
                    Sizing::Fixed(W_CTRL_LG),
                    disabled,
                    None,
                ) {
                    if picked == ACTION_BROWSE_WALL {
                        state.browse_wallpaper_dark = false;
                        open_wallpaper_dialog(ui, state);
                    } else if picked == ACTION_REMOVE_WALL {
                        remove_wallpaper_from_library(state, &cur_lw);
                    } else if let Err(err) =
                        crate::edit_config(|c| c.theme.light_wallpaper = picked.clone())
                    {
                        state.toast(ToastKind::Error, err);
                    } else {
                        let mut ch = AppearanceChanges::default();
                        ch.wallpaper[0] = true;
                        crate::theme::engine::apply_current_side(ch);
                    }
                }
            },
        );

        row_divider(ui, p);
        // Dark wallpaper
        let cur_dw = cfg.theme.dark_wallpaper.clone();
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::ThemeDarkWall),
            None,
            disabled,
            |ui| {
                if let Some(picked) = menu_select(
                    ui,
                    p,
                    &wallpaper_label(&cur_dw),
                    &cur_dw,
                    &dark_wall_choices,
                    Sizing::Fixed(W_CTRL_LG),
                    disabled,
                    None,
                ) {
                    if picked == ACTION_BROWSE_WALL {
                        state.browse_wallpaper_dark = true;
                        open_wallpaper_dialog(ui, state);
                    } else if picked == ACTION_REMOVE_WALL {
                        remove_wallpaper_from_library(state, &cur_dw);
                    } else if let Err(err) =
                        crate::edit_config(|c| c.theme.dark_wallpaper = picked.clone())
                    {
                        state.toast(ToastKind::Error, err);
                    } else {
                        let mut ch = AppearanceChanges::default();
                        ch.wallpaper[1] = true;
                        crate::theme::engine::apply_current_side(ch);
                    }
                }
            },
        );

        row_divider(ui, p);
        // Light cursor
        let cur_lc = cfg.theme.light_cursor_scheme.clone();
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::ThemeLightCursor),
            None,
            disabled,
            |ui| {
                if let Some(picked) = menu_select(
                    ui,
                    p,
                    &cursor_label(&cur_lc),
                    &cur_lc,
                    &cursor_choices,
                    Sizing::Fixed(W_CTRL_LG),
                    disabled,
                    None,
                ) {
                    if picked == ACTION_INSTALL_INF {
                        open_inf_dialog(ui, state);
                    } else if let Err(err) =
                        crate::edit_config(|c| c.theme.light_cursor_scheme = picked.clone())
                    {
                        state.toast(ToastKind::Error, err);
                    } else {
                        let mut ch = AppearanceChanges::default();
                        ch.cursor[0] = true;
                        crate::theme::engine::apply_current_side(ch);
                    }
                }
            },
        );

        row_divider(ui, p);
        // Dark cursor
        let cur_dc = cfg.theme.dark_cursor_scheme.clone();
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::ThemeDarkCursor),
            None,
            disabled,
            |ui| {
                if let Some(picked) = menu_select(
                    ui,
                    p,
                    &cursor_label(&cur_dc),
                    &cur_dc,
                    &cursor_choices,
                    Sizing::Fixed(W_CTRL_LG),
                    disabled,
                    None,
                ) {
                    if picked == ACTION_INSTALL_INF {
                        open_inf_dialog(ui, state);
                    } else if let Err(err) =
                        crate::edit_config(|c| c.theme.dark_cursor_scheme = picked.clone())
                    {
                        state.toast(ToastKind::Error, err);
                    } else {
                        let mut ch = AppearanceChanges::default();
                        ch.cursor[1] = true;
                        crate::theme::engine::apply_current_side(ch);
                    }
                }
            },
        );
    });

    // ---- Appearance Restore Card -------------------------------------------
    section_label(ui, p, crate::t_str(MsgKey::SectionAppearanceRestore));
    let restore_busy = crate::theme::engine::restore_running();
    l1_card(ui, p, |ui| {
        let has_snap = crate::appearance::has_restore_snapshot();
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::ThemeRestorePrevTitle),
            Some(&t_pub(if has_snap {
                MsgKey::ThemeRestorePrevSub
            } else {
                MsgKey::SettingsRestorePrevMissing
            })),
            false,
            |ui| {
                if ui
                    .button(t_pub(MsgKey::BtnRestore))
                    .small()
                    .disabled(restore_busy || !has_snap)
                    .focusable_when_disabled(true)
                    .tooltip(crate::t_str(MsgKey::TipThemeRestorePrev))
                    .clicked()
                    && crate::theme::engine::restore_appearance(false, 1)
                {
                    state.toast(ToastKind::Info, t_pub(MsgKey::SettingsRestoreStarted));
                }
            },
        );

        row_divider(ui, p);
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::ThemeRestoreDefTitle),
            Some(crate::t_str(MsgKey::ThemeRestoreDefSub)),
            false,
            |ui| {
                if ui
                    .button(t_pub(MsgKey::BtnReset))
                    .small()
                    .disabled(restore_busy)
                    .clicked()
                {
                    state.open_confirm(ConfirmModal::RestoreDefaultAppearance);
                }
            },
        );
    });
}

fn open_wallpaper_dialog(ui: &mut Ui<'_>, state: &mut UiState) {
    crate::ui::prepare_file_dialog(ui, state);
    let dlg = FileDialog::open_file()
        .title(t_pub(MsgKey::SettingsWallpaperBrowseTitle))
        .filter(
            t_pub(MsgKey::SettingsWallpaperFilter),
            &[
                "jpg", "jpeg", "png", "bmp", "gif", "tif", "tiff", "webp", "heic",
            ],
        );
    ui.show_file_dialog("browse_wallpaper", dlg);
}

fn open_inf_dialog(ui: &mut Ui<'_>, state: &mut UiState) {
    crate::ui::prepare_file_dialog(ui, state);
    let dlg = FileDialog::open_file()
        .title(t_pub(MsgKey::SettingsInfBrowseTitle))
        .filter(t_pub(MsgKey::SettingsInfFilter), &["inf"]);
    ui.show_file_dialog("install_cursor_inf", dlg);
}

fn build_wallpaper_choices(
    cfg: &candykit_core::schema::AppConfig,
    current: &str,
) -> Vec<MenuChoice<String>> {
    let mut opts = vec![MenuChoice::Option {
        value: String::new(),
        label: t_pub(MsgKey::SettingsAppearanceNone),
    }];
    let mut seen: Vec<String> = Vec::new();
    for path in cfg
        .theme
        .wallpapers
        .iter()
        .chain(std::iter::once(&cfg.theme.light_wallpaper))
        .chain(std::iter::once(&cfg.theme.dark_wallpaper))
    {
        let trimmed = path.trim();
        if trimmed.is_empty() || seen.iter().any(|s| s.eq_ignore_ascii_case(trimmed)) {
            continue;
        }
        seen.push(trimmed.to_string());
        opts.push(MenuChoice::Option {
            value: trimmed.to_string(),
            label: wallpaper_label(trimmed),
        });
    }
    opts.push(MenuChoice::Sep);
    opts.push(MenuChoice::Action {
        value: ACTION_BROWSE_WALL.to_string(),
        label: t_pub(MsgKey::ThemeBrowseWall),
        danger: false,
    });
    if !current.trim().is_empty() {
        opts.push(MenuChoice::Action {
            value: ACTION_REMOVE_WALL.to_string(),
            label: t_pub(MsgKey::SettingsWallRemoveRow),
            danger: true,
        });
    }
    opts
}

fn build_cursor_choices(schemes: &[String]) -> Vec<MenuChoice<String>> {
    let mut opts = vec![MenuChoice::Option {
        value: String::new(),
        label: t_pub(MsgKey::SettingsAppearanceNone),
    }];
    for scheme in schemes {
        opts.push(MenuChoice::Option {
            value: scheme.clone(),
            label: scheme.clone(),
        });
    }
    opts.push(MenuChoice::Sep);
    opts.push(MenuChoice::Action {
        value: ACTION_INSTALL_INF.to_string(),
        label: t_pub(MsgKey::ThemeInstallInf),
        danger: false,
    });
    opts
}

fn location_status_text(cfg: &candykit_core::schema::AppConfig) -> String {
    if cfg.theme.mode != candykit_core::schema::ThemeMode::Sunrise {
        return t_pub(MsgKey::SettingsThemeFixed);
    }
    let fallback = t_pub(crate::theme::engine::location(false).2);
    if !cfg.theme.ip_location {
        return t_args(MsgKey::SettingsLocationAutoStatus, &[&fallback]);
    }
    match crate::iplocate::status() {
        crate::iplocate::Status::Resolved(city) => {
            t_args(MsgKey::SettingsLocationIpResolved, &[&city])
        }
        crate::iplocate::Status::Querying => {
            t_args(MsgKey::SettingsLocationIpPending, &[&fallback])
        }
        crate::iplocate::Status::Failed => t_args(MsgKey::SettingsLocationIpFailed, &[&fallback]),
        crate::iplocate::Status::NotRequested => {
            t_args(MsgKey::SettingsLocationIpNotRequested, &[&fallback])
        }
    }
}
