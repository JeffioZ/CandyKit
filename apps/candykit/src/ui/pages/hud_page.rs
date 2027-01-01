//! Page 6: Screen HUD — split into Keyboard (Lock Key Notice + Keystroke HUD +
//! shared Appearance & General) and Mouse (Find My Mouse spotlight) sub-tabs,
//! each with a live preview stage.

use candykit_core::i18n::MsgKey;
use candykit_core::key_hud as core_kh;
use cpui::{Color, IconName, Sizing, Style, Ui};

use crate::key_hud::KeyChip;
use crate::t_pub;
use crate::ui::state::{HudPreviewFocus, HudSubTab, ToastKind, UiState};
use crate::ui::tokens::{
    CandyPalette, FS_CARD, FS_META, FS_SUB, HUD_BADGE_OFF_BG_DARK_RGB, HUD_BADGE_OFF_FG_DARK_RGB,
    HUD_BADGE_ON_BG_DARK_RGB, HUD_BADGE_ON_BG_LIGHT_RGB, HUD_BADGE_ON_FG_DARK_RGB,
    HUD_BADGE_ON_FG_LIGHT_RGB, HUD_CAPSULE_KEY_DARK_RGB, HUD_COUNT_BG_DARK_RGB,
    HUD_COUNT_BG_LIGHT_RGB, HUD_COUNT_FG_DARK_RGB, HUD_COUNT_FG_LIGHT_RGB, HUD_COUNT_RIM_DARK_RGB,
    HUD_COUNT_RIM_LIGHT_RGB, HUD_DOT_ON_DARK_RGB, HUD_ELEV_SKIRT_DARK_RGB,
    HUD_ELEV_SKIRT_LIGHT_RGB, HUD_FIND_DISC_BG_RGB, HUD_FIND_DOT_BG_RGB, HUD_FIND_STAGE_BG_RGB,
    HUD_FIND_SUB_FG_RGB, HUD_FIND_TITLE_FG_RGB, HUD_MECH_HOUSING_DARK_RGB,
    HUD_MECH_HOUSING_LIGHT_RGB, HUD_MOD_ELEV_SKIRT_DARK_RGB, HUD_MOD_ELEV_SKIRT_LIGHT_RGB,
    HUD_MOD_MECH_HOUSING_DARK_RGB, HUD_MOD_MECH_HOUSING_LIGHT_RGB, HUD_RIM_DARK_RGB, LIGHT, R_CARD,
    R_CTRL, R_SM, W_CTRL_LG, W_CTRL_SM, decel,
};
use crate::ui::widgets::{
    ContainerDynExt, TagTone, chip_button, int_input_gated, l1_card, pill_tag, row_divider,
    section_label, segmented_choice, select_index, setting_row, setting_switch_row,
};

const ANCHOR_LIST: [(&str, MsgKey); 9] = [
    (core_kh::ANCHOR_TL, MsgKey::HudAnchorTl),
    (core_kh::ANCHOR_TC, MsgKey::HudAnchorTc),
    (core_kh::ANCHOR_TR, MsgKey::HudAnchorTr),
    (core_kh::ANCHOR_ML, MsgKey::HudAnchorMl),
    (core_kh::ANCHOR_MC, MsgKey::HudAnchorMc),
    (core_kh::ANCHOR_MR, MsgKey::HudAnchorMr),
    (core_kh::ANCHOR_BL, MsgKey::HudAnchorBl),
    (core_kh::ANCHOR_BC, MsgKey::HudAnchorBc),
    (core_kh::ANCHOR_BR, MsgKey::HudAnchorBr),
];

fn first_enabled_vk(cfg: &candykit_core::schema::AppConfig) -> Option<i32> {
    if cfg.hud.lock_keys.caps {
        Some(crate::popups::VK_CAPITAL)
    } else if cfg.hud.lock_keys.num {
        Some(crate::popups::VK_NUMLOCK)
    } else if cfg.hud.lock_keys.scroll {
        Some(crate::popups::VK_SCROLL)
    } else {
        None
    }
}

fn vk_is_enabled(cfg: &candykit_core::schema::AppConfig, vk: i32) -> bool {
    match vk {
        crate::popups::VK_CAPITAL => cfg.hud.lock_keys.caps,
        crate::popups::VK_NUMLOCK => cfg.hud.lock_keys.num,
        crate::popups::VK_SCROLL => cfg.hud.lock_keys.scroll,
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
        .map(|(_, lk)| t_pub(*lk))
        .unwrap_or_else(|| t_pub(MsgKey::HudAnchorBc))
}

fn resolve_focus(
    cfg: &candykit_core::schema::AppConfig,
    state: &UiState,
) -> Option<HudPreviewFocus> {
    let lock_ready = cfg.hud.lock_keys.enabled && first_enabled_vk(cfg).is_some();
    let key_ready = cfg.hud.key_cast.enabled;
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

fn fire_sample_key(cfg: &candykit_core::schema::AppConfig, keys: &[(&str, bool)]) {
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
    let cfg = crate::runtime::cfg_snapshot();
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .body(|ui| {
            if segmented_choice(
                ui,
                p,
                &mut state.hud_tab,
                &[
                    (HudSubTab::Keyboard, crate::t_str(MsgKey::HudTabKeyboard)),
                    (HudSubTab::Mouse, crate::t_str(MsgKey::HudTabMouse)),
                ],
            ) {
                state.reset_scroll = true;
            }

            ui.row().items_center().gap(6.0).body(|ui| {
                if ui
                    .button(t_pub(MsgKey::HudTestDesktop))
                    .outline()
                    .small()
                    .icon(IconName::Play)
                    .clicked()
                {
                    match state.hud_tab {
                        HudSubTab::Mouse => crate::find_mouse::show_preview(),
                        HudSubTab::Keyboard => {
                            match resolve_focus(&cfg, state).unwrap_or(state.hud_preview_focus) {
                                HudPreviewFocus::Lock => {
                                    state.hud_preview_on = !state.hud_preview_on;
                                    crate::popups::show(state.hud_preview_vk, state.hud_preview_on);
                                }
                                HudPreviewFocus::Key => {
                                    fire_sample_key(
                                        &cfg,
                                        &[("Ctrl", true), ("Alt", true), ("T", false)],
                                    );
                                }
                            }
                        }
                    }
                }
            });
        });
}

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let cfg = crate::runtime::cfg_snapshot();
    match state.hud_tab {
        HudSubTab::Keyboard => render_keyboard_tab(ui, p, state, &cfg),
        HudSubTab::Mouse => render_mouse_tab(ui, p, state, &cfg),
    }
}

fn render_mouse_tab(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    cfg: &candykit_core::schema::AppConfig,
) {
    let fmm_disabled = !cfg.hud.find_mouse.enabled;
    let stage_op = ui.animate_with(
        "fmm_stage_op",
        if cfg.hud.find_mouse.enabled {
            1.0
        } else {
            0.78
        },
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
                render_find_mouse_specimen(ui, p, cfg);
            });
        ui.separator();
        let radius_px = match cfg.hud.find_mouse.size.as_str() {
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
                ui.text(crate::t_str(MsgKey::FmmStageHint))
                    .text_size(FS_META)
                    .text_color(p.text3);
                ui.row().items_center().gap(6.0).body(|ui| {
                    if !cfg.hud.find_mouse.enabled {
                        pill_tag(
                            ui,
                            p,
                            crate::t_str(MsgKey::HudPreviewInactiveTag),
                            TagTone::Neutral,
                        );
                    }
                    ui.text(radius_px)
                        .text_size(FS_META)
                        .tabular_nums(true)
                        .text_color(p.text3);
                });
            });
    });

    section_label(ui, p, crate::t_str(MsgKey::FmmSection));
    l1_card(ui, p, |ui| {
        let mut fmm_on = cfg.hud.find_mouse.enabled;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::FmmEnable),
            Some(crate::t_str(MsgKey::FmmEnableSub)),
            false,
            &mut fmm_on,
            None,
        ) {
            if let Err(err) = crate::edit_config(|c| c.hud.find_mouse.enabled = fmm_on) {
                state.toast(ToastKind::Error, err);
            } else {
                if !fmm_on {
                    crate::find_mouse::hide();
                }
                crate::request_update_refresh();
            }
        }

        row_divider(ui, p);
        const TRIG_KEYS: [&str; 3] = ["ctrl", "shake", "both"];
        let trig_labels = [
            t_pub(MsgKey::FmmTriggerCtrl),
            t_pub(MsgKey::FmmTriggerShake),
            t_pub(MsgKey::FmmTriggerBoth),
        ];
        let trig_refs = [
            trig_labels[0].as_str(),
            trig_labels[1].as_str(),
            trig_labels[2].as_str(),
        ];
        let trig_idx = TRIG_KEYS
            .iter()
            .position(|k| *k == cfg.hud.find_mouse.trigger.as_str())
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::FmmTrigger),
            Some(crate::t_str(MsgKey::FmmTriggerSub)),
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
                        c.hud.find_mouse.trigger =
                            candykit_core::schema::FindMouseTrigger::from_str_lossy(
                                TRIG_KEYS[next],
                            );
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
            crate::t_str(MsgKey::FmmSize),
            Some(crate::t_str(MsgKey::FmmSizeSub)),
            fmm_disabled,
            |ui| {
                ui.row().gap(5.0).body(|ui| {
                    for (id, key, lk) in [
                        ("fmm_sz_sm", "sm", MsgKey::HudSizeSm),
                        ("fmm_sz_md", "md", MsgKey::HudSizeMd),
                        ("fmm_sz_lg", "lg", MsgKey::HudSizeLg),
                    ] {
                        if chip_button(
                            ui,
                            id,
                            p,
                            &t_pub(lk),
                            cfg.hud.find_mouse.size.as_str() == key,
                            None,
                            false,
                            state.reduced_motion,
                        ) && let Err(err) = crate::edit_config(|c| {
                            c.hud.find_mouse.size =
                                candykit_core::schema::HudSize::from_str_lossy(key)
                        }) {
                            state.toast(ToastKind::Error, err);
                        }
                    }
                });
            },
        );

        row_divider(ui, p);
        let mut skip_fs = cfg.hud.find_mouse.skip_fullscreen;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::SettingsNotificationFullscreen),
            Some(crate::t_str(MsgKey::FmmFullscreenSub)),
            fmm_disabled,
            &mut skip_fs,
            None,
        ) && let Err(err) = crate::edit_config(|c| c.hud.find_mouse.skip_fullscreen = skip_fs)
        {
            state.toast(ToastKind::Error, err);
        }
    });
}

fn render_keyboard_tab(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &mut UiState,
    cfg: &candykit_core::schema::AppConfig,
) {
    let any_lock_key = first_enabled_vk(cfg);
    if !vk_is_enabled(cfg, state.hud_preview_vk)
        && let Some(vk) = any_lock_key
    {
        state.hud_preview_vk = vk;
    }
    let focus = resolve_focus(cfg, state);
    let lock_ready = cfg.hud.lock_keys.enabled && any_lock_key.is_some();
    let key_ready = cfg.hud.key_cast.enabled;
    let any_on = cfg.hud.lock_keys.enabled || cfg.hud.key_cast.enabled;
    let both_ready = lock_ready && key_ready;

    // ---- Single-Focus Compact Live Preview Stage ---------------------------
    let stage_op = ui.animate_with(
        "hud_stage_op",
        if focus.is_some() { 1.0 } else { 0.78 },
        decel(0.15, state.reduced_motion),
    );
    let shown_focus = focus.unwrap_or(state.hud_preview_focus);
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
        // Optically centered 100px specimen canvas (always shows a real specimen
        // so first-time users can preview and test before enabling).
        ui.row()
            .w_fill()
            .h(100.0)
            .px(16.0)
            .justify_center()
            .items_center()
            .opacity(stage_op)
            .body(|ui| match shown_focus {
                HudPreviewFocus::Lock => render_lock_specimen(ui, p, state, cfg),
                HudPreviewFocus::Key => render_key_specimen(ui, p, cfg),
            });

        ui.separator();

        // Compact test strip (always interactive for instant try-before-enable)
        let prefix_key = if focus.is_some() {
            MsgKey::HudTestPrefix
        } else {
            MsgKey::HudTestTryPrefix
        };
        ui.row()
            .w_fill()
            .px(14.0)
            .py(8.0)
            .justify_between()
            .items_center()
            .gap(8.0)
            .body(|ui| {
                ui.row().items_center().gap(5.0).body(|ui| {
                    ui.text(t_pub(prefix_key))
                        .text_size(FS_META)
                        .text_color(p.text3);
                    if chip_button(
                        ui,
                        "hud_try_caps",
                        p,
                        "Caps Lock",
                        false,
                        None,
                        false,
                        state.reduced_motion,
                    ) {
                        if !cfg.hud.lock_keys.enabled && cfg.hud.key_cast.enabled {
                            state.hud_preview_focus = HudPreviewFocus::Key;
                            fire_sample_key(cfg, &[("Caps Lock", false)]);
                        } else {
                            state.hud_preview_vk = crate::popups::VK_CAPITAL;
                            state.hud_preview_on = !state.hud_preview_on;
                            state.hud_preview_focus = HudPreviewFocus::Lock;
                            crate::popups::show(state.hud_preview_vk, state.hud_preview_on);
                        }
                    }
                    if chip_button(
                        ui,
                        "hud_try_ctrlc",
                        p,
                        "Ctrl + C",
                        false,
                        None,
                        false,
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
                        false,
                        state.reduced_motion,
                    ) {
                        state.hud_preview_focus = HudPreviewFocus::Key;
                        let win_lbl = core_kh::modifier_label(
                            core_kh::MOD_BIT_WIN,
                            cfg.hud.key_cast.icon_symbols,
                        );
                        let sh_lbl = core_kh::modifier_label(
                            core_kh::MOD_BIT_SHIFT,
                            cfg.hud.key_cast.icon_symbols,
                        );
                        fire_sample_key(cfg, &[(win_lbl, true), (sh_lbl, true), ("S", false)]);
                    }
                });

                if both_ready {
                    let _ = segmented_choice(
                        ui,
                        p,
                        &mut state.hud_preview_focus,
                        &[
                            (
                                HudPreviewFocus::Lock,
                                crate::t_str(MsgKey::HudPreviewTabLock),
                            ),
                            (HudPreviewFocus::Key, crate::t_str(MsgKey::HudPreviewTabKey)),
                        ],
                    );
                } else if focus.is_some() {
                    ui.text(anchor_label(cfg.hud.anchor.as_str()))
                        .text_size(FS_META)
                        .text_color(p.text3);
                } else {
                    let inactive_key = if any_on {
                        MsgKey::HudKeysNoneTag
                    } else {
                        MsgKey::HudPreviewInactiveTag
                    };
                    pill_tag(ui, p, &t_pub(inactive_key), TagTone::Neutral);
                }
            });
    });

    // ---- Card 1: Lock Key Notice (2 crisp rows) ----------------------------
    section_label(ui, p, crate::t_str(MsgKey::HudSectionLock));
    let lock_disabled = !cfg.hud.lock_keys.enabled;
    l1_card(ui, p, |ui| {
        let mut lock_on = cfg.hud.lock_keys.enabled;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::HudLockEnable),
            Some(crate::t_str(MsgKey::HudLockEnableSub)),
            false,
            &mut lock_on,
            None,
        ) {
            if let Err(err) = crate::edit_config(|c| c.hud.lock_keys.enabled = lock_on) {
                state.toast(ToastKind::Error, err);
            } else {
                if lock_on {
                    state.hud_preview_focus = HudPreviewFocus::Lock;
                }
                crate::request_update_refresh();
            }
        }

        row_divider(ui, p);
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::HudKeysLabel),
            Some(crate::t_str(MsgKey::HudLockKeysSub)),
            lock_disabled,
            |ui| {
                ui.row().gap(5.0).body(|ui| {
                    for (id, label, vk, active) in [
                        (
                            "lock_caps",
                            "Caps Lock",
                            crate::popups::VK_CAPITAL,
                            cfg.hud.lock_keys.caps,
                        ),
                        (
                            "lock_num",
                            "Num Lock",
                            crate::popups::VK_NUMLOCK,
                            cfg.hud.lock_keys.num,
                        ),
                        (
                            "lock_scroll",
                            "Scroll Lock",
                            crate::popups::VK_SCROLL,
                            cfg.hud.lock_keys.scroll,
                        ),
                    ] {
                        if chip_button(ui, id, p, label, active, None, false, state.reduced_motion)
                        {
                            let next = !active;
                            let res = crate::edit_config(|c| match vk {
                                crate::popups::VK_CAPITAL => c.hud.lock_keys.caps = next,
                                crate::popups::VK_NUMLOCK => c.hud.lock_keys.num = next,
                                _ => c.hud.lock_keys.scroll = next,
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
    section_label(ui, p, crate::t_str(MsgKey::HudSectionKey));
    let key_disabled = !cfg.hud.key_cast.enabled;
    l1_card(ui, p, |ui| {
        let mut kh_on = cfg.hud.key_cast.enabled;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::HudKeyEnable),
            Some(crate::t_str(MsgKey::HudKeyEnableSub)),
            false,
            &mut kh_on,
            None,
        ) {
            if let Err(err) = crate::edit_config(|c| c.hud.key_cast.enabled = kh_on) {
                state.toast(ToastKind::Error, err);
            } else {
                if kh_on {
                    state.hud_preview_focus = HudPreviewFocus::Key;
                }
                crate::request_update_refresh();
            }
        }

        row_divider(ui, p);
        const FILTER_KEYS: [&str; 2] = [core_kh::FILTER_HOTKEY, core_kh::FILTER_ALL];
        let filter_labels = [
            t_pub(MsgKey::HudKeyFilterHotkey),
            t_pub(MsgKey::HudKeyFilterAll),
        ];
        let filter_refs = [filter_labels[0].as_str(), filter_labels[1].as_str()];
        let filter_idx = FILTER_KEYS
            .iter()
            .position(|k| *k == cfg.hud.key_cast.filter.as_str())
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::HudKeyFilter),
            Some(crate::t_str(MsgKey::HudKeyFilterSub)),
            key_disabled,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    filter_idx,
                    &filter_refs,
                    Sizing::Fixed(W_CTRL_SM),
                    false,
                    None,
                ) && let Err(err) = crate::edit_config(|c| {
                    c.hud.key_cast.filter =
                        candykit_core::schema::KeyHudFilter::from_str_lossy(FILTER_KEYS[next])
                }) {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        row_divider(ui, p);
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::HudKeyContent),
            Some(crate::t_str(MsgKey::HudKeyContentSub)),
            key_disabled,
            |ui| {
                ui.row().gap(5.0).body(|ui| {
                    if chip_button(
                        ui,
                        "kh_mod_accent",
                        p,
                        crate::t_str(MsgKey::HudChipModAccent),
                        cfg.hud.key_cast.mod_accent,
                        None,
                        false,
                        state.reduced_motion,
                    ) {
                        let next = !cfg.hud.key_cast.mod_accent;
                        if let Err(err) = crate::edit_config(|c| c.hud.key_cast.mod_accent = next) {
                            state.toast(ToastKind::Error, err);
                        } else {
                            state.hud_preview_focus = HudPreviewFocus::Key;
                        }
                    }
                    if chip_button(
                        ui,
                        "kh_icon_sym",
                        p,
                        crate::t_str(MsgKey::HudChipIconSym),
                        cfg.hud.key_cast.icon_symbols,
                        None,
                        false,
                        state.reduced_motion,
                    ) {
                        let next = !cfg.hud.key_cast.icon_symbols;
                        if let Err(err) = crate::edit_config(|c| c.hud.key_cast.icon_symbols = next)
                        {
                            state.toast(ToastKind::Error, err);
                        } else {
                            state.hud_preview_focus = HudPreviewFocus::Key;
                        }
                    }
                    if chip_button(
                        ui,
                        "kh_mouse_combo",
                        p,
                        crate::t_str(MsgKey::HudChipMouse),
                        cfg.hud.key_cast.mouse_combo,
                        None,
                        false,
                        state.reduced_motion,
                    ) {
                        let next = !cfg.hud.key_cast.mouse_combo;
                        if let Err(err) = crate::edit_config(|c| c.hud.key_cast.mouse_combo = next)
                        {
                            state.toast(ToastKind::Error, err);
                        } else {
                            crate::request_update_refresh();
                        }
                    }
                });
            },
        );

        row_divider(ui, p);
        let mut max_hist = cfg.hud.key_cast.max_history;
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::HudKeyHistory),
            Some(crate::t_str(MsgKey::HudKeyHistorySub)),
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
                ) && let Err(err) = crate::edit_config(|c| c.hud.key_cast.max_history = max_hist)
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
            .min_by_key(|(ms, _)| ms.abs_diff(cfg.hud.key_cast.duration_ms))
            .map_or(1600, |(ms, _)| *ms);
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::HudKeyDuration),
            Some(crate::t_str(MsgKey::HudKeyDurationSub)),
            key_disabled,
            |ui| {
                if segmented_choice(ui, p, &mut dur_preset, &DUR_PRESETS)
                    && !key_disabled
                    && let Err(err) =
                        crate::edit_config(|c| c.hud.key_cast.duration_ms = dur_preset)
                {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        row_divider(ui, p);
        let mut pwd_safe = cfg.hud.key_cast.password_safe;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::HudKeyPassword),
            Some(crate::t_str(MsgKey::HudKeyPasswordSub)),
            key_disabled,
            &mut pwd_safe,
            None,
        ) && let Err(err) = crate::edit_config(|c| c.hud.key_cast.password_safe = pwd_safe)
        {
            state.toast(ToastKind::Error, err);
        }

        // Last row: Global toggle hotkey — always configurable even while KeyHUD is off!
        row_divider(ui, p);
        let none_lbl = t_pub(MsgKey::HudHotkeyNone);
        let hk_labels = [
            none_lbl.as_str(),
            core_kh::HOTKEY_PRESETS[1],
            core_kh::HOTKEY_PRESETS[2],
            core_kh::HOTKEY_PRESETS[3],
        ];
        let hk_idx = core_kh::HOTKEY_PRESETS
            .iter()
            .position(|k| *k == cfg.hud.key_cast.hotkey)
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::HudKeyHotkey),
            Some(crate::t_str(MsgKey::HudKeyHotkeySub)),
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
                        c.hud.key_cast.hotkey = core_kh::HOTKEY_PRESETS[next].to_string();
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
    section_label(ui, p, crate::t_str(MsgKey::HudSectionCommon));
    let common_disabled = !cfg.hud.lock_keys.enabled && !cfg.hud.key_cast.enabled;
    l1_card(ui, p, |ui| {
        // Style
        const STYLE_KEYS: [&str; 4] = [
            core_kh::STYLE_CAPSULE,
            core_kh::STYLE_ELEVATED,
            core_kh::STYLE_FLAT,
            core_kh::STYLE_MECHANICAL,
        ];
        let style_labels = [
            t_pub(MsgKey::HudStyleCapsule),
            t_pub(MsgKey::HudStyleElevated),
            t_pub(MsgKey::HudStyleFlat),
            t_pub(MsgKey::HudStyleMechanical),
        ];
        let style_refs = [
            style_labels[0].as_str(),
            style_labels[1].as_str(),
            style_labels[2].as_str(),
            style_labels[3].as_str(),
        ];
        let style_idx = STYLE_KEYS
            .iter()
            .position(|k| *k == cfg.hud.style.as_str())
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::HudStyle),
            Some(crate::t_str(MsgKey::HudStyleSub)),
            common_disabled,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    style_idx,
                    &style_refs,
                    Sizing::Fixed(W_CTRL_LG),
                    false,
                    None,
                ) && let Err(err) = crate::edit_config(|c| {
                    c.hud.style = candykit_core::schema::HudStyle::from_str_lossy(STYLE_KEYS[next])
                }) {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        // Animation
        row_divider(ui, p);
        const ANIM_KEYS: [&str; 3] = [core_kh::ANIM_SLIDE, core_kh::ANIM_POP, core_kh::ANIM_FADE];
        let anim_labels = [
            t_pub(MsgKey::HudAnimSlide),
            t_pub(MsgKey::HudAnimPop),
            t_pub(MsgKey::HudAnimFade),
        ];
        let anim_refs = [
            anim_labels[0].as_str(),
            anim_labels[1].as_str(),
            anim_labels[2].as_str(),
        ];
        let anim_idx = ANIM_KEYS
            .iter()
            .position(|k| *k == cfg.hud.animation.as_str())
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::HudAnim),
            Some(crate::t_str(MsgKey::HudAnimSub)),
            common_disabled,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    anim_idx,
                    &anim_refs,
                    Sizing::Fixed(W_CTRL_LG),
                    false,
                    None,
                ) && let Err(err) = crate::edit_config(|c| {
                    c.hud.animation =
                        candykit_core::schema::HudAnimation::from_str_lossy(ANIM_KEYS[next])
                }) {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        // Size
        row_divider(ui, p);
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::HudSize),
            Some(crate::t_str(MsgKey::HudSizeSub)),
            common_disabled,
            |ui| {
                ui.row().gap(5.0).body(|ui| {
                    for (id, key, lk) in [
                        ("hud_sz_sm", core_kh::SIZE_SM, MsgKey::HudSizeSm),
                        ("hud_sz_md", core_kh::SIZE_MD, MsgKey::HudSizeMd),
                        ("hud_sz_lg", core_kh::SIZE_LG, MsgKey::HudSizeLg),
                    ] {
                        if chip_button(
                            ui,
                            id,
                            p,
                            &t_pub(lk),
                            cfg.hud.size.as_str() == key,
                            None,
                            false,
                            state.reduced_motion,
                        ) && let Err(err) = crate::edit_config(|c| {
                            c.hud.size = candykit_core::schema::HudSize::from_str_lossy(key)
                        }) {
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
            crate::t_str(MsgKey::HudAnchor),
            Some(crate::t_str(MsgKey::HudAnchorSub)),
            common_disabled,
            |ui| {
                ui.row().items_center().gap(10.0).body(|ui| {
                    ui.text(anchor_label(cfg.hud.anchor.as_str()))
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
                                let active = cfg.hud.anchor.as_str() == code;
                                let bg = if active { p.primary_container } else { p.l0 };
                                let dot = if active { p.primary } else { p.text3 };
                                let mut cell = ui
                                    .row()
                                    .w(24.0)
                                    .h(24.0)
                                    .rounded(5.0)
                                    .bg(bg)
                                    .items_center()
                                    .justify_center();
                                cell = if hc {
                                    cell.border(1.0, if active { p.primary } else { p.l0 })
                                        .hover(move |s| s.border(1.0, p.primary))
                                } else {
                                    cell.hover(move |s| {
                                        s.bg(if active {
                                            p.primary_container
                                        } else {
                                            p.row_hover
                                        })
                                    })
                                };
                                let resp = cell.body_with_response(|ui| {
                                    ui.container(
                                        Style::default().w(8.0).h(8.0).rounded(99.0).bg(dot),
                                    );
                                });
                                ui.tooltip_with(&resp, t_pub(lk));
                                if resp.clicked()
                                    && let Err(err) = crate::edit_config(|c| {
                                        c.hud.anchor =
                                            candykit_core::schema::HudAnchor::from_str_lossy(code)
                                    })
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
            t_pub(MsgKey::HudMonitorActive),
            t_pub(MsgKey::HudMonitorCursor),
            t_pub(MsgKey::HudMonitorPrimary),
        ];
        let mon_refs = [
            mon_labels[0].as_str(),
            mon_labels[1].as_str(),
            mon_labels[2].as_str(),
        ];
        let mon_idx = MON_KEYS
            .iter()
            .position(|k| *k == cfg.hud.monitor.as_str())
            .unwrap_or(0);
        setting_row(
            ui,
            p,
            crate::t_str(MsgKey::HudMonitor),
            Some(crate::t_str(MsgKey::HudMonitorSub)),
            common_disabled,
            |ui| {
                if let Some(next) = select_index(
                    ui,
                    mon_idx,
                    &mon_refs,
                    Sizing::Fixed(W_CTRL_LG),
                    false,
                    None,
                ) && let Err(err) = crate::edit_config(|c| {
                    c.hud.monitor =
                        candykit_core::schema::HudMonitor::from_str_lossy(MON_KEYS[next])
                }) {
                    state.toast(ToastKind::Error, err);
                }
            },
        );

        // Unified Fullscreen Hide (applies to Lock Keys, Keystroke HUD, and Find My Mouse)
        row_divider(ui, p);
        let mut skip_fs = cfg.hud.lock_keys.skip_fullscreen;
        if setting_switch_row(
            ui,
            p,
            crate::t_str(MsgKey::SettingsNotificationFullscreen),
            Some(crate::t_str(MsgKey::HudFullscreenCommonSub)),
            !any_on,
            &mut skip_fs,
            None,
        ) && let Err(err) = crate::edit_config(|c| c.hud.lock_keys.skip_fullscreen = skip_fs)
        {
            state.toast(ToastKind::Error, err);
        }
    });
}

fn render_lock_specimen(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    state: &UiState,
    cfg: &candykit_core::schema::AppConfig,
) {
    let hc = crate::theme::contrast::active();
    let t = state.theme_t.clamp(0.0, 1.0);
    let is_elev = cfg.hud.style.as_str() == core_kh::STYLE_ELEVATED;
    let is_flat = cfg.hud.style.as_str() == core_kh::STYLE_FLAT;
    let is_mech = cfg.hud.style.as_str() == core_kh::STYLE_MECHANICAL;
    let rim = if hc {
        p.outline
    } else if is_flat {
        p.outline_hover
    } else {
        LIGHT.outline.mix(Color::hex(HUD_RIM_DARK_RGB), t)
    };
    let radius: f32 = match cfg.hud.style.as_str() {
        core_kh::STYLE_ELEVATED => 8.0,
        core_kh::STYLE_FLAT => R_SM,
        core_kh::STYLE_MECHANICAL => 9.0,
        _ => 99.0,
    };
    let h: f32 = match cfg.hud.size.as_str() {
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
        MsgKey::LockKeysOn
    } else {
        MsgKey::LockKeysOff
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
            .rounded(if cfg.hud.style.as_str() == core_kh::STYLE_CAPSULE {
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
        let housing =
            Color::hex(HUD_MECH_HOUSING_LIGHT_RGB).mix(Color::hex(HUD_MECH_HOUSING_DARK_RGB), t);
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
        let skirt =
            Color::hex(HUD_ELEV_SKIRT_LIGHT_RGB).mix(Color::hex(HUD_ELEV_SKIRT_DARK_RGB), t);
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

fn render_key_specimen(ui: &mut Ui<'_>, p: &CandyPalette, cfg: &candykit_core::schema::AppConfig) {
    let shift_lbl = core_kh::modifier_label(core_kh::MOD_BIT_SHIFT, cfg.hud.key_cast.icon_symbols);
    let rows: [&[(&str, bool)]; 2] = [
        &[("Ctrl", true), (shift_lbl, true), ("P", false)],
        &[("Ctrl", true), ("S", false)],
    ];
    let count = (cfg.hud.key_cast.max_history as usize).clamp(1, 2);
    let is_capsule = cfg.hud.style.as_str() == core_kh::STYLE_CAPSULE;
    let is_elev = cfg.hud.style.as_str() == core_kh::STYLE_ELEVATED;
    let is_flat = cfg.hud.style.as_str() == core_kh::STYLE_FLAT;
    let is_mech = cfg.hud.style.as_str() == core_kh::STYLE_MECHANICAL;
    let chip_h: f32 = match cfg.hud.size.as_str() {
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
                    let (bg, fg, border) = if *is_mod && cfg.hud.key_cast.mod_accent {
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
                        } else if *is_mod && cfg.hud.key_cast.mod_accent {
                            Color::hex(if p.dark {
                                HUD_MOD_MECH_HOUSING_DARK_RGB
                            } else {
                                HUD_MOD_MECH_HOUSING_LIGHT_RGB
                            })
                        } else {
                            Color::hex(if p.dark {
                                HUD_MECH_HOUSING_DARK_RGB
                            } else {
                                HUD_MECH_HOUSING_LIGHT_RGB
                            })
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
                        } else if *is_mod && cfg.hud.key_cast.mod_accent {
                            Color::hex(if p.dark {
                                HUD_MOD_ELEV_SKIRT_DARK_RGB
                            } else {
                                HUD_MOD_ELEV_SKIRT_LIGHT_RGB
                            })
                        } else {
                            Color::hex(if p.dark {
                                HUD_ELEV_SKIRT_DARK_RGB
                            } else {
                                HUD_ELEV_SKIRT_LIGHT_RGB
                            })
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
    cfg: &candykit_core::schema::AppConfig,
) {
    let ring_d = match cfg.hud.find_mouse.size.as_str() {
        "sm" => 42.0,
        "lg" => 62.0,
        _ => 52.0,
    };
    let trig_txt = match cfg.hud.find_mouse.trigger.as_str() {
        "shake" => t_pub(MsgKey::FmmTriggerShake),
        "both" => t_pub(MsgKey::FmmTriggerBoth),
        _ => t_pub(MsgKey::FmmTriggerCtrl),
    };
    let hc = crate::theme::contrast::active();
    let stage_bg = if hc {
        p.l0
    } else {
        Color::hex(HUD_FIND_STAGE_BG_RGB)
    };
    let disc_bg = if hc {
        p.l2
    } else {
        Color::hex(HUD_FIND_DISC_BG_RGB)
    };
    let dot_bg = if hc {
        p.text1
    } else {
        Color::hex(HUD_FIND_DOT_BG_RGB)
    };
    let title_fg = if hc {
        p.text1
    } else {
        Color::hex(HUD_FIND_TITLE_FG_RGB)
    };
    let sub_fg = if hc {
        p.text2
    } else {
        Color::hex(HUD_FIND_SUB_FG_RGB)
    };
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
                ui.container(Style::default().w(8.0).h(8.0).rounded(99.0).bg(dot_bg));
            });
            ui.column().gap(2.0).body(|ui| {
                ui.text(crate::t_str(MsgKey::FmmSection))
                    .text_size(FS_SUB)
                    .font_semibold()
                    .text_color(title_fg);
                ui.text(trig_txt).text_size(FS_META).text_color(sub_fg);
            });
        });
}
