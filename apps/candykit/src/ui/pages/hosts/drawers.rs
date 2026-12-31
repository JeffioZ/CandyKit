//! Hosts Manager drawers (Settings / History / Trash / Create & Edit Preset)
//! and modals (UAC apply confirmation with optional direct-write grant / Empty Trash).

use super::*;
use candykit_core::hosts::{
    BUILTIN_DOH_PROVIDERS, DohProviderId, DomainResolveItem, DomainResolveStatus,
    HostsRefreshInterval, export_presets_json, import_presets_json,
};
use cpui::Side;

use crate::ui::tokens::{FS_MODAL, R_MENU, W_CTRL_LG, W_CTRL_SM};
use crate::ui::widgets::{
    DialogDynExt, SheetDynExt, drawer_error_dock, drawer_header, select_index, setting_row,
    setting_switch_row, sheet_canvas_theme, sheet_card, sheet_inner_theme,
};

// ============================================================================
// 1. Hosts Settings Drawer (404px right sheet)
// ============================================================================

pub fn render_settings_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.hosts.settings_drawer_open {
        return;
    }
    if ui.dialog_dismissed("hosts_settings_drawer") {
        state.hosts.settings_drawer_closing = true;
    }

    // Consume JSON export / import file dialog results
    if let Some([path]) = ui.file_dialog_result("hosts_export_json") {
        match export_presets_json(&state.hosts.draft) {
            Ok(json) => match std::fs::write(path, json.as_bytes()) {
                Ok(()) => state.toast(ToastKind::Success, t_pub(MsgKey::HostsSettingsExport)),
                Err(err) => state.toast(ToastKind::Error, err.to_string()),
            },
            Err(err) => state.toast(ToastKind::Error, err),
        }
    }
    if let Some([path]) = ui.file_dialog_result("hosts_import_json") {
        match std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|s| import_presets_json(&s))
        {
            Ok(imported) => {
                let mut added = 0usize;
                for mut p_item in imported {
                    p_item.meta.id = svc::store::generate_preset_id();
                    p_item.meta.enabled = false;
                    state.hosts.draft.push(p_item);
                    added += 1;
                }
                state.toast(
                    ToastKind::Success,
                    t_args(MsgKey::HostsToastImported, &[&added.to_string()]),
                );
                apply_immediately_if_direct(state);
            }
            Err(err) => state.toast(ToastKind::Error, err),
        }
    }

    let mut cfg = cfg_map(|c| c.hosts.clone());
    let mut cfg_changed = false;
    let mut request_close = false;
    let mut req_acl: Option<bool> = None;

    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);
    let mut drawn = false;

    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui
            .sheet("hosts_settings_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        if drawer_header(ui, p, crate::t_str(MsgKey::FeatureSettings)) {
                            request_close = true;
                        }

                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .py(12.0)
                            .pr(10.0)
                            .body(|ui| {
                                ui.column()
                                    .w_fill()
                                    .gap(10.0)
                                    .body(|ui| {
                                        // Card 1: Write & Merge
                                        sheet_card(ui, p, crate::t_str(MsgKey::HostsSettingsWriteGroup), |ui| {
                                            let mode_desc = t_pub(match cfg.write_mode {
                                                HostsWriteMode::Append => MsgKey::HostsSettingsAppendDesc,
                                                HostsWriteMode::Overwrite => MsgKey::HostsSettingsOverwriteDesc,
                                            });
                                            setting_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::HostsSettingsWriteMode),
                                                Some(&mode_desc),
                                                false,
                                                |ui| {
                                                    let prev = cfg.write_mode;
                                                    let _ = segmented_choice(
                                                        ui,
                                                        p,
                                                        &mut cfg.write_mode,
                                                        &[
                                                            (
                                                                HostsWriteMode::Append,
                                                                crate::t_str(
                                                                    MsgKey::HostsSettingsAppend,
                                                                ),
                                                            ),
                                                            (
                                                                HostsWriteMode::Overwrite,
                                                                crate::t_str(
                                                                    MsgKey::HostsSettingsOverwrite,
                                                                ),
                                                            ),
                                                        ],
                                                    );
                                                    if cfg.write_mode != prev {
                                                        cfg_changed = true;
                                                    }
                                                },
                                            );
                                            row_divider(ui, p);
                                            if setting_switch_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::HostsSettingsDedup),
                                                Some(crate::t_str(MsgKey::HostsSettingsDedupDesc)),
                                                false,
                                                &mut cfg.remove_duplicate,
                                                None,
                                            ) {
                                                cfg_changed = true;
                                            }
                                        });

                                        // Card 2: Remote & DoH
                                        sheet_card(ui, p, crate::t_str(MsgKey::HostsSettingsRemoteGroup), |ui| {
                                            if setting_switch_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::HostsSettingsRefreshStart),
                                                Some(crate::t_str(MsgKey::HostsSettingsRefreshStartDesc)),
                                                false,
                                                &mut cfg.refresh_on_startup,
                                                None,
                                            ) {
                                                cfg_changed = true;
                                            }
                                            row_divider(ui, p);

                                            let providers = [
                                                DohProviderId::AliDns,
                                                DohProviderId::Dnspod,
                                                DohProviderId::Cloudflare,
                                                DohProviderId::Google,
                                                DohProviderId::Custom,
                                            ];
                                            let custom_lbl = t_pub(MsgKey::HostsSettingsDohCustom);
                                            let labels: Vec<&str> = vec![
                                                BUILTIN_DOH_PROVIDERS[0].label,
                                                BUILTIN_DOH_PROVIDERS[1].label,
                                                BUILTIN_DOH_PROVIDERS[2].label,
                                                BUILTIN_DOH_PROVIDERS[3].label,
                                                custom_lbl.as_str(),
                                            ];
                                            let cur_idx = providers
                                                .iter()
                                                .position(|&x| x == cfg.doh_provider)
                                                .unwrap_or(0);
                                            setting_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::HostsSettingsDohProvider),
                                                Some(crate::t_str(MsgKey::HostsSettingsDohDesc)),
                                                false,
                                                |ui| {
                                                    if let Some(next) = select_index(
                                                        ui,
                                                        cur_idx,
                                                        &labels,
                                                        Sizing::Fixed(W_CTRL_LG),
                                                        false,
                                                        None,
                                                    ) {
                                                        cfg.doh_provider = providers[next];
                                                        cfg_changed = true;
                                                    }
                                                },
                                            );
                                            if cfg.doh_provider == DohProviderId::Custom {
                                                ui.column().w_fill().pt(6.0).body(|ui| {
                                                    if ui
                                                        .text_input(&mut cfg.doh_custom_url)
                                                        .mono()
                                                        .small()
                                                        .w_fill()
                                                        .placeholder("https://doh.example.com/resolve?name={domain}&type=A")
                                                        .changed()
                                                    {
                                                        cfg_changed = true;
                                                    }
                                                });
                                            }
                                        });

                                        // Card 3: Permissions & Data
                                        sheet_card(ui, p, crate::t_str(MsgKey::HostsSettingsPermGroup), |ui| {
                                            let perm_desc = t_pub(if state.hosts.can_write_directly {
                                                MsgKey::HostsSettingsPermDirectDesc
                                            } else {
                                                MsgKey::HostsSettingsPermUacDesc
                                            });
                                            let perm_btn = t_pub(if state.hosts.can_write_directly {
                                                MsgKey::HostsSettingsRevokeBtn
                                            } else {
                                                MsgKey::HostsSettingsGrantBtn
                                            });
                                            setting_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::HostsSettingsPermLabel),
                                                Some(&perm_desc),
                                                false,
                                                |ui| {
                                                    if ui
                                                        .button(&perm_btn)
                                                        .small()
                                                        .tooltip(&perm_desc)
                                                        .disabled(state.hosts.op_busy)
                                                        .clicked()
                                                    {
                                                        req_acl =
                                                            Some(!state.hosts.can_write_directly);
                                                    }
                                                },
                                            );
                                            row_divider(ui, p);
                                            ui.row().w_fill().pt(6.0).gap(6.0).body(|ui| {
                                                if ui
                                                    .button(t_pub(MsgKey::HostsSettingsOpenDir))
                                                    .small()
                                                    .clicked()
                                                {
                                                    svc::open_system_hosts_dir(&cfg.custom_hosts_path);
                                                }
                                                if ui
                                                    .button(t_pub(MsgKey::HostsSettingsExport))
                                                    .small()
                                                    .clicked()
                                                {
                                                    crate::ui::prepare_file_dialog(ui, state);
                                                    ui.show_file_dialog(
                                                        "hosts_export_json",
                                                        cpui::FileDialog::save_file()
                                                            .file_name("candykit-hosts.json")
                                                            .filter("JSON", &["json"]),
                                                    );
                                                }
                                                if ui
                                                    .button(t_pub(MsgKey::HostsSettingsImport))
                                                    .small()
                                                    .clicked()
                                                {
                                                    crate::ui::prepare_file_dialog(ui, state);
                                                    ui.show_file_dialog(
                                                        "hosts_import_json",
                                                        cpui::FileDialog::open_file()
                                                            .filter("JSON", &["json"]),
                                                    );
                                                }
                                            });
                                        });

                                        // Card 4: Optional Post-Apply Command
                                        sheet_card(ui, p, crate::t_str(MsgKey::HostsSettingsAdvGroup), |ui| {
                                            ui.text(crate::t_str(MsgKey::HostsSettingsAdvHint))
                                                .text_size(FS_META)
                                                .text_color(p.text3);
                                            if ui
                                                .text_input(&mut cfg.post_apply_cmd)
                                                .mono()
                                                .small()
                                                .w_fill()
                                                .placeholder(crate::t_str(MsgKey::HostsSettingsPostCmdPh))
                                                .changed()
                                            {
                                                cfg_changed = true;
                                            }
                                        });
                                    });
                            });

                        row_divider(ui, p);
                        ui.row()
                            .w_fill()
                            .pt(10.0)
                            .justify_end()
                            .body(|ui| {
                                if ui.button(crate::t_str(MsgKey::BtnClose)).primary().small().clicked() {
                                    request_close = true;
                                }
                            });
                    });
                });
            });
    });

    if cfg_changed {
        let next_cfg = cfg.clone();
        if let Err(err) = crate::edit_config(|c| c.hosts = next_cfg) {
            state.toast(ToastKind::Error, err);
        }
    }
    if let Some(grant) = req_acl {
        spawn_acl_change(state, grant);
    }
    if request_close {
        state.hosts.settings_drawer_closing = true;
        state.close_dialog_queue.push("hosts_settings_drawer");
    }
    if !drawn && state.hosts.settings_drawer_closing {
        state.hosts.settings_drawer_open = false;
        state.hosts.settings_drawer_closing = false;
    }
}

// ============================================================================
// 2. History Backups Drawer (404px right sheet)
// ============================================================================

pub fn render_history_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.hosts.history_drawer_open {
        return;
    }
    if ui.dialog_dismissed("hosts_history_drawer") {
        state.hosts.history_drawer_closing = true;
    }

    let limit = cfg_map(|c| c.hosts.history_limit);
    let mut request_close = false;
    let mut restore_content: Option<(String, String)> = None;
    let mut clear_custom_req = false;
    let mut restore_baseline_req = false;

    let baseline_content = state
        .hosts
        .draft
        .iter()
        .find(|p| p.meta.source == HostsSourceKind::SystemBase)
        .map(|p| p.content.clone());
    let has_enabled_custom = state
        .hosts
        .draft
        .iter()
        .any(|p| p.meta.source != HostsSourceKind::SystemBase && p.meta.enabled);
    let op_busy = state.hosts.op_busy;

    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);
    let mut drawn = false;

    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui
            .sheet("hosts_history_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        if drawer_header(ui, p, crate::t_str(MsgKey::HostsHistoryTitle)) {
                            request_close = true;
                        }

                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .py(12.0)
                            .pr(10.0)
                            .body(|ui| {
                                ui.column().w_fill().gap(10.0).body(|ui| {
                                    // Pinned System Original Backup card (kept permanently)
                                    if let Some(ref base_txt) = baseline_content {
                                        let base_cnt =
                                            core_hosts::validate_hosts_text(base_txt).mapping_count;
                                        let base_preview: String =
                                            base_txt.lines().take(5).collect::<Vec<_>>().join("\n");
                                        sheet_card(ui, p, "", |ui| {
                                            ui.column().w_fill().gap(2.0).body(|ui| {
                                                ui.row().w_fill().items_center().gap(6.0).body(
                                                    |ui| {
                                                        ui.text(crate::t_str(MsgKey::HostsSystemBackup))
                                                            .text_size(FS_CTRL)
                                                            .font_semibold()
                                                            .text_color(p.text1);
                                                        pill_tag(
                                                            ui,
                                                            p,
                                                            crate::t_str(MsgKey::HostsHistoryPermanent),
                                                            TagTone::Primary,
                                                        );
                                                    },
                                                );
                                                ui.text(t_args(
                                                    MsgKey::HostsHistoryBaselineSub,
                                                    &[&base_cnt.to_string()],
                                                ))
                                                .text_size(FS_META)
                                                .tabular_nums(true)
                                                .text_color(p.text3);
                                            });
                                            ui.column()
                                                .w_fill()
                                                .p(8.0)
                                                .rounded(R_CTRL)
                                                .bg(p.l0)
                                                .border(1.0, p.outline)
                                                .body(|ui| {
                                                    ui.text(&base_preview)
                                                        .mono()
                                                        .text_size(FS_META)
                                                        .text_color(p.text2);
                                                });
                                            ui.row().w_fill().justify_end().gap(6.0).body(|ui| {
                                                let mut clear_btn = ui
                                                    .button(t_pub(MsgKey::HostsHistoryClearCustom))
                                                    .outline()
                                                    .small();
                                                if !has_enabled_custom || op_busy {
                                                    clear_btn = clear_btn.disabled(true);
                                                }
                                                if clear_btn.clicked() {
                                                    clear_custom_req = true;
                                                }
                                                let mut restore_btn = ui
                                                    .button(t_pub(
                                                        MsgKey::HostsHistoryRestoreBaseline,
                                                    ))
                                                    .small();
                                                if op_busy {
                                                    restore_btn = restore_btn.disabled(true);
                                                }
                                                if restore_btn.clicked() {
                                                    restore_baseline_req = true;
                                                }
                                            });
                                        });
                                    }

                                    if state.hosts.history.is_empty() {
                                        ui.column().w_fill().py(14.0).items_center().body(|ui| {
                                            ui.text(crate::t_str(MsgKey::HostsHistoryEmpty))
                                                .text_size(FS_CTRL)
                                                .text_color(p.text3);
                                        });
                                    } else {
                                        for h in &state.hosts.history {
                                            let preview: String = h
                                                .content
                                                .lines()
                                                .take(5)
                                                .collect::<Vec<_>>()
                                                .join("\n");
                                            sheet_card(ui, p, "", |ui| {
                                                ui.row()
                                                    .w_fill()
                                                    .justify_between()
                                                    .items_center()
                                                    .gap(8.0)
                                                    .body(|ui| {
                                                        ui.column().w(Sizing::FILL).gap(2.0).body(
                                                            |ui| {
                                                                ui.text(&h.label)
                                                                    .text_size(FS_CTRL)
                                                                    .font_semibold()
                                                                    .text_color(p.text1)
                                                                    .truncate();
                                                                ui.text(format!(
                                                                    "{} · {}",
                                                                    format_ts_short(
                                                                        h.created_at_ms
                                                                    ),
                                                                    t_args(
                                                                        MsgKey::HostsBadgeActiveCnt,
                                                                        &[&h.mapping_count
                                                                            .to_string()]
                                                                    )
                                                                ))
                                                                .text_size(FS_META)
                                                                .tabular_nums(true)
                                                                .text_color(p.text3);
                                                            },
                                                        );
                                                        if ui
                                                            .button(t_pub(
                                                                MsgKey::HostsHistoryRestore,
                                                            ))
                                                            .small()
                                                            .clicked()
                                                        {
                                                            restore_content = Some((
                                                                h.label.clone(),
                                                                h.content.clone(),
                                                            ));
                                                        }
                                                    });
                                                ui.column()
                                                    .w_fill()
                                                    .p(8.0)
                                                    .rounded(R_CTRL)
                                                    .bg(p.l0)
                                                    .border(1.0, p.outline)
                                                    .body(|ui| {
                                                        ui.text(&preview)
                                                            .mono()
                                                            .text_size(FS_META)
                                                            .text_color(p.text2);
                                                    });
                                            });
                                        }
                                    }
                                });
                            });

                        row_divider(ui, p);
                        ui.row()
                            .w_fill()
                            .pt(10.0)
                            .justify_between()
                            .items_center()
                            .body(|ui| {
                                ui.text(t_args(MsgKey::HostsHistoryHint, &[&limit.to_string()]))
                                    .text_size(FS_META)
                                    .text_color(p.text3)
                                    .truncate();
                                if ui
                                    .button(t_pub(MsgKey::BtnClose))
                                    .outline()
                                    .small()
                                    .clicked()
                                {
                                    request_close = true;
                                }
                            });
                    });
                });
            });
    });

    if clear_custom_req {
        for item in &mut state.hosts.draft {
            if item.meta.source != HostsSourceKind::SystemBase {
                item.meta.enabled = false;
            }
        }
        state.hosts.selected_id = None;
        if state.hosts.can_write_directly {
            apply_immediately_if_direct(state);
        } else {
            state.toast(ToastKind::Info, t_pub(MsgKey::HostsToastClearedCustom));
        }
        request_close = true;
    } else if restore_baseline_req {
        state.hosts.selected_id = None;
        spawn_restore_baseline(state);
        request_close = true;
    } else if let Some((label, content)) = restore_content {
        // Restore snapshot into a new local draft preset so user reviews before applying.
        let id = svc::store::generate_preset_id();
        for item in &mut state.hosts.draft {
            if item.meta.id != SYSTEM_PRESET_ID {
                item.meta.enabled = false;
            }
        }
        state.hosts.draft.push(HostsPreset {
            meta: core_hosts::HostsPresetMeta {
                id: id.clone(),
                title: format!("{label} ({})", t_pub(MsgKey::HostsHistoryRestore)),
                source: HostsSourceKind::Local,
                group: HostsGroupKind::Addon,
                enabled: true,
                ..Default::default()
            },
            content: core_hosts::strip_managed_block(&content),
        });
        state.hosts.selected_id = None;
        apply_immediately_if_direct(state);
        request_close = true;
    }

    if request_close {
        state.hosts.history_drawer_closing = true;
        state.close_dialog_queue.push("hosts_history_drawer");
    }
    if !drawn && state.hosts.history_drawer_closing {
        state.hosts.history_drawer_open = false;
        state.hosts.history_drawer_closing = false;
    }
}

// ============================================================================
// 3. Independent Trash Drawer (404px right sheet)
// ============================================================================

pub fn render_trash_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.hosts.trash_drawer_open {
        return;
    }
    if ui.dialog_dismissed("hosts_trash_drawer") {
        state.hosts.trash_drawer_closing = true;
    }

    let mut request_close = false;
    let mut restore_tid: Option<String> = None;
    let mut purge_tid: Option<String> = None;
    let mut open_empty_confirm = false;

    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);
    let mut drawn = false;

    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui
            .sheet("hosts_trash_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        if drawer_header(ui, p, crate::t_str(MsgKey::HostsTrashTitle)) {
                            request_close = true;
                        }

                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .py(12.0)
                            .pr(10.0)
                            .body(|ui| {
                                ui.column().w_fill().gap(10.0).body(|ui| {
                                    if state.hosts.trash.is_empty() {
                                        ui.column().w_fill().py(48.0).items_center().body(|ui| {
                                            ui.text(crate::t_str(MsgKey::HostsTrashEmpty))
                                                .text_size(FS_CTRL)
                                                .text_color(p.text3);
                                        });
                                    } else {
                                        for item in &state.hosts.trash {
                                            let preview: String = item
                                                .preset
                                                .content
                                                .lines()
                                                .take(4)
                                                .collect::<Vec<_>>()
                                                .join("\n");
                                            sheet_card(ui, p, "", |ui| {
                                                ui.row()
                                                    .w_fill()
                                                    .justify_between()
                                                    .items_center()
                                                    .gap(8.0)
                                                    .body(|ui| {
                                                        ui.column().w(Sizing::FILL).gap(2.0).body(
                                                            |ui| {
                                                                ui.text(&item.preset.meta.title)
                                                                    .text_size(FS_CTRL)
                                                                    .font_semibold()
                                                                    .text_color(p.text1)
                                                                    .truncate();
                                                                ui.text(format_ts_short(
                                                                    item.deleted_at_ms,
                                                                ))
                                                                .text_size(FS_META)
                                                                .tabular_nums(true)
                                                                .text_color(p.text3);
                                                            },
                                                        );
                                                        ui.row().items_center().gap(4.0).body(
                                                            |ui| {
                                                                if ui
                                                                    .button(t_pub(
                                                                        MsgKey::HostsTrashRestore,
                                                                    ))
                                                                    .small()
                                                                    .clicked()
                                                                {
                                                                    restore_tid =
                                                                        Some(item.trash_id.clone());
                                                                }
                                                                if ui
                                                                    .button("")
                                                                    .ghost()
                                                                    .small()
                                                                    .icon(IconName::Trash)
                                                                    .icon_only()
                                                                    .clicked()
                                                                {
                                                                    purge_tid =
                                                                        Some(item.trash_id.clone());
                                                                }
                                                            },
                                                        );
                                                    });
                                                if !preview.is_empty() {
                                                    ui.column()
                                                        .w_fill()
                                                        .p(8.0)
                                                        .rounded(R_CTRL)
                                                        .bg(p.l0)
                                                        .border(1.0, p.outline)
                                                        .body(|ui| {
                                                            ui.text(&preview)
                                                                .mono()
                                                                .text_size(FS_META)
                                                                .text_color(p.text2);
                                                        });
                                                }
                                            });
                                        }
                                    }
                                });
                            });

                        row_divider(ui, p);
                        ui.row()
                            .w_fill()
                            .pt(10.0)
                            .justify_between()
                            .items_center()
                            .gap(8.0)
                            .body(|ui| {
                                ui.text(crate::t_str(MsgKey::HostsTrashHint))
                                    .text_size(FS_META)
                                    .text_color(p.text3)
                                    .truncate();
                                ui.row().items_center().gap(6.0).body(|ui| {
                                    if !state.hosts.trash.is_empty()
                                        && ui
                                            .button(t_pub(MsgKey::HostsTrashEmptyBtn))
                                            .ghost()
                                            .small()
                                            .clicked()
                                    {
                                        open_empty_confirm = true;
                                    }
                                    if ui
                                        .button(t_pub(MsgKey::BtnClose))
                                        .outline()
                                        .small()
                                        .clicked()
                                    {
                                        request_close = true;
                                    }
                                });
                            });
                    });
                });
            });
    });

    if let Some(tid) = restore_tid
        && let Some(pos) = state.hosts.trash.iter().position(|x| x.trash_id == tid)
    {
        let entry = state.hosts.trash.remove(pos);
        let title = entry.preset.meta.title.clone();
        let id = entry.preset.meta.id.clone();
        state.hosts.draft.push(entry.preset);
        state.hosts.selected_id = Some(id);
        state.toast(
            ToastKind::Success,
            t_args(MsgKey::HostsToastRestored, &[&title]),
        );
        apply_immediately_if_direct(state);
        request_close = true;
    }
    if let Some(tid) = purge_tid {
        state.hosts.trash.retain(|x| x.trash_id != tid);
        state.hosts.committed_trash.retain(|x| x.trash_id != tid);
        let _ = svc::store::save_trash(&state.hosts.committed_trash);
    }
    if open_empty_confirm {
        state.hosts.empty_trash_modal_open = true;
        state.open_dialog_queue.push("hosts_empty_trash_modal");
    }
    if request_close {
        state.hosts.trash_drawer_closing = true;
        state.close_dialog_queue.push("hosts_trash_drawer");
    }
    if !drawn && state.hosts.trash_drawer_closing {
        state.hosts.trash_drawer_open = false;
        state.hosts.trash_drawer_closing = false;
    }
}

// ============================================================================
// 4. Create / Edit Preset Drawer (shared 404px right sheet)
// ============================================================================

pub fn render_preset_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let Some(mut d) = state.hosts.preset_drawer.clone() else {
        return;
    };
    if ui.dialog_dismissed("hosts_preset_drawer") {
        d.closing = true;
    }

    let is_edit = d.editing_id.is_some();
    let title_str = t_pub(if is_edit {
        MsgKey::HostsDrawerEditTitle
    } else {
        MsgKey::HostsDrawerAddTitle
    });
    let save_str = t_pub(if is_edit {
        MsgKey::HostsDrawerSaveEdit
    } else {
        MsgKey::HostsDrawerSaveAdd
    });

    let mut request_close = false;
    let mut request_save = false;

    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);
    let mut drawn = false;

    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui
            .sheet("hosts_preset_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        if drawer_header(ui, p, &title_str) {
                            request_close = true;
                        }

                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .py(12.0)
                            .pr(10.0)
                            .body(|ui| {
                                ui.column().w_fill().gap(10.0).body(|ui| {
                                    sheet_card(ui, p, "", |ui| {
                                        ui.column().w_fill().gap(10.0).body(|ui| {
                                            // Name
                                            ui.column().w_fill().gap(4.0).body(|ui| {
                                                ui.text(crate::t_str(MsgKey::HostsDrawerName))
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text2);
                                                ui.text_input(&mut d.title)
                                                    .small()
                                                    .w_fill()
                                                    .placeholder(crate::t_str(MsgKey::HostsDrawerNamePh));
                                            });

                                            // Source type (creation only)
                                            if !is_edit {
                                                ui.column().w_fill().gap(4.0).body(|ui| {
                                                    ui.text(crate::t_str(MsgKey::HostsDrawerSource))
                                                        .text_size(FS_SUB)
                                                        .text_color(p.text2);
                                                    let _ = segmented_choice(
                                                        ui,
                                                        p,
                                                        &mut d.source,
                                                        &[
                                                            (
                                                                HostsSourceKind::Local,
                                                                crate::t_str(MsgKey::HostsSrcLocal),
                                                            ),
                                                            (
                                                                HostsSourceKind::RemoteUrl,
                                                                crate::t_str(
                                                                    MsgKey::HostsSrcRemote,
                                                                ),
                                                            ),
                                                            (
                                                                HostsSourceKind::DohDomains,
                                                                crate::t_str(MsgKey::HostsSrcDoh),
                                                            ),
                                                        ],
                                                    );
                                                });
                                            }

                                            // Remote URL fields
                                            if d.source == HostsSourceKind::RemoteUrl {
                                                ui.column().w_fill().gap(4.0).body(|ui| {
                                                    ui.text(crate::t_str(MsgKey::HostsDrawerUrl))
                                                        .text_size(FS_SUB)
                                                        .text_color(p.text2);
                                                    ui.text_input(&mut d.url)
                                                        .mono()
                                                        .small()
                                                        .w_fill()
                                                        .placeholder(
                                                            "https://raw.hellogithub.com/hosts",
                                                        );
                                                });
                                                let intervals = [
                                                    HostsRefreshInterval::Manual,
                                                    HostsRefreshInterval::Hours1,
                                                    HostsRefreshInterval::Hours6,
                                                    HostsRefreshInterval::Hours24,
                                                ];
                                                let l0 = t_pub(MsgKey::HostsIntervalManual);
                                                let l1 = t_pub(MsgKey::HostsInterval1h);
                                                let l2 = t_pub(MsgKey::HostsInterval6h);
                                                let l3 = t_pub(MsgKey::HostsInterval24h);
                                                let refs = [
                                                    l0.as_str(),
                                                    l1.as_str(),
                                                    l2.as_str(),
                                                    l3.as_str(),
                                                ];
                                                let cur = intervals
                                                    .iter()
                                                    .position(|&x| x == d.refresh_interval)
                                                    .unwrap_or(2);
                                                setting_row(
                                                    ui,
                                                    p,
                                                    crate::t_str(MsgKey::HostsDrawerInterval),
                                                    None,
                                                    false,
                                                    |ui| {
                                                        if let Some(next) = select_index(
                                                            ui,
                                                            cur,
                                                            &refs,
                                                            Sizing::Fixed(W_CTRL_SM),
                                                            false,
                                                            None,
                                                        ) {
                                                            d.refresh_interval = intervals[next];
                                                        }
                                                    },
                                                );
                                            }

                                            // DoH domains list
                                            if d.source == HostsSourceKind::DohDomains {
                                                ui.column().w_fill().gap(4.0).body(|ui| {
                                                    ui.text(crate::t_str(MsgKey::HostsDrawerDomains))
                                                        .text_size(FS_SUB)
                                                        .text_color(p.text2);
                                                    ui.textarea(&mut d.domains_text)
                                                        .mono()
                                                        .multiline(4)
                                                        .w_fill()
                                                        .placeholder("github.com");
                                                    ui.text(crate::t_str(MsgKey::HostsDrawerDomainsHint))
                                                        .text_size(FS_META)
                                                        .text_color(p.text3);
                                                });
                                            }

                                            // Group selection
                                            ui.column().w_fill().gap(4.0).body(|ui| {
                                                ui.text(crate::t_str(MsgKey::HostsDrawerGroup))
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text2);
                                                let _ = segmented_choice(
                                                    ui,
                                                    p,
                                                    &mut d.group,
                                                    &[
                                                        (
                                                            HostsGroupKind::Addon,
                                                            crate::t_str(MsgKey::HostsGroupAddon),
                                                        ),
                                                        (
                                                            HostsGroupKind::Env,
                                                            crate::t_str(MsgKey::HostsGroupEnv),
                                                        ),
                                                    ],
                                                );
                                                let group_desc = t_pub(match d.group {
                                                    HostsGroupKind::Env => {
                                                        MsgKey::HostsGroupEnvDesc
                                                    }
                                                    HostsGroupKind::Addon
                                                    | HostsGroupKind::Base => {
                                                        MsgKey::HostsGroupAddonDesc
                                                    }
                                                });
                                                ui.text(&group_desc)
                                                    .text_size(FS_META)
                                                    .text_color(p.text3);
                                            });
                                        });
                                    });
                                });
                            });

                        if let Some(ref err) = d.error {
                            drawer_error_dock(ui, err);
                        }
                        row_divider(ui, p);
                        ui.row()
                            .w_fill()
                            .pt(10.0)
                            .justify_end()
                            .gap(8.0)
                            .body(|ui| {
                                if ui
                                    .button(t_pub(MsgKey::CommonCancel))
                                    .outline()
                                    .small()
                                    .clicked()
                                {
                                    request_close = true;
                                }
                                if ui.button(&save_str).primary().small().clicked() {
                                    request_save = true;
                                }
                            });
                    });
                });
            });
    });

    let mut auto_refresh_id: Option<String> = None;

    if request_save {
        let trimmed_title = d.title.trim().to_string();
        let trimmed_url = d.url.trim();
        let valid_url = trimmed_url.starts_with("http://") || trimmed_url.starts_with("https://");
        let parsed_domains: Vec<&str> = d
            .domains_text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let valid_domains = !parsed_domains.is_empty()
            && parsed_domains
                .iter()
                .all(|dom| core_hosts::is_valid_domain(dom));

        if trimmed_title.is_empty() {
            d.error = Some(t_pub(MsgKey::HostsErrNameRequired));
        } else if d.source == HostsSourceKind::RemoteUrl && !valid_url {
            d.error = Some(t_pub(MsgKey::HostsErrUrlInvalid));
        } else if d.source == HostsSourceKind::DohDomains && !valid_domains {
            d.error = Some(t_pub(MsgKey::HostsErrDomainsInvalid));
        } else {
            d.error = None;
            if let Some(ref edit_id) = d.editing_id {
                if let Some(target) = state.hosts.draft.iter_mut().find(|x| x.meta.id == *edit_id) {
                    target.meta.title = trimmed_title;
                    target.meta.group = d.group;
                    if target.meta.source == HostsSourceKind::RemoteUrl {
                        target.meta.url = d.url.trim().to_string();
                        target.meta.refresh_interval = d.refresh_interval;
                    } else if target.meta.source == HostsSourceKind::DohDomains {
                        let new_domains: Vec<DomainResolveItem> = d
                            .domains_text
                            .lines()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(|dom| {
                                target
                                    .meta
                                    .domains
                                    .iter()
                                    .find(|old| old.domain.eq_ignore_ascii_case(dom))
                                    .cloned()
                                    .unwrap_or(DomainResolveItem {
                                        domain: dom.to_string(),
                                        ip: String::new(),
                                        status: DomainResolveStatus::Failed,
                                        updated_at_ms: None,
                                        last_error: None,
                                    })
                            })
                            .collect();
                        target.meta.domains = new_domains;
                        auto_refresh_id = Some(edit_id.clone());
                    }
                    let enabled_now = target.meta.enabled;
                    if enabled_now && d.group == HostsGroupKind::Env {
                        for other in &mut state.hosts.draft {
                            if other.meta.id != *edit_id && other.meta.group == HostsGroupKind::Env
                            {
                                other.meta.enabled = false;
                            }
                        }
                    }
                }
            } else {
                let id = svc::store::generate_preset_id();
                let domains: Vec<DomainResolveItem> = if d.source == HostsSourceKind::DohDomains {
                    d.domains_text
                        .lines()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|dom| DomainResolveItem {
                            domain: dom.to_string(),
                            ip: String::new(),
                            status: DomainResolveStatus::Failed,
                            updated_at_ms: None,
                            last_error: None,
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                if d.group == HostsGroupKind::Env {
                    for other in &mut state.hosts.draft {
                        if other.meta.group == HostsGroupKind::Env {
                            other.meta.enabled = false;
                        }
                    }
                }
                let initial_content = String::new();
                if matches!(
                    d.source,
                    HostsSourceKind::RemoteUrl | HostsSourceKind::DohDomains
                ) {
                    auto_refresh_id = Some(id.clone());
                }
                state.hosts.draft.push(HostsPreset {
                    meta: core_hosts::HostsPresetMeta {
                        id: id.clone(),
                        title: trimmed_title,
                        source: d.source,
                        group: d.group,
                        enabled: true,
                        url: d.url.trim().to_string(),
                        refresh_interval: d.refresh_interval,
                        domains,
                        ..Default::default()
                    },
                    content: initial_content,
                });
                state.hosts.selected_id = Some(id);
            }
            request_close = true;
            if auto_refresh_id.is_none() {
                apply_immediately_if_direct(state);
            }
        }
    }

    if request_close {
        d.closing = true;
        state.close_dialog_queue.push("hosts_preset_drawer");
    }
    if !drawn && d.closing {
        state.hosts.preset_drawer = None;
    } else {
        state.hosts.preset_drawer = Some(d);
    }

    if let Some(id) = auto_refresh_id {
        spawn_refresh(state, Some(id));
    }
}

// ============================================================================
// 5. UAC Apply Confirmation Modal (with optional single-file ACL checkbox)
// ============================================================================

pub fn render_apply_modal(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.hosts.apply_modal_open {
        return;
    }
    if ui.dialog_dismissed("hosts_apply_modal") {
        state.hosts.apply_modal_open = false;
        return;
    }

    let pending_cnt = state.hosts.pending_count();
    let custom_path = cfg_map(|c| c.hosts.custom_hosts_path.clone());
    let target_str = svc::io::system_hosts_path(&custom_path)
        .to_string_lossy()
        .into_owned();
    let mut confirm = false;
    let mut cancel = false;

    ui.dialog("hosts_apply_modal").body(|ui| {
        ui.column().w_fill().gap(12.0).body(|ui| {
            ui.text(crate::t_str(MsgKey::HostsUacTitle))
                .text_size(FS_MODAL)
                .font_semibold()
                .text_color(p.text1);
            ui.text(t_args(MsgKey::HostsUacDesc, &[&pending_cnt.to_string()]))
                .text_size(FS_CTRL)
                .text_color(p.text2);
            ui.column()
                .w_fill()
                .px(10.0)
                .py(8.0)
                .rounded(R_MENU)
                .bg(p.l0)
                .border(1.0, p.outline)
                .body(|ui| {
                    ui.text(&target_str)
                        .mono()
                        .text_size(FS_META)
                        .text_color(p.text3)
                        .truncate();
                });
            ui.column().w_fill().gap(3.0).body(|ui| {
                ui.checkbox(
                    &mut state.hosts.apply_grant_check,
                    t_pub(MsgKey::HostsUacGrantCheck),
                );
                ui.text(crate::t_str(MsgKey::HostsUacGrantHint))
                    .text_size(FS_META)
                    .text_color(p.text3);
            });
            ui.row().w_fill().pt(2.0).justify_end().gap(8.0).body(|ui| {
                if ui
                    .button(t_pub(MsgKey::CommonCancel))
                    .outline()
                    .small()
                    .clicked()
                {
                    cancel = true;
                }
                if ui
                    .button(t_pub(MsgKey::CtxmUacConfirm))
                    .primary()
                    .small()
                    .clicked()
                {
                    confirm = true;
                }
            });
        });
    });

    if cancel {
        state.hosts.apply_modal_open = false;
        state.close_dialog_queue.push("hosts_apply_modal");
    } else if confirm {
        let grant = state.hosts.apply_grant_check;
        state.hosts.apply_modal_open = false;
        state.close_dialog_queue.push("hosts_apply_modal");
        spawn_apply(state, grant, None);
    }
}

// ============================================================================
// 6. Empty Trash Destructive Confirmation Modal
// ============================================================================

pub fn render_empty_trash_modal(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.hosts.empty_trash_modal_open {
        return;
    }
    if ui.dialog_dismissed("hosts_empty_trash_modal") {
        state.hosts.empty_trash_modal_open = false;
        return;
    }

    let mut confirm = false;
    let mut cancel = false;

    ui.dialog("hosts_empty_trash_modal").body(|ui| {
        ui.column().w_fill().gap(12.0).body(|ui| {
            ui.text(crate::t_str(MsgKey::HostsTrashEmptyBtn))
                .text_size(FS_MODAL)
                .font_semibold()
                .text_color(p.text1);
            ui.text(crate::t_str(MsgKey::HostsTrashConfirmDesc))
                .text_size(FS_CTRL)
                .text_color(p.text2);
            ui.row().w_fill().pt(2.0).justify_end().gap(8.0).body(|ui| {
                if ui
                    .button(t_pub(MsgKey::CommonCancel))
                    .outline()
                    .small()
                    .clicked()
                {
                    cancel = true;
                }
                if ui
                    .button(t_pub(MsgKey::HostsTrashEmptyBtn))
                    .danger()
                    .small()
                    .clicked()
                {
                    confirm = true;
                }
            });
        });
    });

    if cancel {
        state.hosts.empty_trash_modal_open = false;
        state.close_dialog_queue.push("hosts_empty_trash_modal");
    } else if confirm {
        state.hosts.empty_trash_modal_open = false;
        state.close_dialog_queue.push("hosts_empty_trash_modal");
        state.hosts.trash.clear();
        state.hosts.committed_trash.clear();
        let _ = svc::store::save_trash(&state.hosts.committed_trash);
        state.toast(ToastKind::Info, t_pub(MsgKey::HostsToastTrashEmptied));
    }
}

fn format_ts_short(ms: i64) -> String {
    let secs = (ms / 1000).max(0);
    let now_secs = (svc::store::now_ms() / 1000).max(0);
    let diff = now_secs.saturating_sub(secs);
    if diff < 60 {
        return "<1m".into();
    }
    if diff < 3600 {
        return format!("{}m", diff / 60);
    }
    if diff < 86400 {
        return format!("{}h", diff / 3600);
    }
    format!("{}d", diff / 86400)
}
