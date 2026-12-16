//! Page 6: Screen HUD — split into Keyboard (Lock Key Notice + Keystroke HUD +
//! shared Appearance & General) and Mouse (Find My Mouse spotlight) sub-tabs,
//! each with a live preview stage.

use candykit_core::key_hud as core_kh;
use cpui::{Color, IconName, Sizing, Style, Ui};

use crate::key_hud::KeyChip;
use crate::ui::state::{HudPreviewFocus, HudSubTab, ToastKind, UiState};
use crate::ui::tokens::{
    CandyPalette, FS_CARD, FS_META, FS_SUB, HUD_BADGE_OFF_BG_DARK_RGB, HUD_BADGE_OFF_FG_DARK_RGB,
    HUD_BADGE_ON_BG_DARK_RGB, HUD_BADGE_ON_BG_LIGHT_RGB, HUD_BADGE_ON_FG_DARK_RGB,
    HUD_BADGE_ON_FG_LIGHT_RGB, HUD_CAPSULE_KEY_DARK_RGB, HUD_COUNT_BG_DARK_RGB,
    HUD_COUNT_BG_LIGHT_RGB, HUD_COUNT_FG_DARK_RGB, HUD_COUNT_FG_LIGHT_RGB, HUD_COUNT_RIM_DARK_RGB,
    HUD_COUNT_RIM_LIGHT_RGB, HUD_DOT_ON_DARK_RGB, HUD_MOD_MECH_HOUSING_DARK_RGB, HUD_RIM_DARK_RGB,
    LIGHT, R_CARD, R_CTRL, R_SM, W_CTRL_LG, W_CTRL_SM, decel,
};
use crate::ui::widgets::{
    ContainerDynExt, UiDynExt, chip_button, int_input_gated, l1_card, page_header, row_divider,
    section_label, segmented_theme, select_index, setting_row,
};
use crate::{cfg_map, t_pub};

const ANCHOR_LIST: [(&str, &str); 9] = [
    (core_kh::ANCHOR_TL, "hud_anchor_tl"),
    (core_kh::ANCHOR_TC, "hud_anchor_tc"),
    (core_kh::ANCHOR_TR, "hud_anchor_tr"),
    (core_kh::ANCHOR_ML, "hud_anchor_ml"),
    (core_kh::ANCHOR_MC, "hud_anchor_mc"),
    (core_kh::ANCHOR_MR, "hud_anchor_mr"),
    (core_kh::ANCHOR_BL, "hud_anchor_bl"),
    (core_kh::ANCHOR_BC, "hud_anchor_bc"),
    (core_kh::ANCHOR_BR, "hud_anchor_br"),
];

fn first_enabled_vk(cfg: &candykit_core::config::Config) -> Option<i32> {
    if cfg.lock_keys_caps_enabled {
        Some(crate::popups::VK_CAPITAL)
    } else if cfg.lock_keys_num_enabled {
        Some(crate::popups::VK_NUMLOCK)
    } else if cfg.lock_keys_scroll_enabled {
        Some(crate::popups::VK_SCROLL)
    } else {
        None
    }
}

fn vk_is_enabled(cfg: &candykit_core::config::Config, vk: i32) -> bool {
    match vk {
        crate::popups::VK_CAPITAL => cfg.lock_keys_caps_enabled,
        crate::popups::VK_NUMLOCK => cfg.lock_keys_num_enabled,
        crate::popups::VK_SCROLL => cfg.lock_keys_scroll_enabled,
        _ => false,
    }
}

fn vk_label(vk: i32) -> &'static str {
    match vk {
        crate::popups::VK_CAPITAL => "Caps Lock",
        crate::popups::VK_NUMLOCK => "Num Lock",
        _ => "Scroll Lock",
    }
}

fn anchor_label(anchor: &str) -> String {
    ANCHOR_LIST
        .iter()
        .find(|(k, _)| *k == anchor)
        .map(|(_, lk)| t_pub(lk))
        .unwrap_or_else(|| t_pub("hud_anchor_bc"))
}

fn resolve_focus(cfg: &candykit_core::config::Config, state: &UiState) -> Option<HudPreviewFocus> {
    let lock_ready = cfg.lock_keys_enabled && first_enabled_vk(cfg).is_some();
    let key_ready = cfg.key_hud_enabled;
    if !lock_ready && !key_ready {
        return None;
    }
    match state.hud_preview_focus {
        HudPreviewFocus::Lock if lock_ready => Some(HudPreviewFocus::Lock),
        HudPreviewFocus::Key if key_ready => Some(HudPreviewFocus::Key),
        _ if key_ready => Some(HudPreviewFocus::Key),
        _ => Some(HudPreviewFocus::Lock),
    }
}

fn fire_sample_key(cfg: &candykit_core::config::Config, keys: &[(&str, bool)]) {
    let chips: Vec<KeyChip> = keys
        .iter()
        .map(|(lbl, is_mod)| KeyChip {
            label: (*lbl).to_string(),
            is_mod: *is_mod,
        })
        .collect();
    crate::key_hud::push_and_show(chips, cfg);
}

pub fn render_header(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let cfg = cfg_map(Clone::clone);
    let can_test = match state.hud_tab {
        HudSubTab::Keyboard => resolve_focus(&cfg, state).is_some(),
        HudSubTab::Mouse => cfg.find_mouse_enabled,
    };
    ui.column().w_fill().gap(10.0).body(|ui| {
        page_header(ui, p, &t_pub("page_hud"), |ui| {
            let mut row = ui.row().items_center().gap(6.0);
            if !can_test {
                row = row.disabled(true);
            }
            row.body(|ui| {
                if ui
                    .button(t_pub("hud_test_desktop"))
                    .outline()
                    .small()
                    .icon(IconName::Play)
                    .clicked()
                {
                    match state.hud_tab {
                        HudSubTab::Mouse => crate::find_mouse::show_preview(),
                        HudSubTab::Keyboard => match resolve_focus(&cfg, state) {
                            Some(HudPreviewFocus::Lock) => {
                                state.hud_preview_on = !state.hud_preview_on;
                                crate::popups::show(state.hud_preview_vk, state.hud_preview_on);
                            }
                            Some(HudPreviewFocus::Key) => {
                                fire_sample_key(
                                    &cfg,
                                    &[("Ctrl", true), ("Alt", true), ("T", false)],
                                );
                            }
                            None => {}
                        },
                    }
                }
            });
        });

        let seg_th = segmented_theme(ui, p);
        ui.with_theme_body(seg_th, |ui| {
            if ui.segmented(&mut state.hud_tab).small().children(|g| {
                g.item(HudSubTab::Keyboard, t_pub("hud_tab_keyboard"));
                g.item(HudSubTab::Mouse, t_pub("hud_tab_mouse"));
            }) {
                state.reset_scroll = true;
            }
        });
    });
}

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let cfg = cfg_map(Clone::clone);
    match state.hud_tab {
        HudSubTab::Keyboard => render_keyboard_tab(ui, p, state, &cfg),
        HudSubTab::Mouse => render_mouse_tab(ui, p, state, &cfg),
    }
}

fn render_mouse_tab(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    cfg: &candykit_core::config::Config,
) {
    let fmm_disabled = !cfg.find_mouse_enabled;
    let stage_op = ui.animate_with(
        "fmm_stage_op",
        if cfg.find_mouse_enabled { 1.0 } else { 0.54 },
        decel(0.15, state.reduced_motion),
    );
    let mut stage = ui
        .column()
        .w_fill()
        .bg(p.l1)
        .border(1.0, p.outline)
        .rounded(R_CARD);
    if !p.dark {
        stage = stage.shadow(4.0, 1.0, p.shadow_card);
    }
    stage.body(|ui| {
        ui.row()
            .w_fill()
            .h(94.0)
            .px(16.0)
            .justify_center()
            .items_center()
            .opacity(stage_op)
            .body(|ui| {
                if cfg.find_mouse_enabled {
                    render_find_mouse_specimen(ui, p, cfg);
                } else {
                    render_off_pill(ui, p);
                }
            });
        ui.separator();
        let radius_px = match cfg.find_mouse_size.as_str() {
            "sm" => "84 px",
            "lg" => "156 px",
            _ => "116 px",
        };
        ui.row()
            .w_fill()
            .px(14.0)
            .py(8.0)
            .justify_between()
            .items_center()
            .gap(8.0)
            .body(|ui| {
                ui.text(t_pub("fmm_stage_hint"))
                    .text_size(FS_META)
                    .text_color(p.text3);
                ui.text(radius_px)
                    .text_size(FS_META)
                    .tabular_nums(true)
                    .text_color(p.text3);
            });
    });

    section_label(ui, p, &t_pub("fmm_section"));
    l1_card(ui, p, |ui| {
        let mut fmm_on = cfg.find_mouse_enabled;
        setting_row(
            ui,
            p,
            &t_pub("fmm_enable"),
            Some(&t_pub("fmm_enable_sub")),
            false,
            |ui| {
                if ui.switch(&mut fmm_on, "").changed() {
                    if let Err(err) = crate::edit_config(|c| c.find_mouse_enabled = fmm_on) {
                        state.toast(ToastKind::Error, err);
                    } else {
                        if !fmm_on {
                            crate::find_mouse::hide();
                        }
                        crate::request_update_refresh();
                    }
                }
            },
        );

        row_divider(ui, p);
        const TRIG_KEYS: [&str; 3] = ["ctrl", "shake", "both"];
        let trig_labels = [
            t_pub("fmm_trigger_ctrl"),
            t_pub("fmm_trigger_shake"),
            t_pub("fmm_trigger_both"),
        ];
        let trig_refs = [
            trig_labels[0].as_str(),
            trig_labels[1].as_str(),
            trig_labels[2].as_str(),
        ];
        let trig_idx = TRIG_KEYS
            .iter()
            .position(|k| *k == cfg.find_mouse_trigger)
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            &t_pub("fmm_trigger"),
            Some(&t_pub("fmm_trigger_sub")),
            fmm_disabled,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    trig_idx,
                    &trig_refs,
                    Sizing::Fixed(W_CTRL_LG),
                    false,
                    None,
                ) {
                    if let Err(err) = crate::edit_config(|c| {
                        c.find_mouse_trigger = TRIG_KEYS[next].to_string();
                    }) {
                        state.toast(ToastKind::Error, err);
                    } else {
                        crate::request_update_refresh();
                    }
                }
            },
        );

        row_divider(ui, p);
        setting_row(
            ui,
            p,
            &t_pub("fmm_size"),
            Some(&t_pub("fmm_size_sub")),
            fmm_disabled,
            |ui| {
                ui.row().gap(5.0).body(|ui| {
                    for (id, key, lk) in [
                        ("fmm_sz_sm", "sm", "hud_size_sm"),
                        ("fmm_sz_md", "md", "hud_size_md"),
                        ("fmm_sz_lg", "lg", "hud_size_lg"),
                    ] {
                        if chip_button(
                            ui,
                            id,
                            p,
                            &t_pub(lk),
                            cfg.find_mouse_size == key,
                            None,
                            false,
                            state.reduced_motion,
                        ) && let Err(err) =
                            crate::edit_config(|c| c.find_mouse_size = key.to_string())
                        {
                            state.toast(ToastKind::Error, err);
                        }
                    }
                });
            },
        );

        row_divider(ui, p);
        let mut skip_fs = cfg.find_mouse_skip_fullscreen;
        setting_row(
            ui,
            p,
            &t_pub("settings_notification_fullscreen"),
            Some(&t_pub("fmm_fullscreen_sub")),
            fmm_disabled,
            |ui| {
                if ui.switch(&mut skip_fs, "").changed()
                    && let Err(err) = crate::edit_config(|c| c.find_mouse_skip_fullscreen = skip_fs)
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );
    });
}

fn render_keyboard_tab(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    cfg: &candykit_core::config::Config,
) {
    let any_lock_key = first_enabled_vk(cfg);
    if !vk_is_enabled(cfg, state.hud_preview_vk)
        && let Some(vk) = any_lock_key
    {
        state.hud_preview_vk = vk;
    }
    let focus = resolve_focus(cfg, state);
    let lock_ready = cfg.lock_keys_enabled && any_lock_key.is_some();
    let key_ready = cfg.key_hud_enabled;
    let any_on = cfg.lock_keys_enabled || cfg.key_hud_enabled;
    let both_ready = lock_ready && key_ready;

    // ---- Single-Focus Compact Live Preview Stage ---------------------------
    let stage_op = ui.animate_with(
        "hud_stage_op",
        if focus.is_some() { 1.0 } else { 0.54 },
        decel(0.15, state.reduced_motion),
    );
    let mut stage = ui
        .column()
        .w_fill()
        .bg(p.l1)
        .border(1.0, p.outline)
        .rounded(R_CARD);
    if !p.dark {
        stage = stage.shadow(4.0, 1.0, p.shadow_card);
    }
    stage.body(|ui| {
        // Optically centered 100px specimen canvas (dim only the canvas so disabled
        // footer try-chips don't suffer 0.54 × 0.44 double-dimming).
        ui.row()
            .w_fill()
            .h(100.0)
            .px(16.0)
            .justify_center()
            .items_center()
            .opacity(stage_op)
            .body(|ui| match focus {
                None => render_off_pill(ui, p),
                Some(HudPreviewFocus::Lock) => render_lock_specimen(ui, p, state, cfg),
                Some(HudPreviewFocus::Key) => render_key_specimen(ui, p, cfg),
            });

        ui.separator();

        // Compact test strip + sliding preview switcher
        let caps_disabled =
            !(cfg.key_hud_enabled || (cfg.lock_keys_enabled && cfg.lock_keys_caps_enabled));
        ui.row()
            .w_fill()
            .px(14.0)
            .py(8.0)
            .justify_between()
            .items_center()
            .gap(8.0)
            .body(|ui| {
                ui.row().items_center().gap(5.0).body(|ui| {
                    ui.text(t_pub("hud_test_prefix"))
                        .text_size(FS_META)
                        .text_color(p.text3);
                    if chip_button(
                        ui,
                        "hud_try_caps",
                        p,
                        "Caps Lock",
                        false,
                        None,
                        caps_disabled,
                        state.reduced_motion,
                    ) {
                        if cfg.lock_keys_enabled && cfg.lock_keys_caps_enabled {
                            state.hud_preview_vk = crate::popups::VK_CAPITAL;
                            state.hud_preview_on = !state.hud_preview_on;
                            state.hud_preview_focus = HudPreviewFocus::Lock;
                            crate::popups::show(state.hud_preview_vk, state.hud_preview_on);
                        } else if cfg.key_hud_enabled {
                            state.hud_preview_focus = HudPreviewFocus::Key;
                            fire_sample_key(cfg, &[("Caps Lock", false)]);
                        }
                    }
                    if chip_button(
                        ui,
                        "hud_try_ctrlc",
                        p,
                        "Ctrl + C",
                        false,
                        None,
                        !cfg.key_hud_enabled,
                        state.reduced_motion,
                    ) {
                        state.hud_preview_focus = HudPreviewFocus::Key;
                        fire_sample_key(cfg, &[("Ctrl", true), ("C", false)]);
                    }
                    if chip_button(
                        ui,
                        "hud_try_wins",
                        p,
                        "Win + Shift + S",
                        false,
                        None,
                        !cfg.key_hud_enabled,
                        state.reduced_motion,
                    ) {
                        state.hud_preview_focus = HudPreviewFocus::Key;
                        let win_lbl =
                            core_kh::modifier_label(core_kh::MOD_BIT_WIN, cfg.key_hud_icon_symbols);
                        let sh_lbl = core_kh::modifier_label(
                            core_kh::MOD_BIT_SHIFT,
                            cfg.key_hud_icon_symbols,
                        );
                        fire_sample_key(cfg, &[(win_lbl, true), (sh_lbl, true), ("S", false)]);
                    }
                });

                if both_ready {
                    let seg_th = segmented_theme(ui, p);
                    ui.with_theme_body(seg_th, |ui| {
                        let _ = ui
                            .segmented(&mut state.hud_preview_focus)
                            .small()
                            .children(|g| {
                                g.item(HudPreviewFocus::Lock, t_pub("hud_preview_tab_lock"));
                                g.item(HudPreviewFocus::Key, t_pub("hud_preview_tab_key"));
                            });
                    });
                } else if focus.is_some() {
                    ui.text(anchor_label(&cfg.hud_anchor))
                        .text_size(FS_META)
                        .text_color(p.text3);
                }
            });
    });

    // ---- Card 1: Lock Key Notice (2 crisp rows) ----------------------------
    section_label(ui, p, &t_pub("hud_section_lock"));
    let lock_disabled = !cfg.lock_keys_enabled;
    l1_card(ui, p, |ui| {
        let mut lock_on = cfg.lock_keys_enabled;
        setting_row(
            ui,
            p,
            &t_pub("hud_lock_enable"),
            Some(&t_pub("hud_lock_enable_sub")),
            false,
            |ui| {
                if ui.switch(&mut lock_on, "").changed() {
                    if let Err(err) = crate::edit_config(|c| c.lock_keys_enabled = lock_on) {
                        state.toast(ToastKind::Error, err);
                    } else {
                        if lock_on {
                            state.hud_preview_focus = HudPreviewFocus::Lock;
                        }
                        crate::request_update_refresh();
                    }
                }
            },
        );

        row_divider(ui, p);
        setting_row(
            ui,
            p,
            &t_pub("hud_keys_label"),
            Some(&t_pub("hud_lock_keys_sub")),
            lock_disabled,
            |ui| {
                ui.row().gap(5.0).body(|ui| {
                    for (id, label, vk, active) in [
                        (
                            "lock_caps",
                            "Caps Lock",
                            crate::popups::VK_CAPITAL,
                            cfg.lock_keys_caps_enabled,
                        ),
                        (
                            "lock_num",
                            "Num Lock",
                            crate::popups::VK_NUMLOCK,
                            cfg.lock_keys_num_enabled,
                        ),
                        (
                            "lock_scroll",
                            "Scroll Lock",
                            crate::popups::VK_SCROLL,
                            cfg.lock_keys_scroll_enabled,
                        ),
                    ] {
                        if chip_button(ui, id, p, label, active, None, false, state.reduced_motion)
                        {
                            let next = !active;
                            let res = crate::edit_config(|c| match vk {
                                crate::popups::VK_CAPITAL => c.lock_keys_caps_enabled = next,
                                crate::popups::VK_NUMLOCK => c.lock_keys_num_enabled = next,
                                _ => c.lock_keys_scroll_enabled = next,
                            });
                            if let Err(err) = res {
                                state.toast(ToastKind::Error, err);
                            } else if next {
                                state.hud_preview_vk = vk;
                                state.hud_preview_on = true;
                                state.hud_preview_focus = HudPreviewFocus::Lock;
                            }
                        }
                    }
                });
            },
        );
    });

    // ---- Card 2: Keystroke HUD (Toggle → Trigger → Content → Timing → Privacy → Hotkey)
    section_label(ui, p, &t_pub("hud_section_key"));
    let key_disabled = !cfg.key_hud_enabled;
    l1_card(ui, p, |ui| {
        let mut kh_on = cfg.key_hud_enabled;
        setting_row(
            ui,
            p,
            &t_pub("hud_key_enable"),
            Some(&t_pub("hud_key_enable_sub")),
            false,
            |ui| {
                if ui.switch(&mut kh_on, "").changed() {
                    if let Err(err) = crate::edit_config(|c| c.key_hud_enabled = kh_on) {
                        state.toast(ToastKind::Error, err);
                    } else {
                        if kh_on {
                            state.hud_preview_focus = HudPreviewFocus::Key;
                        }
                        crate::request_update_refresh();
                    }
                }
            },
        );

        row_divider(ui, p);
        const FILTER_KEYS: [&str; 2] = [core_kh::FILTER_HOTKEY, core_kh::FILTER_ALL];
        let filter_labels = [t_pub("hud_key_filter_hotkey"), t_pub("hud_key_filter_all")];
        let filter_refs = [filter_labels[0].as_str(), filter_labels[1].as_str()];
        let filter_idx = FILTER_KEYS
            .iter()
            .position(|k| *k == cfg.key_hud_filter)
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            &t_pub("hud_key_filter"),
            Some(&t_pub("hud_key_filter_sub")),
            key_disabled,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    filter_idx,
                    &filter_refs,
                    Sizing::Fixed(W_CTRL_SM),
                    false,
                    None,
                ) && let Err(err) =
                    crate::edit_config(|c| c.key_hud_filter = FILTER_KEYS[next].to_string())
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        row_divider(ui, p);
        setting_row(
            ui,
            p,
            &t_pub("hud_key_content"),
            Some(&t_pub("hud_key_content_sub")),
            key_disabled,
            |ui| {
                ui.row().gap(5.0).body(|ui| {
                    if chip_button(
                        ui,
                        "kh_mod_accent",
                        p,
                        &t_pub("hud_chip_mod_accent"),
                        cfg.key_hud_mod_accent,
                        None,
                        false,
                        state.reduced_motion,
                    ) {
                        let next = !cfg.key_hud_mod_accent;
                        if let Err(err) = crate::edit_config(|c| c.key_hud_mod_accent = next) {
                            state.toast(ToastKind::Error, err);
                        } else {
                            state.hud_preview_focus = HudPreviewFocus::Key;
                        }
                    }
                    if chip_button(
                        ui,
                        "kh_icon_sym",
                        p,
                        &t_pub("hud_chip_icon_sym"),
                        cfg.key_hud_icon_symbols,
                        None,
                        false,
                        state.reduced_motion,
                    ) {
                        let next = !cfg.key_hud_icon_symbols;
                        if let Err(err) = crate::edit_config(|c| c.key_hud_icon_symbols = next) {
                            state.toast(ToastKind::Error, err);
                        } else {
                            state.hud_preview_focus = HudPreviewFocus::Key;
                        }
                    }
                    if chip_button(
                        ui,
                        "kh_mouse_combo",
                        p,
                        &t_pub("hud_chip_mouse"),
                        cfg.key_hud_mouse_combo,
                        None,
                        false,
                        state.reduced_motion,
                    ) {
                        let next = !cfg.key_hud_mouse_combo;
                        if let Err(err) = crate::edit_config(|c| c.key_hud_mouse_combo = next) {
                            state.toast(ToastKind::Error, err);
                        } else {
                            crate::request_update_refresh();
                        }
                    }
                });
            },
        );

        row_divider(ui, p);
        let mut max_hist = cfg.key_hud_max_history;
        setting_row(
            ui,
            p,
            &t_pub("hud_key_history"),
            Some(&t_pub("hud_key_history_sub")),
            key_disabled,
            |ui| {
                if int_input_gated(
                    ui,
                    "kh_max_hist",
                    &mut max_hist,
                    core_kh::MAX_HISTORY_MIN,
                    core_kh::MAX_HISTORY_MAX,
                    None,
                    key_disabled,
                ) && let Err(err) = crate::edit_config(|c| c.key_hud_max_history = max_hist)
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        row_divider(ui, p);
        const DUR_PRESETS: [(i32, &str); 4] = [
            (800, "0.8s"),
            (1600, "1.6s"),
            (2500, "2.5s"),
            (4000, "4.0s"),
        ];
        let mut dur_preset = DUR_PRESETS
            .iter()
            .min_by_key(|(ms, _)| ms.abs_diff(cfg.key_hud_duration_ms))
            .map_or(1600, |(ms, _)| *ms);
        setting_row(
            ui,
            p,
            &t_pub("hud_key_duration"),
            Some(&t_pub("hud_key_duration_sub")),
            key_disabled,
            |ui| {
                let seg_th = segmented_theme(ui, p);
                ui.with_theme_body(seg_th, |ui| {
                    if ui.segmented(&mut dur_preset).small().children(|g| {
                        for (ms, lbl) in DUR_PRESETS {
                            g.item(ms, lbl);
                        }
                    }) && !key_disabled
                        && let Err(err) = crate::edit_config(|c| c.key_hud_duration_ms = dur_preset)
                    {
                        state.toast(ToastKind::Error, err);
                    }
                });
            },
        );

        row_divider(ui, p);
        let mut pwd_safe = cfg.key_hud_password_safe;
        setting_row(
            ui,
            p,
            &t_pub("hud_key_password"),
            Some(&t_pub("hud_key_password_sub")),
            key_disabled,
            |ui| {
                if ui.switch(&mut pwd_safe, "").changed()
                    && let Err(err) = crate::edit_config(|c| c.key_hud_password_safe = pwd_safe)
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        // Last row: Global toggle hotkey — always configurable even while KeyHUD is off!
        row_divider(ui, p);
        let none_lbl = t_pub("hud_hotkey_none");
        let hk_labels = [
            none_lbl.as_str(),
            core_kh::HOTKEY_PRESETS[1],
            core_kh::HOTKEY_PRESETS[2],
            core_kh::HOTKEY_PRESETS[3],
        ];
        let hk_idx = core_kh::HOTKEY_PRESETS
            .iter()
            .position(|k| *k == cfg.key_hud_hotkey)
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            &t_pub("hud_key_hotkey"),
            Some(&t_pub("hud_key_hotkey_sub")),
            false,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    hk_idx,
                    &hk_labels,
                    Sizing::Fixed(W_CTRL_SM),
                    false,
                    None,
                ) {
                    if let Err(err) = crate::edit_config(|c| {
                        c.key_hud_hotkey = core_kh::HOTKEY_PRESETS[next].to_string();
                    }) {
                        state.toast(ToastKind::Error, err);
                    } else {
                        crate::request_update_refresh();
                    }
                }
            },
        );
    });

    // ---- Card 3: Shared Appearance & General -------------------------------
    section_label(ui, p, &t_pub("hud_section_common"));
    let common_disabled = !cfg.lock_keys_enabled && !cfg.key_hud_enabled;
    l1_card(ui, p, |ui| {
        // Style
        const STYLE_KEYS: [&str; 4] = [
            core_kh::STYLE_CAPSULE,
            core_kh::STYLE_ELEVATED,
            core_kh::STYLE_FLAT,
            core_kh::STYLE_MECHANICAL,
        ];
        let style_labels = [
            t_pub("hud_style_capsule"),
            t_pub("hud_style_elevated"),
            t_pub("hud_style_flat"),
            t_pub("hud_style_mechanical"),
        ];
        let style_refs = [
            style_labels[0].as_str(),
            style_labels[1].as_str(),
            style_labels[2].as_str(),
            style_labels[3].as_str(),
        ];
        let style_idx = STYLE_KEYS
            .iter()
            .position(|k| *k == cfg.hud_style)
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            &t_pub("hud_style"),
            Some(&t_pub("hud_style_sub")),
            common_disabled,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    style_idx,
                    &style_refs,
                    Sizing::Fixed(W_CTRL_LG),
                    false,
                    None,
                ) && let Err(err) =
                    crate::edit_config(|c| c.hud_style = STYLE_KEYS[next].to_string())
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        // Animation
        row_divider(ui, p);
        const ANIM_KEYS: [&str; 3] = [core_kh::ANIM_SLIDE, core_kh::ANIM_POP, core_kh::ANIM_FADE];
        let anim_labels = [
            t_pub("hud_anim_slide"),
            t_pub("hud_anim_pop"),
            t_pub("hud_anim_fade"),
        ];
        let anim_refs = [
            anim_labels[0].as_str(),
            anim_labels[1].as_str(),
            anim_labels[2].as_str(),
        ];
        let anim_idx = ANIM_KEYS
            .iter()
            .position(|k| *k == cfg.hud_animation)
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            &t_pub("hud_anim"),
            Some(&t_pub("hud_anim_sub")),
            common_disabled,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    anim_idx,
                    &anim_refs,
                    Sizing::Fixed(W_CTRL_LG),
                    false,
                    None,
                ) && let Err(err) =
                    crate::edit_config(|c| c.hud_animation = ANIM_KEYS[next].to_string())
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        // Size
        row_divider(ui, p);
        setting_row(
            ui,
            p,
            &t_pub("hud_size"),
            Some(&t_pub("hud_size_sub")),
            common_disabled,
            |ui| {
                ui.row().gap(5.0).body(|ui| {
                    for (id, key, lk) in [
                        ("hud_sz_sm", core_kh::SIZE_SM, "hud_size_sm"),
                        ("hud_sz_md", core_kh::SIZE_MD, "hud_size_md"),
                        ("hud_sz_lg", core_kh::SIZE_LG, "hud_size_lg"),
                    ] {
                        if chip_button(
                            ui,
                            id,
                            p,
                            &t_pub(lk),
                            cfg.hud_size == key,
                            None,
                            false,
                            state.reduced_motion,
                        ) && let Err(err) = crate::edit_config(|c| c.hud_size = key.to_string())
                        {
                            state.toast(ToastKind::Error, err);
                        }
                    }
                });
            },
        );

        // 9-grid Screen Anchor
        row_divider(ui, p);
        setting_row(
            ui,
            p,
            &t_pub("hud_anchor"),
            Some(&t_pub("hud_anchor_sub")),
            common_disabled,
            |ui| {
                ui.row().items_center().gap(10.0).body(|ui| {
                    ui.text(anchor_label(&cfg.hud_anchor))
                        .text_size(FS_SUB)
                        .text_color(p.text2);
                    ui.grid_cols(3)
                        .gap(4.0)
                        .p(4.0)
                        .rounded(R_CTRL)
                        .bg(p.l0)
                        .border(1.0, p.outline)
                        .body(|ui| {
                            let hc = crate::theme::contrast::active();
                            for (code, lk) in ANCHOR_LIST {
                                let active = cfg.hud_anchor == code;
                                let bg = if active { p.primary_container } else { p.l0 };
                                let dot = if active { p.primary } else { p.text3 };
                                let mut cell = ui
                                    .row()
                                    .w(22.0)
                                    .h(22.0)
                                    .rounded(5.0)
                                    .bg(bg)
                                    .items_center()
                                    .justify_center()
                                    .hover(move |s| {
                                        s.bg(if active {
                                            p.primary_container
                                        } else {
                                            p.row_hover
                                        })
                                    });
                                if hc && active {
                                    cell = cell.border(1.0, p.primary);
                                }
                                let resp = cell.body_with_response(|ui| {
                                    ui.container(
                                        Style::default().w(7.0).h(7.0).rounded(99.0).bg(dot),
                                    );
                                });
                                ui.tooltip_with(&resp, t_pub(lk));
                                if resp.clicked()
                                    && let Err(err) =
                                        crate::edit_config(|c| c.hud_anchor = code.to_string())
                                {
                                    state.toast(ToastKind::Error, err);
                                }
                            }
                        });
                });
            },
        );

        // Multi-monitor
        row_divider(ui, p);
        const MON_KEYS: [&str; 3] = [
            core_kh::MONITOR_ACTIVE,
            core_kh::MONITOR_CURSOR,
            core_kh::MONITOR_PRIMARY,
        ];
        let mon_labels = [
            t_pub("hud_monitor_active"),
            t_pub("hud_monitor_cursor"),
            t_pub("hud_monitor_primary"),
        ];
        let mon_refs = [
            mon_labels[0].as_str(),
            mon_labels[1].as_str(),
            mon_labels[2].as_str(),
        ];
        let mon_idx = MON_KEYS
            .iter()
            .position(|k| *k == cfg.hud_monitor)
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            &t_pub("hud_monitor"),
            Some(&t_pub("hud_monitor_sub")),
            common_disabled,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    mon_idx,
                    &mon_refs,
                    Sizing::Fixed(W_CTRL_LG),
                    false,
                    None,
                ) && let Err(err) =
                    crate::edit_config(|c| c.hud_monitor = MON_KEYS[next].to_string())
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        // Unified Fullscreen Hide (applies to Lock Keys, Keystroke HUD, and Find My Mouse)
        row_divider(ui, p);
        let mut skip_fs = cfg.lock_keys_skip_fullscreen;
        setting_row(
            ui,
            p,
            &t_pub("settings_notification_fullscreen"),
            Some(&t_pub("hud_fullscreen_common_sub")),
            !any_on,
            |ui| {
                if ui.switch(&mut skip_fs, "").changed()
                    && let Err(err) = crate::edit_config(|c| c.lock_keys_skip_fullscreen = skip_fs)
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );
    });
}

fn render_off_pill(ui: &mut Ui<'_>, p: &CandyPalette) {
    ui.row()
        .h(34.0)
        .px(14.0)
        .rounded(99.0)
        .bg(p.l3)
        .border(1.0, p.outline)
        .items_center()
        .body(|ui| {
            ui.text(t_pub("hud_preview_off"))
                .text_size(FS_SUB)
                .font_medium()
                .text_color(p.text3);
        });
}

fn render_lock_specimen(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &UiState,
    cfg: &candykit_core::config::Config,
) {
    let hc = crate::theme::contrast::active();
    let t = state.theme_t.clamp(0.0, 1.0);
    let is_elev = cfg.hud_style == core_kh::STYLE_ELEVATED;
    let is_flat = cfg.hud_style == core_kh::STYLE_FLAT;
    let is_mech = cfg.hud_style == core_kh::STYLE_MECHANICAL;
    let rim = if hc {
        p.outline
    } else if is_flat {
        p.outline_hover
    } else {
        LIGHT.outline.mix(Color::hex(HUD_RIM_DARK_RGB), t)
    };
    let radius: f32 = match cfg.hud_style.as_str() {
        core_kh::STYLE_ELEVATED => 8.0,
        core_kh::STYLE_FLAT => R_SM,
        core_kh::STYLE_MECHANICAL => 9.0,
        _ => 99.0,
    };
    let h: f32 = match cfg.hud_size.as_str() {
        core_kh::SIZE_SM => 32.0,
        core_kh::SIZE_LG => 42.0,
        _ => 38.0,
    };
    let dot_color = if state.hud_preview_on {
        if hc {
            p.primary
        } else {
            LIGHT.success.mix(Color::hex(HUD_DOT_ON_DARK_RGB), t)
        }
    } else {
        p.text3
    };
    let badge_lbl = t_pub(if state.hud_preview_on {
        "lock_keys_on"
    } else {
        "lock_keys_off"
    });
    let (badge_bg, badge_fg) = if state.hud_preview_on {
        if hc {
            (p.primary, p.on_primary)
        } else {
            (
                Color::hex(HUD_BADGE_ON_BG_LIGHT_RGB).mix(Color::hex(HUD_BADGE_ON_BG_DARK_RGB), t),
                Color::hex(HUD_BADGE_ON_FG_LIGHT_RGB).mix(Color::hex(HUD_BADGE_ON_FG_DARK_RGB), t),
            )
        }
    } else if hc {
        (p.l2, p.text2)
    } else {
        (
            LIGHT.l2.mix(Color::hex(HUD_BADGE_OFF_BG_DARK_RGB), t),
            LIGHT.text2.mix(Color::hex(HUD_BADGE_OFF_FG_DARK_RGB), t),
        )
    };

    let render_lock_inner = |ui: &mut Ui<'_>| {
        ui.row().items_center().gap(8.0).body(|ui| {
            ui.container(Style::default().w(8.0).h(8.0).rounded(4.0).bg(dot_color));
            ui.text(vk_label(state.hud_preview_vk))
                .text_size(FS_CARD)
                .font_semibold()
                .text_color(p.text1);
        });
        ui.row()
            .h(22.0)
            .px(8.0)
            .rounded(if cfg.hud_style == core_kh::STYLE_CAPSULE {
                99.0
            } else {
                5.0
            })
            .bg(badge_bg)
            .items_center()
            .justify_center()
            .body(|ui| {
                ui.text(&badge_lbl)
                    .text_size(if badge_lbl.is_ascii() {
                        FS_SUB
                    } else {
                        FS_META
                    })
                    .text_color(badge_fg);
            });
    };

    if is_mech {
        let housing = Color::hex(0xD3DDEB).mix(Color::hex(0x1B202B), t);
        let mut outer = ui
            .row()
            .bg(housing)
            .border(1.0, rim)
            .rounded(radius)
            .px(3.0)
            .pt(2.0)
            .pb(4.0)
            .items_center();
        if !p.dark && !hc {
            outer = outer.shadow(8.0, 2.0, p.shadow_l3);
        }
        outer.body(|ui| {
            ui.row()
                .h((h - 6.0).max(26.0))
                .bg(p.l3)
                .rounded(5.5)
                .pl(12.0)
                .pr(7.0)
                .items_center()
                .gap(12.0)
                .body(render_lock_inner);
        });
    } else if is_elev {
        let skirt = Color::hex(0xCED8E6).mix(Color::hex(0x12151C), t);
        let mut outer = ui
            .row()
            .bg(skirt)
            .border(1.0, rim)
            .rounded(radius)
            .pb(3.0)
            .items_center();
        if !p.dark && !hc {
            outer = outer.shadow(8.0, 3.0, p.shadow_l3);
        }
        outer.body(|ui| {
            ui.row()
                .h((h - 3.0).max(28.0))
                .bg(p.l3)
                .rounded(radius - 1.0)
                .pl(14.0)
                .pr(8.0)
                .items_center()
                .gap(12.0)
                .body(render_lock_inner);
        });
    } else {
        let mut pill = ui
            .row()
            .h(h)
            .bg(p.l3)
            .border(if hc || is_flat { 1.5 } else { 1.0 }, rim)
            .rounded(radius)
            .pl(14.0)
            .pr(8.0)
            .items_center()
            .gap(12.0);
        if !p.dark && !hc && !is_flat {
            pill = pill.shadow(8.0, 2.0, p.shadow_l3);
        }
        pill.body(render_lock_inner);
    }
}

fn render_key_specimen(ui: &mut Ui<'_>, p: &CandyPalette, cfg: &candykit_core::config::Config) {
    let shift_lbl = core_kh::modifier_label(core_kh::MOD_BIT_SHIFT, cfg.key_hud_icon_symbols);
    let rows: [&[(&str, bool)]; 2] = [
        &[("Ctrl", true), (shift_lbl, true), ("P", false)],
        &[("Ctrl", true), ("S", false)],
    ];
    let count = (cfg.key_hud_max_history as usize).clamp(1, 2);
    let is_capsule = cfg.hud_style == core_kh::STYLE_CAPSULE;
    let is_elev = cfg.hud_style == core_kh::STYLE_ELEVATED;
    let is_flat = cfg.hud_style == core_kh::STYLE_FLAT;
    let is_mech = cfg.hud_style == core_kh::STYLE_MECHANICAL;
    let chip_h: f32 = match cfg.hud_size.as_str() {
        core_kh::SIZE_SM => 22.0,
        core_kh::SIZE_LG => 30.0,
        _ => 26.0,
    };
    let chip_r: f32 = if is_flat {
        R_SM
    } else if is_mech {
        8.0
    } else {
        7.0
    };

    let hc = crate::theme::contrast::active();
    let hud_rim = if hc {
        p.outline
    } else if p.dark {
        Color::hex(HUD_RIM_DARK_RGB)
    } else {
        p.outline
    };

    ui.column().items_center().gap(6.0).body(|ui| {
        for sample in rows.iter().take(count) {
            let mut wrap = ui.row().items_center().gap(5.0);
            if is_capsule {
                wrap = wrap
                    .px(10.0)
                    .py(5.0)
                    .rounded(99.0)
                    .bg(p.l3)
                    .border(1.0, hud_rim);
                if !p.dark {
                    wrap = wrap.shadow(6.0, 2.0, p.shadow_l3);
                }
            }
            wrap.body(|ui| {
                for (idx, (lbl, is_mod)) in sample.iter().enumerate() {
                    if idx > 0 {
                        ui.text("+").text_size(FS_META).text_color(p.text3);
                    }
                    let (bg, fg, border) = if *is_mod && cfg.key_hud_mod_accent {
                        if hc || is_elev {
                            (p.primary, p.on_primary, p.primary)
                        } else if p.dark {
                            (
                                Color::hex(HUD_COUNT_BG_DARK_RGB),
                                Color::hex(HUD_COUNT_FG_DARK_RGB),
                                if is_flat {
                                    p.primary
                                } else {
                                    Color::hex(HUD_COUNT_RIM_DARK_RGB)
                                },
                            )
                        } else {
                            (
                                Color::hex(HUD_COUNT_BG_LIGHT_RGB),
                                Color::hex(HUD_COUNT_FG_LIGHT_RGB),
                                if is_flat {
                                    p.primary
                                } else {
                                    Color::hex(HUD_COUNT_RIM_LIGHT_RGB)
                                },
                            )
                        }
                    } else {
                        let key_bg = if is_capsule {
                            if !hc && p.dark {
                                Color::hex(HUD_CAPSULE_KEY_DARK_RGB)
                            } else {
                                p.l2
                            }
                        } else {
                            p.l3
                        };
                        (
                            key_bg,
                            p.text1,
                            if is_flat { p.outline_hover } else { hud_rim },
                        )
                    };

                    if is_mech {
                        let housing = if hc {
                            p.l2
                        } else if *is_mod && cfg.key_hud_mod_accent {
                            Color::hex(if p.dark {
                                HUD_MOD_MECH_HOUSING_DARK_RGB
                            } else {
                                0xB5CCF7
                            })
                        } else {
                            Color::hex(if p.dark { 0x1B202B } else { 0xD3DDEB })
                        };
                        let mut outer = ui
                            .row()
                            .bg(housing)
                            .border(1.0, border)
                            .rounded(chip_r)
                            .px(2.5)
                            .pt(1.5)
                            .pb(3.5)
                            .items_center();
                        if !p.dark {
                            outer = outer.shadow(4.0, 2.0, p.shadow_l3);
                        }
                        outer.body(|ui| {
                            ui.row()
                                .h((chip_h - 5.0).max(18.0))
                                .px(7.5)
                                .rounded(5.0)
                                .bg(bg)
                                .items_center()
                                .justify_center()
                                .body(|ui| {
                                    ui.text(*lbl)
                                        .text_size(FS_SUB)
                                        .font_semibold()
                                        .text_color(fg);
                                });
                        });
                    } else if is_elev {
                        let skirt = if hc {
                            p.l2
                        } else if *is_mod && cfg.key_hud_mod_accent {
                            Color::hex(if p.dark { 0x3E6CE0 } else { 0x183D9E })
                        } else {
                            Color::hex(if p.dark { 0x12151C } else { 0xCED8E6 })
                        };
                        let mut outer = ui
                            .row()
                            .bg(skirt)
                            .border(1.0, border)
                            .rounded(chip_r)
                            .pb(3.0)
                            .items_center();
                        if !p.dark {
                            outer = outer.shadow(4.0, 2.5, p.shadow_l3);
                        }
                        outer.body(|ui| {
                            ui.row()
                                .h((chip_h - 3.0).max(19.0))
                                .px(9.0)
                                .rounded(chip_r - 1.0)
                                .bg(bg)
                                .items_center()
                                .justify_center()
                                .body(|ui| {
                                    ui.text(*lbl)
                                        .text_size(FS_SUB)
                                        .font_semibold()
                                        .text_color(fg);
                                });
                        });
                    } else {
                        let mut cap = ui
                            .row()
                            .h(chip_h)
                            .px(9.0)
                            .rounded(chip_r)
                            .bg(bg)
                            .items_center()
                            .justify_center();
                        if !is_capsule {
                            cap = cap.border(if is_flat { 1.5 } else { 1.0 }, border);
                        }
                        cap.body(|ui| {
                            ui.text(*lbl)
                                .text_size(FS_SUB)
                                .font_semibold()
                                .text_color(fg);
                        });
                    }
                }
            });
        }
    });
}

fn render_find_mouse_specimen(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    cfg: &candykit_core::config::Config,
) {
    let ring_d = match cfg.find_mouse_size.as_str() {
        "sm" => 42.0,
        "lg" => 62.0,
        _ => 52.0,
    };
    let trig_txt = match cfg.find_mouse_trigger.as_str() {
        "shake" => t_pub("fmm_trigger_shake"),
        "both" => t_pub("fmm_trigger_both"),
        _ => t_pub("fmm_trigger_ctrl"),
    };
    let hc = crate::theme::contrast::active();
    let stage_bg = if hc { p.l0 } else { Color::hex(0x111318) };
    let disc_bg = if hc { p.l2 } else { Color::hex(0x2A2F3A) };
    let dot_bg = if hc { p.text1 } else { Color::hex(0xFFFFFF) };
    let title_fg = if hc { p.text1 } else { Color::hex(0xF1F5F9) };
    let sub_fg = if hc { p.text2 } else { Color::hex(0x94A3B8) };
    ui.row()
        .w(240.0)
        .h(74.0)
        .rounded(12.0)
        .bg(stage_bg)
        .border(1.0, p.outline)
        .items_center()
        .justify_center()
        .gap(14.0)
        .body(|ui| {
            // Miniature optical spotlight cutout (soft disc; crisp 1.5px highlight ring in High Contrast)
            let mut disc = ui
                .row()
                .w(ring_d)
                .h(ring_d)
                .rounded(99.0)
                .bg(disc_bg)
                .items_center()
                .justify_center();
            if hc {
                disc = disc.border(1.5, p.primary);
            }
            disc.body(|ui| {
                ui.container(Style::default().w(7.0).h(7.0).rounded(99.0).bg(dot_bg));
            });
            ui.column().gap(2.0).body(|ui| {
                ui.text(t_pub("fmm_section"))
                    .text_size(FS_SUB)
                    .font_semibold()
                    .text_color(title_fg);
                ui.text(trig_txt).text_size(FS_META).text_color(sub_fg);
            });
        });
}
