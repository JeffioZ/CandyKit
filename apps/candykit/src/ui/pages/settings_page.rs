//! Page 7: Application Settings — General preferences, unified About & Updates
//! card (with GitHub Repository and Open-Source Licenses sheet matching
//! CandyTick's family design), and quiet centered brand colophon.

use candykit_core::i18n::MsgKey;
use cpui::{IconName, Side, Sizing, Ui};

use crate::selfupdate::Phase;
use crate::ui::state::{ConfirmModal, ToastKind, UiState};
use crate::ui::tokens::{CandyPalette, FS_BODY, FS_META, FS_SUB, R_CTRL, R_ROW, W_CTRL_SM};
use crate::ui::widgets::{
    ContainerDynExt, SheetDynExt, TagTone, UiDynExt, draw_brand_logo, l1_card, pill_tag,
    row_divider, section_label, section_label_first, select_index, setting_row, setting_switch_row,
    sheet_canvas_theme, sheet_inner_theme,
};
use crate::{cfg_map, t_args, t_pub};

const REPO_URL: &str = "https://github.com/JeffioZ/CandyKit";
const DOCS_URL: &str = "https://github.com/JeffioZ/CandyKit/blob/master/docs/README.md";
const LICENSE_URL: &str = "https://github.com/JeffioZ/CandyKit/blob/master/LICENSE";

struct OpenSourceDep {
    name: &'static str,
    version: &'static str,
    license: &'static str,
    desc_key: MsgKey,
    url: &'static str,
}

/// Core runtime crates shipped inside the CandyKit binary (verified from Cargo.lock).
const CORE_DEPS: &[OpenSourceDep] = &[
    OpenSourceDep {
        name: "accesskit",
        version: "0.25.2",
        license: "MIT / Apache-2.0",
        desc_key: MsgKey::LicDescAccesskit,
        url: "https://github.com/AccessKit/accesskit",
    },
    OpenSourceDep {
        name: "cpui",
        version: "0.4.3",
        license: "Apache-2.0",
        desc_key: MsgKey::LicDescCpui,
        url: "https://github.com/DEEIX-AI/cpui",
    },
    OpenSourceDep {
        name: "harfrust",
        version: "0.16.2",
        license: "MIT / Apache-2.0",
        desc_key: MsgKey::LicDescHarfrust,
        url: "https://github.com/harfbuzz/harfrust",
    },
    OpenSourceDep {
        name: "serde",
        version: "1.0",
        license: "MIT / Apache-2.0",
        desc_key: MsgKey::LicDescSerde,
        url: "https://github.com/serde-rs/serde",
    },
    OpenSourceDep {
        name: "serde_json",
        version: "1.0",
        license: "MIT / Apache-2.0",
        desc_key: MsgKey::LicDescSerdeJson,
        url: "https://github.com/serde-rs/json",
    },
    OpenSourceDep {
        name: "skrifa",
        version: "0.50.0",
        license: "MIT / Apache-2.0",
        desc_key: MsgKey::LicDescSkrifa,
        url: "https://github.com/googlefonts/fontations",
    },
    OpenSourceDep {
        name: "softbuffer",
        version: "0.4.8",
        license: "MIT / Apache-2.0",
        desc_key: MsgKey::LicDescSoftbuffer,
        url: "https://github.com/rust-windowing/softbuffer",
    },
    OpenSourceDep {
        name: "toml",
        version: "1.2",
        license: "MIT / Apache-2.0",
        desc_key: MsgKey::LicDescToml,
        url: "https://github.com/toml-rs/toml",
    },
    OpenSourceDep {
        name: "windows-rs",
        version: "0.62.2",
        license: "MIT / Apache-2.0",
        desc_key: MsgKey::LicDescWindows,
        url: "https://github.com/microsoft/windows-rs",
    },
    OpenSourceDep {
        name: "winit",
        version: "0.30.13",
        license: "Apache-2.0",
        desc_key: MsgKey::LicDescWinit,
        url: "https://github.com/rust-windowing/winit",
    },
];

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let cfg = cfg_map(Clone::clone);

    // ---- Section 1: General (pure text-first alignment, no stray icons) ----
    section_label_first(ui, p, &t_pub(MsgKey::SettingsAppGeneralGroup));
    l1_card(ui, p, |ui| {
        // Interface language
        const LANG_KEYS: [&str; 6] = ["auto", "zh-CN", "zh-TW", "ja", "ko", "en"];
        let lang_labels = [
            t_pub(MsgKey::MenuLangAuto),
            t_pub(MsgKey::MenuLangZh),
            t_pub(MsgKey::MenuLangZhTw),
            t_pub(MsgKey::MenuLangJa),
            t_pub(MsgKey::MenuLangKo),
            t_pub(MsgKey::MenuLangEn),
        ];
        let lang_refs = [
            lang_labels[0].as_str(),
            lang_labels[1].as_str(),
            lang_labels[2].as_str(),
            lang_labels[3].as_str(),
            lang_labels[4].as_str(),
            lang_labels[5].as_str(),
        ];
        let lang_idx = LANG_KEYS
            .iter()
            .position(|k| *k == cfg.app.language.as_str())
            .unwrap_or(0);
        setting_row(ui, p, &t_pub(MsgKey::SettingsLanguage), None, false, |ui| {
            if let Some(next) = select_index(
                ui,
                lang_idx,
                &lang_refs,
                Sizing::Fixed(W_CTRL_SM),
                false,
                None,
            ) {
                let lang = LANG_KEYS[next].to_string();
                if let Err(err) = crate::edit_config(|c| {
                    c.app.language = candykit_core::schema::Language::from_str_lossy(&lang)
                }) {
                    state.toast(ToastKind::Error, err);
                } else {
                    state.pending_language = Some(lang);
                    ui.request_repaint();
                }
            }
        });

        row_divider(ui, p);
        // Global hotkeys
        let mut hotkeys = cfg.app.hotkeys_enabled;
        if setting_switch_row(
            ui,
            p,
            &t_pub(MsgKey::MenuHotkeys),
            Some(&t_pub(MsgKey::SettingsHotkeysSub)),
            false,
            &mut hotkeys,
            Some(&t_pub(MsgKey::TipHotkeys)),
        ) {
            if let Err(err) = crate::edit_config(|c| c.app.hotkeys_enabled = hotkeys) {
                state.toast(ToastKind::Error, err);
            } else {
                crate::system::unregister_all();
                if hotkeys {
                    let failed = crate::system::register_all();
                    if !failed.is_empty() {
                        state.toast(
                            ToastKind::Warning,
                            format!("{} {}", t_pub(MsgKey::MsgHotkeyConflict), failed.join(", ")),
                        );
                    }
                }
            }
        }
        if hotkeys {
            let tip = t_pub(MsgKey::TipHotkeys);
            let pairs: Vec<(&str, &str)> = tip
                .lines()
                .filter_map(|line| {
                    line.split_once('：')
                        .or_else(|| line.split_once(':'))
                        .map(|(k, v)| (k.trim(), v.trim()))
                })
                .collect();
            if !pairs.is_empty() {
                ui.column().w_fill().px(14.0).pb(12.0).body(|ui| {
                    ui.column()
                        .w_fill()
                        .bg(p.l0)
                        .border(1.0, p.divider)
                        .rounded(R_CTRL)
                        .px(10.0)
                        .py(8.0)
                        .gap(6.0)
                        .body(|ui| {
                            for chunk in pairs.chunks(2) {
                                ui.row().w_fill().gap(10.0).body(|ui| {
                                    for &(combo, desc) in chunk {
                                        ui.row()
                                            .w(Sizing::FILL)
                                            .justify_between()
                                            .items_center()
                                            .gap(6.0)
                                            .body(|ui| {
                                                ui.text(desc)
                                                    .text_size(FS_META)
                                                    .text_color(p.text2)
                                                    .truncate();
                                                ui.row()
                                                    .px(6.0)
                                                    .py(2.0)
                                                    .rounded(5.0)
                                                    .bg(p.l1)
                                                    .border(1.0, p.outline)
                                                    .items_center()
                                                    .body(|ui| {
                                                        ui.text(combo)
                                                            .mono()
                                                            .text_size(10.5)
                                                            .text_color(p.text1);
                                                    });
                                            });
                                    }
                                });
                            }
                        });
                });
            }
        }

        row_divider(ui, p);
        // Auto-start at Windows sign-in (cached on UiState to avoid per-frame registry reads)
        let mut autostart = *state
            .autostart_enabled
            .get_or_insert_with(crate::system::autostart_is_enabled);
        if setting_switch_row(
            ui,
            p,
            &t_pub(MsgKey::MenuAutostart),
            Some(&t_pub(MsgKey::SettingsAutostartSub)),
            false,
            &mut autostart,
            None,
        ) {
            let ok = if autostart {
                std::env::current_exe()
                    .ok()
                    .is_some_and(|exe| crate::system::autostart_enable(&exe.to_string_lossy()))
            } else {
                crate::system::autostart_disable()
            };
            if ok {
                state.autostart_enabled = Some(autostart);
            } else {
                state.autostart_enabled = Some(crate::system::autostart_is_enabled());
                state.toast(
                    ToastKind::Error,
                    t_pub(if autostart {
                        MsgKey::CliAutostartEnableFailed
                    } else {
                        MsgKey::CliAutostartDisableFailed
                    }),
                );
            }
        }

        row_divider(ui, p);
        // Debug logging (concise subtitle, distinct tooltip)
        let mut logging = cfg.app.logging;
        if setting_switch_row(
            ui,
            p,
            &t_pub(MsgKey::MenuLogging),
            Some(&t_pub(MsgKey::SettingsLoggingSub)),
            false,
            &mut logging,
            Some(&t_pub(MsgKey::TipLogging)),
        ) && let Err(err) = crate::edit_config(|c| c.app.logging = logging)
        {
            state.toast(ToastKind::Error, err);
        }

        row_divider(ui, p);
        // Data directory (matches Reset row's outline button rhythm)
        setting_row(
            ui,
            p,
            &t_pub(MsgKey::SectionDataDir),
            Some(&t_pub(MsgKey::DataDirSub)),
            false,
            |ui| {
                if ui
                    .button(t_pub(MsgKey::SettingsOpenDirShort))
                    .small()
                    .clicked()
                    && let Some(dir) = crate::runtime::config_path()
                        .and_then(|path| path.parent().map(|d| d.to_path_buf()))
                {
                    open_shell_target(&dir.to_string_lossy());
                }
            },
        );

        row_divider(ui, p);
        // Reset preferences to defaults (preserves automation & custom ctx rules)
        setting_row(
            ui,
            p,
            &t_pub(MsgKey::SettingsResetTitle),
            Some(&t_pub(MsgKey::SettingsResetSub)),
            false,
            |ui| {
                if ui.button(t_pub(MsgKey::SettingsResetBtn)).small().clicked() {
                    state.open_confirm(ConfirmModal::ResetSettings);
                }
            },
        );

        row_divider(ui, p);
        // Explicit exit fallback (useful when Windows hides the tray icon in overflow)
        setting_row(
            ui,
            p,
            &t_pub(MsgKey::SettingsExitTitle),
            Some(&t_pub(MsgKey::SettingsExitSub)),
            false,
            |ui| {
                if ui.button(t_pub(MsgKey::SettingsExitBtn)).small().clicked() {
                    crate::ui::request_quit();
                }
            },
        );
    });

    // ---- Section 2: About & Updates (unified Candy-family card) ------------
    section_label(ui, p, &t_pub(MsgKey::SettingsAboutUpdatesGroup));
    l1_card(ui, p, |ui| {
        let phase = crate::selfupdate::phase();
        let ver_arch = crate::version_with_arch();
        let upd_sub = match &phase {
            Phase::Available(v) | Phase::Ready(v) => t_args(MsgKey::PanelUpdateCaption, &[v]),
            Phase::Idle | Phase::Checking | Phase::Downloading { .. } => {
                t_args(MsgKey::SettingsVersionCurrent, &[&ver_arch])
            }
        };
        let btn_busy = matches!(phase, Phase::Checking | Phase::Downloading { .. });
        let btn_lbl = match &phase {
            Phase::Checking => t_pub(MsgKey::UpdateChecking),
            Phase::Downloading { percent, .. } => {
                t_args(MsgKey::PanelUpdateDownloading, &[&percent.to_string()])
            }
            _ => t_pub(MsgKey::MenuCheckUpdates),
        };
        setting_row(
            ui,
            p,
            &t_pub(MsgKey::SettingsVersionUpdates),
            Some(&upd_sub),
            false,
            |ui| {
                if ui.button(&btn_lbl).small().disabled(btn_busy).clicked() {
                    crate::selfupdate::manual_check_prompting();
                }
            },
        );

        row_divider(ui, p);
        let mut auto_upd = cfg.app.update_check;
        if setting_switch_row(
            ui,
            p,
            &t_pub(MsgKey::SettingsUpdateAutoStable),
            Some(&t_pub(MsgKey::SettingsUpdateAutoSub)),
            false,
            &mut auto_upd,
            None,
        ) && let Err(err) = crate::edit_config(|c| c.app.update_check = auto_upd)
        {
            state.toast(ToastKind::Error, err);
        }

        row_divider(ui, p);
        if settings_nav_row(
            ui,
            p,
            &t_pub(MsgKey::SettingsDocsLink),
            &t_pub(MsgKey::SettingsDocsSub),
            None,
            IconName::ArrowUpRight,
        ) {
            open_shell_target(DOCS_URL);
        }

        row_divider(ui, p);
        if settings_nav_row(
            ui,
            p,
            &t_pub(MsgKey::SettingsGithubRepo),
            "JeffioZ/CandyKit",
            None,
            IconName::ArrowUpRight,
        ) {
            open_shell_target(REPO_URL);
        }

        row_divider(ui, p);
        if settings_nav_row(
            ui,
            p,
            &t_pub(MsgKey::SettingsLicenses),
            &t_pub(MsgKey::SettingsLicensesSub),
            None,
            IconName::ChevronRight,
        ) {
            state.open_licenses_drawer();
        }
    });

    // ---- Quiet Brand Colophon (16px above = 16px below via main scroll pb(16))
    let colophon = format!("CandyKit · v{}", crate::version_with_arch());
    ui.row()
        .w_fill()
        .justify_center()
        .items_center()
        .gap(6.0)
        .pt(16.0)
        .body(|ui| {
            draw_brand_logo(ui, 16.0, state.theme_t);
            ui.text(colophon)
                .text_size(FS_META)
                .tabular_nums(true)
                .text_color(p.text3);
        });
}

/// Renders the Open-Source Licenses right-side `cpui::Sheet`.
/// Always declares the sheet so `cpui` plays its full native slide-out & scrim
/// fade-out animation on close (zero closure cost while `shown <= 0.0`).
pub fn render_licenses_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if ui.dialog_dismissed("licenses_drawer") {
        state.licenses_open = false;
    }

    let mut close_now = false;
    let sheet_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);

    ui.with_theme_body(sheet_th, |ui| {
        ui.sheet("licenses_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        if crate::ui::widgets::drawer_header(ui, p, &t_pub(MsgKey::LicensesTitle)) {
                            close_now = true;
                        }

                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .py(12.0)
                            .pr(10.0)
                            .gap(12.0)
                            .body(|ui| {
                                // Self license card (exact same L1 card + 3px hover inset as list below)
                                l1_card(ui, p, |ui| {
                                    let mut clicked = false;
                                    ui.row().w_fill().px(3.0).py(3.0).body(|ui| {
                                        clicked = ui
                                            .row()
                                            .w_fill()
                                            .items_center()
                                            .gap(11.0)
                                            .px(9.0)
                                            .py(7.0)
                                            .rounded(R_ROW)
                                            .row_interactive(p)
                                            .body_with_response(|ui| {
                                                draw_brand_logo(ui, 30.0, state.theme_t);
                                                ui.column().w(Sizing::FILL).gap(2.0).body(|ui| {
                                                    ui.row().items_center().gap(6.0).body(|ui| {
                                                        ui.text("CandyKit")
                                                            .text_size(FS_BODY)
                                                            .font_semibold()
                                                            .text_color(p.text1);
                                                        pill_tag(ui, p, "MIT", TagTone::Neutral);
                                                    });
                                                    ui.text(t_pub(MsgKey::LicensesSelfSub))
                                                        .text_size(FS_SUB)
                                                        .text_color(p.text2);
                                                });
                                                ui.icon(IconName::ArrowUpRight)
                                                    .size(13.0)
                                                    .text_color(p.text3);
                                            })
                                            .clicked();
                                    });
                                    if clicked {
                                        open_shell_target(LICENSE_URL);
                                    }
                                });

                                // Core runtime dependencies list (A-Z, 2-line clean layout)
                                ui.column().w_fill().gap(6.0).body(|ui| {
                                    ui.text(t_pub(MsgKey::LicensesCoreGroup))
                                        .text_size(FS_META)
                                        .font_semibold()
                                        .text_color(p.text3)
                                        .ml(2.0);
                                    l1_card(ui, p, |ui| {
                                        for (idx, dep) in CORE_DEPS.iter().enumerate() {
                                            if idx > 0 {
                                                row_divider(ui, p);
                                            }
                                            let mut row_clicked = false;
                                            ui.row().w_fill().px(3.0).py(3.0).body(|ui| {
                                                row_clicked = ui
                                                    .column()
                                                    .w_fill()
                                                    .gap(2.0)
                                                    .px(9.0)
                                                    .py(6.0)
                                                    .rounded(R_ROW)
                                                    .row_interactive(p)
                                                    .body_with_response(|ui| {
                                                        ui.row()
                                                            .w_fill()
                                                            .justify_between()
                                                            .items_center()
                                                            .gap(8.0)
                                                            .body(|ui| {
                                                                ui.text(dep.name)
                                                                    .text_size(FS_BODY)
                                                                    .font_medium()
                                                                    .text_color(p.text1);
                                                                pill_tag(
                                                                    ui,
                                                                    p,
                                                                    dep.license,
                                                                    TagTone::Neutral,
                                                                );
                                                            });
                                                        ui.row()
                                                            .w_fill()
                                                            .items_center()
                                                            .gap(5.0)
                                                            .body(|ui| {
                                                                ui.text(format!(
                                                                    "v{}",
                                                                    dep.version
                                                                ))
                                                                .mono()
                                                                .text_size(FS_META)
                                                                .tabular_nums(true)
                                                                .text_color(p.text3);
                                                                ui.text("·")
                                                                    .text_size(FS_SUB)
                                                                    .text_color(p.text3);
                                                                let desc = t_pub(dep.desc_key);
                                                                let mut d_el = ui
                                                                    .text(&desc)
                                                                    .text_size(FS_SUB)
                                                                    .text_color(p.text2)
                                                                    .truncate();
                                                                if crate::ui::widgets::text_display_cols(&desc) >= 16 {
                                                                    d_el = d_el.tooltip(&desc);
                                                                }
                                                                drop(d_el);
                                                            });
                                                    })
                                                    .clicked();
                                            });
                                            if row_clicked {
                                                open_shell_target(dep.url);
                                            }
                                        }
                                    });
                                });
                            });
                    });
                });
            });
    });

    if close_now {
        state.licenses_open = false;
        ui.close_dialog("licenses_drawer");
    }
}

fn settings_nav_row(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    title: &str,
    subtitle: &str,
    trail_text: Option<&str>,
    trail_icon: IconName,
) -> bool {
    let mut clicked = false;
    ui.row().w_fill().px(3.0).py(3.0).body(|ui| {
        clicked = ui
            .row()
            .w_fill()
            .justify_between()
            .items_center()
            .gap(12.0)
            .px(9.0)
            .py(7.0)
            .rounded(R_ROW)
            .row_interactive(p)
            .body_with_response(|ui| {
                ui.column().w(Sizing::FILL).gap(2.0).body(|ui| {
                    ui.text(title)
                        .text_size(FS_BODY)
                        .font_medium()
                        .text_color(p.text1);
                    if !subtitle.is_empty() {
                        ui.text(subtitle)
                            .text_size(FS_SUB)
                            .text_color(p.text2)
                            .truncate();
                    }
                });
                ui.row().items_center().gap(5.0).body(|ui| {
                    if let Some(txt) = trail_text {
                        ui.text(txt).text_size(FS_SUB).text_color(p.text2);
                    }
                    ui.icon(trail_icon).size(13.0).text_color(p.text3);
                });
            })
            .clicked();
    });
    clicked
}

pub fn open_shell_target(target: &str) {
    let wide_target = crate::wide(target);
    unsafe {
        let _ = windows::Win32::UI::Shell::ShellExecuteW(
            None,
            windows::core::w!("open"),
            windows::core::PCWSTR(wide_target.as_ptr()),
            windows::core::PCWSTR::null(),
            windows::core::PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}
