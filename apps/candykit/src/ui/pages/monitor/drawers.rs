//! Right-side `404px` drawers for Project Updates:
//! - `render_add_drawer`: Unified single-layer Add / Edit drawer — top switch between
//!   **Scan Local** (Skills & Plugins / npm Global / Installed Apps) and **Add Manually**
//!   (GitHub Repo or npm Package, optional local EXE/folder binding, prerelease & commit switches).
//! - `render_detail_drawer`: Action-first detail drawer — version summary, primary update/download
//!   actions, release notes / commits / Well-Known suite list, and collapsible local path & fingerprint.

use super::*;

use crate::ui::widgets::{
    drawer_error_dock, drawer_header, drawer_header_with, drawer_kv_group, drawer_kv_row,
    text_display_cols,
};

// ============================================================================
// Drawer 1: Add / Edit Project (404px)
// ============================================================================

pub fn render_add_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if ui.dialog_dismissed("monitor_add_drawer")
        && let Some(d) = state.monitor.add_drawer.as_mut()
        && !d.closing
    {
        if d.is_dirty() {
            ui.open_dialog("monitor_add_drawer");
            state.open_confirm(ConfirmModal::DiscardMonitorAddDrawer);
            return;
        }
        d.closing = true;
    }

    // Consume browse file/folder dialog results
    if let Some([path]) = ui.file_dialog_result("monitor_browse_exe")
        && let Some(d) = state.monitor.add_drawer.as_mut()
    {
        d.local_path = path.to_string_lossy().to_string();
        d.error = None;
    }
    if let Some([path]) = ui.file_dialog_result("monitor_browse_dir")
        && let Some(d) = state.monitor.add_drawer.as_mut()
    {
        d.local_path = path.to_string_lossy().to_string();
        d.error = None;
    }

    let Some(mut draft) = state.monitor.add_drawer.clone() else {
        return;
    };

    // Live local version detection when path or target_kind changes
    if draft.target_kind != TargetKind::WatchOnly
        && (draft.local_path != draft.last_probed_path
            || draft.target_kind != draft.last_probed_kind)
    {
        draft.detected = detector::detect_local_target(draft.target_kind, &draft.local_path);
        draft.last_probed_path = draft.local_path.clone();
        draft.last_probed_kind = draft.target_kind;
        if draft.source_kind == SourceKind::GitHub {
            let can_autofill = draft.repo_input.trim().is_empty() || draft.repo_auto_filled;
            if let Some((o, r)) = &draft.detected.github_slug {
                if can_autofill {
                    draft.repo_input = format!("{o}/{r}");
                    draft.repo_auto_filled = true;
                }
                draft.suggesting = false;
                draft.suggestions.clear();
            } else if draft.editing_id.is_none() && can_autofill {
                let query = draft
                    .detected
                    .search_hint
                    .clone()
                    .or_else(|| draft.detected.display_name.clone())
                    .filter(|s| s.trim().len() >= 2)
                    .unwrap_or_default();
                if !query.is_empty() && query != draft.last_suggested_query {
                    if draft.repo_auto_filled {
                        draft.repo_input.clear();
                    }
                    draft.last_suggested_query = query.clone();
                    draft.suggesting = true;
                    draft.suggestions.clear();
                    start_repo_suggest(query);
                }
            }
        } else if draft.source_kind == SourceKind::Npm
            && draft.npm_input.trim().is_empty()
            && let Some(hint) = draft
                .detected
                .search_hint
                .as_deref()
                .or(draft.detected.display_name.as_deref())
            && core_mon::is_valid_npm_package_name(hint)
        {
            draft.npm_input = hint.to_string();
        }
    }

    let is_edit = draft.editing_id.is_some();
    if is_edit {
        draft.add_mode = MonitorAddMode::Manual;
    }
    if !is_edit && draft.add_mode == MonitorAddMode::Scan && state.monitor.ai_scan_modal.is_none() {
        start_local_scan(state);
    }

    let title = t_pub(if is_edit {
        MsgKey::MonitorDrawerEditTitle
    } else {
        MsgKey::MonitorDrawerAddTitle
    });

    let mut request_close = false;
    let mut browse_exe = false;
    let mut browse_dir = false;
    let mut apply_plugin_fix = false;
    let mut submit_req = false;
    let mut import_scan_req = false;
    let mut select_all_scan_req = false;
    let mut clear_sel_scan_req = false;
    let mut pick_single_from_scan: Option<(TargetKind, String, Option<String>)> = None;
    let mut start_scan_on_switch = false;

    let mut scan_modal = state.monitor.ai_scan_modal.take();

    let drawn = crate::ui::widgets::right_drawer(ui, p, "monitor_add_drawer", 404.0, |ui| {
        // Drawer header
        if drawer_header(ui, p, &title) {
            request_close = true;
        }

        // Single-layer mode switch in Add mode (Scan Local | Add Manually) — zero nested modals
        if !is_edit {
            let prev_mode = draft.add_mode;
            ui.row().w_fill().pt(10.0).body(|ui| {
                let _ = segmented_choice(
                    ui,
                    p,
                    &mut draft.add_mode,
                    &[
                        (
                            MonitorAddMode::Scan,
                            crate::t_str(MsgKey::MonitorAddTabScan),
                        ),
                        (
                            MonitorAddMode::Manual,
                            crate::t_str(MsgKey::MonitorAddTabManual),
                        ),
                    ],
                );
            });
            if draft.add_mode != prev_mode
                && draft.add_mode == MonitorAddMode::Scan
                && scan_modal.is_none()
            {
                start_scan_on_switch = true;
            }
        }

        if !is_edit && draft.add_mode == MonitorAddMode::Scan {
            // Unified 3-group local scan view (Skills & Plugins -> npm Global -> Installed Apps)
            if let Some(m) = scan_modal.as_mut() {
                if m.scanning {
                    ui.column()
                        .w_fill()
                        .h(Sizing::FILL)
                        .justify_center()
                        .items_center()
                        .gap(10.0)
                        .body(|ui| {
                            ui.spinner().size(20.0);
                            ui.text(crate::t_str(MsgKey::MonitorAiScanScanning))
                                .text_size(FS_CTRL)
                                .text_color(p.text2);
                        });
                } else {
                    let has_any_scan_item =
                        !m.items.is_empty() || !m.npm_items.is_empty() || !m.apps.is_empty();
                    if has_any_scan_item {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(6.0)
                            .pt(10.0)
                            .body(|ui| {
                                crate::ui::widgets::search_input(
                                    ui,
                                    &mut m.query,
                                    crate::t_str(MsgKey::MonitorAiScanSearchPh),
                                    Sizing::FILL,
                                );
                                if ghost_accent_btn(
                                    ui,
                                    p,
                                    crate::t_str(MsgKey::MonitorAiScanSelectAll),
                                    None,
                                ) {
                                    select_all_scan_req = true;
                                }
                                if ghost_accent_btn(
                                    ui,
                                    p,
                                    crate::t_str(MsgKey::MonitorAiScanClearSel),
                                    None,
                                ) {
                                    clear_sel_scan_req = true;
                                }
                            });
                    }

                    let q_low = m.query.trim().to_ascii_lowercase();
                    let matches_q = |name: &str, extra: Option<&str>, sub: Option<&str>| -> bool {
                        if q_low.is_empty() {
                            return true;
                        }
                        name.to_ascii_lowercase().contains(&q_low)
                            || extra.is_some_and(|e| e.to_ascii_lowercase().contains(&q_low))
                            || sub.is_some_and(|s| s.to_ascii_lowercase().contains(&q_low))
                    };

                    #[allow(clippy::too_many_arguments)]
                    fn render_inline_scan_row(
                        ui: &mut Ui<'_>,
                        p: &CandyPalette,
                        selected: &mut bool,
                        already_tracked: bool,
                        display_name: &str,
                        tool_badge: Option<&str>,
                        version: Option<&str>,
                        subtitle: Option<&str>,
                        on_pick: impl FnOnce() -> Option<(TargetKind, String, Option<String>)>,
                        pick_single: &mut Option<(TargetKind, String, Option<String>)>,
                    ) {
                        let disabled = already_tracked || subtitle.is_none();
                        let mut row = ui
                            .row()
                            .w_fill()
                            .items_center()
                            .gap(8.0)
                            .bg(p.l0)
                            .border(1.0, p.outline)
                            .rounded(R_CTRL)
                            .px(9.0)
                            .py(7.0);
                        if !disabled {
                            row = row.row_interactive(p);
                        }
                        let prev_sel = *selected;
                        let row_resp = row.body_with_response(|ui| {
                            let mut cb = ui.checkbox(selected, "");
                            if disabled {
                                cb = cb.disabled(true);
                            }
                            drop(cb);

                            ui.column().w(Sizing::FILL).gap(2.0).body(|ui| {
                                ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                    crate::ui::widgets::truncated_text(
                                        ui,
                                        display_name,
                                        FS_CTRL,
                                        p.text1,
                                        true,
                                        false,
                                        16,
                                    );
                                    if let Some(badge) = tool_badge {
                                        pill_tag(ui, p, badge, TagTone::Neutral);
                                    }
                                    if let Some(v) = version {
                                        ui.text(v)
                                            .text_size(FS_META)
                                            .tabular_nums(true)
                                            .text_color(p.text3);
                                    }
                                });
                                if let Some(sub) = subtitle {
                                    crate::ui::widgets::truncated_text(
                                        ui, sub, FS_META, p.text3, false, false, 22,
                                    );
                                } else {
                                    ui.text(crate::t_str(MsgKey::MonitorAiScanNoRepo))
                                        .text_size(FS_META)
                                        .text_color(p.warning);
                                }
                            });

                            if already_tracked {
                                pill_tag(
                                    ui,
                                    p,
                                    crate::t_str(MsgKey::MonitorAiScanTracked),
                                    TagTone::Neutral,
                                );
                            } else if subtitle.is_none()
                                && ui
                                    .button(crate::t_str(MsgKey::MonitorAiScanPickOne))
                                    .small()
                                    .clicked()
                                && let Some(picked) = on_pick()
                            {
                                *pick_single = Some(picked);
                            }
                        });
                        if !disabled && row_resp.clicked() && *selected == prev_sel {
                            *selected = !*selected;
                        }
                    }

                    ui.scroll()
                        .w_fill()
                        .h(Sizing::FILL)
                        .py(10.0)
                        .pr(10.0)
                        .body(|ui| {
                            ui.column().w_fill().gap(10.0).body(|ui| {
                                let mut total_visible = 0usize;

                                // Group 1: Skills & Plugins
                                let ai_indices: Vec<usize> = m
                                    .items
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, item)| {
                                        let sub = scan_addon_subtitle(&item.candidate);
                                        matches_q(
                                            &item.candidate.display_name,
                                            Some(item.candidate.tool_name),
                                            sub.as_deref(),
                                        )
                                    })
                                    .map(|(i, _)| i)
                                    .collect();
                                if !ai_indices.is_empty() {
                                    total_visible += ai_indices.len();
                                    let hdr = format!(
                                        "{} ({})",
                                        t_pub(MsgKey::MonitorAiScanTabAi),
                                        ai_indices.len()
                                    );
                                    ui.column().w_fill().gap(6.0).body(|ui| {
                                        ui.text(&hdr)
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text3);
                                        for idx in ai_indices {
                                            let item = &mut m.items[idx];
                                            let sub = scan_addon_subtitle(&item.candidate);
                                            let dir = item
                                                .candidate
                                                .install_dir
                                                .to_string_lossy()
                                                .to_string();
                                            render_inline_scan_row(
                                                ui,
                                                p,
                                                &mut item.selected,
                                                item.already_tracked,
                                                &item.candidate.display_name,
                                                Some(item.candidate.tool_name),
                                                item.candidate.version.as_deref(),
                                                sub.as_deref(),
                                                || Some((TargetKind::Directory, dir, None)),
                                                &mut pick_single_from_scan,
                                            );
                                        }
                                    });
                                }

                                // Group 2: npm Global Packages
                                let npm_indices: Vec<usize> = m
                                    .npm_items
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, item)| {
                                        let sub = format!(
                                            "registry.npmjs.org · {}",
                                            item.candidate.manager
                                        );
                                        matches_q(
                                            &item.candidate.package_name,
                                            Some(item.candidate.manager),
                                            Some(&sub),
                                        )
                                    })
                                    .map(|(i, _)| i)
                                    .collect();
                                if !npm_indices.is_empty() {
                                    total_visible += npm_indices.len();
                                    let hdr = format!(
                                        "{} ({})",
                                        t_pub(MsgKey::MonitorAiScanTabNpm),
                                        npm_indices.len()
                                    );
                                    ui.column().w_fill().gap(6.0).body(|ui| {
                                        ui.text(&hdr)
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text3);
                                        for idx in npm_indices {
                                            let item = &mut m.npm_items[idx];
                                            let sub = format!(
                                                "registry.npmjs.org · {}",
                                                item.candidate.manager
                                            );
                                            render_inline_scan_row(
                                                ui,
                                                p,
                                                &mut item.selected,
                                                item.already_tracked,
                                                &item.candidate.package_name,
                                                Some(item.candidate.manager),
                                                Some(&item.candidate.version),
                                                Some(&sub),
                                                || None,
                                                &mut pick_single_from_scan,
                                            );
                                        }
                                    });
                                }

                                // Group 3: Installed Apps
                                let app_indices: Vec<usize> = m
                                    .apps
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, item)| {
                                        let slug_str = item
                                            .candidate
                                            .github_slug
                                            .as_ref()
                                            .map(|(o, r)| format!("{o}/{r}"));
                                        matches_q(
                                            &item.candidate.display_name,
                                            None,
                                            slug_str.as_deref(),
                                        )
                                    })
                                    .map(|(i, _)| i)
                                    .collect();
                                if !app_indices.is_empty() {
                                    total_visible += app_indices.len();
                                    let hdr = format!(
                                        "{} ({})",
                                        t_pub(MsgKey::MonitorAiScanTabApps),
                                        app_indices.len()
                                    );
                                    ui.column().w_fill().gap(6.0).body(|ui| {
                                        ui.text(&hdr)
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text3);
                                        for idx in app_indices {
                                            let item = &mut m.apps[idx];
                                            let slug_str = item
                                                .candidate
                                                .github_slug
                                                .as_ref()
                                                .map(|(o, r)| format!("{o}/{r}"));
                                            let exe = item.candidate.exe_path.clone();
                                            let dir = item.candidate.install_dir.clone();
                                            let name = item.candidate.display_name.clone();
                                            render_inline_scan_row(
                                                ui,
                                                p,
                                                &mut item.selected,
                                                item.already_tracked,
                                                &item.candidate.display_name,
                                                None,
                                                item.candidate.version.as_deref(),
                                                slug_str.as_deref(),
                                                || {
                                                    exe.map(|e| {
                                                        (TargetKind::Exe, e, Some(name.clone()))
                                                    })
                                                    .or_else(|| {
                                                        dir.map(|d| {
                                                            (TargetKind::Directory, d, Some(name))
                                                        })
                                                    })
                                                },
                                                &mut pick_single_from_scan,
                                            );
                                        }
                                    });
                                }

                                if total_visible == 0 {
                                    ui.column().w_fill().py(40.0).items_center().body(|ui| {
                                        ui.empty(crate::t_str(if q_low.is_empty() {
                                            MsgKey::MonitorAiScanEmpty
                                        } else {
                                            MsgKey::MonitorNoMatch
                                        }))
                                        .icon(IconName::Search);
                                    });
                                }
                            });
                        });
                }

                let selected_cnt = count_selected_scan_items(m);
                ui.separator();
                ui.row()
                    .w_fill()
                    .justify_end()
                    .items_center()
                    .gap(8.0)
                    .pt(10.0)
                    .body(|ui| {
                        if ui
                            .button(t_pub(MsgKey::CommonCancel))
                            .outline()
                            .small()
                            .clicked()
                        {
                            request_close = true;
                        }
                        if ui
                            .button(t_args(
                                MsgKey::MonitorAiScanImportBtn,
                                &[&selected_cnt.to_string()],
                            ))
                            .primary()
                            .small()
                            .disabled(selected_cnt == 0)
                            .clicked()
                            && selected_cnt > 0
                        {
                            import_scan_req = true;
                        }
                    });
            }
        } else {
            // Manual Add / Edit mode: Remote Target FIRST, Local Target SECOND
            ui.scroll()
                .w_fill()
                .h(Sizing::FILL)
                .py(12.0)
                .pr(10.0)
                .gap(12.0)
                .body(|ui| {
                    ui.column().w_fill().gap(12.0).body(|ui| {
                        // Card 1: Update Source (Add mode only; editing keeps existing source)
                        if !is_edit {
                            sheet_card(ui, p, crate::t_str(MsgKey::MonitorSrcSection), |ui| {
                                let prev_src = draft.source_kind;
                                let _ = segmented_choice(
                                    ui,
                                    p,
                                    &mut draft.source_kind,
                                    &[
                                        (
                                            SourceKind::GitHub,
                                            crate::t_str(MsgKey::MonitorSrcGithub),
                                        ),
                                        (SourceKind::Npm, crate::t_str(MsgKey::MonitorSrcNpm)),
                                    ],
                                );
                                if draft.source_kind != prev_src {
                                    draft.error = None;
                                    if draft.source_kind == SourceKind::Npm
                                        && draft.target_kind == TargetKind::Exe
                                    {
                                        draft.target_kind = TargetKind::Directory;
                                    }
                                }
                                ui.text(crate::t_str(if draft.source_kind == SourceKind::Npm {
                                    MsgKey::MonitorSrcNpmHint
                                } else {
                                    MsgKey::MonitorSrcGithubHint
                                }))
                                .text_size(FS_META)
                                .text_color(p.text3);
                            });
                        }

                        // Card 2: Remote Target (npm package OR GitHub Repository) — comes BEFORE local path
                        if draft.source_kind == SourceKind::Npm {
                            sheet_card(ui, p, crate::t_str(MsgKey::MonitorSrcNpm), |ui| {
                                ui.column().w_fill().gap(5.0).body(|ui| {
                                    ui.text(crate::t_str(MsgKey::MonitorSrcNpmPkgLabel))
                                        .text_size(FS_SUB)
                                        .font_medium()
                                        .text_color(p.text2);
                                    ui.text_input(&mut draft.npm_input)
                                        .placeholder(crate::t_str(MsgKey::MonitorSrcNpmPkgPh))
                                        .small()
                                        .w_fill()
                                        .reject_multiline_paste();
                                });

                                ui.column().w_fill().gap(5.0).body(|ui| {
                                    ui.text(crate::t_str(MsgKey::MonitorNameLabel))
                                        .text_size(FS_SUB)
                                        .font_medium()
                                        .text_color(p.text2);
                                    ui.text_input(&mut draft.note_name)
                                        .placeholder(crate::t_str(MsgKey::MonitorNamePh))
                                        .small()
                                        .w_fill()
                                        .reject_multiline_paste();
                                });
                            });
                        } else {
                            sheet_card(ui, p, crate::t_str(MsgKey::MonitorSecRepo), |ui| {
                                ui.column().w_fill().gap(5.0).body(|ui| {
                                    ui.row()
                                        .w_fill()
                                        .justify_between()
                                        .items_center()
                                        .body(|ui| {
                                            ui.text(crate::t_str(MsgKey::MonitorRepoLabel))
                                                .text_size(FS_SUB)
                                                .font_medium()
                                                .text_color(p.text2);
                                            ui.text(crate::t_str(MsgKey::MonitorRepoHint))
                                                .text_size(FS_META)
                                                .text_color(p.text3);
                                        });
                                    let before_repo = draft.repo_input.clone();
                                    ui.text_input(&mut draft.repo_input)
                                        .placeholder(crate::t_str(MsgKey::MonitorRepoPh))
                                        .small()
                                        .w_fill()
                                        .reject_multiline_paste();
                                    if draft.repo_input != before_repo {
                                        draft.repo_auto_filled = false;
                                    }

                                    if draft.suggesting {
                                        ui.row().w_fill().items_center().gap(6.0).pt(2.0).body(
                                            |ui| {
                                                ui.spinner().size(12.0);
                                                ui.text(crate::t_str(MsgKey::MonitorSuggesting))
                                                    .text_size(FS_META)
                                                    .text_color(p.text3);
                                            },
                                        );
                                    } else if !draft.suggestions.is_empty() {
                                        let mut picked_slug: Option<String> = None;
                                        ui.column().w_fill().gap(4.0).pt(2.0).body(|ui| {
                                            ui.text(crate::t_str(MsgKey::MonitorSuggestLabel))
                                                .text_size(FS_META)
                                                .text_color(p.text3);
                                            for sug in &draft.suggestions {
                                                let is_cur = draft
                                                    .repo_input
                                                    .trim()
                                                    .eq_ignore_ascii_case(&sug.full_name);
                                                let border_col =
                                                    if is_cur { p.primary } else { p.outline };
                                                let bg_col =
                                                    if is_cur { p.primary_container } else { p.l0 };
                                                let resp = ui
                                                    .column()
                                                    .w_fill()
                                                    .gap(1.0)
                                                    .bg(bg_col)
                                                    .border(1.0, border_col)
                                                    .rounded(R_CTRL)
                                                    .px(8.0)
                                                    .py(5.0)
                                                    .hover(|s| s.bg(p.row_hover))
                                                    .active(|s| s.bg(p.row_active))
                                                    .body_with_response(|ui| {
                                                        ui.row()
                                                            .w_fill()
                                                            .justify_between()
                                                            .items_center()
                                                            .gap(6.0)
                                                            .body(|ui| {
                                                                let mut n_el = ui
                                                                    .text(&sug.full_name)
                                                                    .w(Sizing::FILL)
                                                                    .text_size(FS_SUB)
                                                                    .font_medium()
                                                                    .text_color(p.text1)
                                                                    .truncate();
                                                                if text_display_cols(&sug.full_name)
                                                                    >= 16
                                                                {
                                                                    n_el = n_el
                                                                        .tooltip(&sug.full_name);
                                                                }
                                                                drop(n_el);
                                                                ui.text(format_stars(sug.stars))
                                                                    .text_size(FS_META)
                                                                    .tabular_nums(true)
                                                                    .text_color(p.text3);
                                                            });
                                                        if let Some(desc) = &sug.description {
                                                            let mut d_el = ui
                                                                .text(desc)
                                                                .w_fill()
                                                                .text_size(FS_META)
                                                                .text_color(p.text3)
                                                                .truncate();
                                                            if text_display_cols(desc) >= 20 {
                                                                d_el = d_el.tooltip(desc);
                                                            }
                                                            drop(d_el);
                                                        }
                                                    });
                                                if resp.clicked() {
                                                    picked_slug = Some(sug.full_name.clone());
                                                }
                                            }
                                        });
                                        if let Some(slug) = picked_slug {
                                            draft.repo_input = slug;
                                            draft.error = None;
                                        }
                                    }
                                });

                                ui.column().w_fill().gap(5.0).body(|ui| {
                                    ui.text(crate::t_str(MsgKey::MonitorNameLabel))
                                        .text_size(FS_SUB)
                                        .font_medium()
                                        .text_color(p.text2);
                                    ui.text_input(&mut draft.note_name)
                                        .placeholder(crate::t_str(MsgKey::MonitorNamePh))
                                        .small()
                                        .w_fill()
                                        .reject_multiline_paste();
                                });

                                ui.row()
                                    .w_fill()
                                    .justify_between()
                                    .items_center()
                                    .gap(10.0)
                                    .body(|ui| {
                                        ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                                            ui.text(crate::t_str(MsgKey::MonitorPreTitle))
                                                .text_size(FS_CTRL)
                                                .font_medium()
                                                .text_color(p.text1);
                                            ui.text(crate::t_str(MsgKey::MonitorPreSub))
                                                .text_size(FS_META)
                                                .text_color(p.text3);
                                        });
                                        ui.switch(&mut draft.include_prerelease, "");
                                    });

                                if draft.target_kind == TargetKind::Directory
                                    && (draft.detected.git_commit.is_some()
                                        || draft.detected.source == VersionSource::GitHead)
                                {
                                    ui.row()
                                        .w_fill()
                                        .justify_between()
                                        .items_center()
                                        .gap(10.0)
                                        .body(|ui| {
                                            ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                                                ui.text(t_pub(MsgKey::MonitorGitCommitTitle))
                                                    .text_size(FS_CTRL)
                                                    .font_medium()
                                                    .text_color(p.text1);
                                                ui.text(t_pub(MsgKey::MonitorGitCommitSub))
                                                    .text_size(FS_META)
                                                    .text_color(p.text3);
                                            });
                                            ui.switch(&mut draft.track_commits_fallback, "");
                                        });
                                }
                            });
                        }

                        // Card 3: Local Target & Version Detection
                        sheet_card(ui, p, crate::t_str(MsgKey::MonitorSecLocal), |ui| {
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .body(|ui| {
                                    if draft.source_kind == SourceKind::Npm {
                                        let _ = segmented_choice(
                                            ui,
                                            p,
                                            &mut draft.target_kind,
                                            &[
                                                (
                                                    TargetKind::Directory,
                                                    crate::t_str(MsgKey::MonitorModeDir),
                                                ),
                                                (
                                                    TargetKind::WatchOnly,
                                                    crate::t_str(MsgKey::MonitorModeWatch),
                                                ),
                                            ],
                                        );
                                    } else {
                                        let _ = segmented_choice(
                                            ui,
                                            p,
                                            &mut draft.target_kind,
                                            &[
                                                (
                                                    TargetKind::Exe,
                                                    crate::t_str(MsgKey::MonitorModeExe),
                                                ),
                                                (
                                                    TargetKind::Directory,
                                                    crate::t_str(MsgKey::MonitorModeDir),
                                                ),
                                                (
                                                    TargetKind::WatchOnly,
                                                    crate::t_str(MsgKey::MonitorModeWatch),
                                                ),
                                            ],
                                        );
                                    }
                                });

                            if draft.target_kind != TargetKind::WatchOnly {
                                ui.column().w_fill().gap(5.0).body(|ui| {
                                    ui.text(t_pub(if draft.target_kind == TargetKind::Exe {
                                        MsgKey::MonitorPathExeLabel
                                    } else {
                                        MsgKey::MonitorPathDirLabel
                                    }))
                                    .text_size(FS_SUB)
                                    .font_medium()
                                    .text_color(p.text2);

                                    ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                        ui.text_input(&mut draft.local_path)
                                            .reject_multiline_paste()
                                            .placeholder(t_pub(
                                                if draft.target_kind == TargetKind::Exe {
                                                    MsgKey::MonitorPathExePh
                                                } else {
                                                    MsgKey::MonitorPathDirPh
                                                },
                                            ))
                                            .small()
                                            .w(Sizing::FILL);
                                        if ui.button(t_pub(MsgKey::BtnBrowse)).small().clicked() {
                                            if draft.target_kind == TargetKind::Exe {
                                                browse_exe = true;
                                            } else {
                                                browse_dir = true;
                                            }
                                        }
                                    });
                                });

                                if draft.detected.plugin_data_correction.is_some() {
                                    ui.column()
                                        .w_fill()
                                        .bg(p.warning_bg)
                                        .border(1.0, p.warning.alpha(0.35))
                                        .rounded(R_ROW)
                                        .px(10.0)
                                        .py(8.0)
                                        .gap(6.0)
                                        .body(|ui| {
                                            ui.text(crate::t_str(MsgKey::MonitorPluginDataWarn))
                                                .text_size(FS_SUB)
                                                .text_color(p.warning);
                                            ui.row().body(|ui| {
                                                if ui
                                                    .button(t_pub(MsgKey::MonitorPluginDataFix))
                                                    .small()
                                                    .clicked()
                                                {
                                                    apply_plugin_fix = true;
                                                }
                                            });
                                        });
                                }

                                if !draft.local_path.trim().is_empty() {
                                    let has_det = draft.detected.version.is_some()
                                        || draft.detected.git_commit.is_some();
                                    ui.column()
                                        .w_fill()
                                        .bg(p.l0)
                                        .border(1.0, p.outline)
                                        .rounded(R_ROW)
                                        .px(10.0)
                                        .py(8.0)
                                        .gap(4.0)
                                        .body(|ui| {
                                            ui.row()
                                                .w_fill()
                                                .justify_between()
                                                .items_center()
                                                .body(|ui| {
                                                    ui.text(t_pub(MsgKey::MonitorDetectTitle))
                                                        .text_size(FS_SUB)
                                                        .font_medium()
                                                        .text_color(p.text2);
                                                    if let Some(src) =
                                                        version_source_label(draft.detected.source)
                                                    {
                                                        pill_tag(ui, p, &src, TagTone::Success);
                                                    }
                                                });
                                            if has_det {
                                                drawer_kv_group(ui, |ui| {
                                                    let mut prev = false;
                                                    if let Some(ver) = &draft.detected.version {
                                                        drawer_kv_row(
                                                            ui,
                                                            p,
                                                            &t_pub(MsgKey::MonitorDetectVer),
                                                            ver,
                                                        );
                                                        prev = true;
                                                    }
                                                    if let Some(br) = &draft.detected.git_branch {
                                                        if prev {
                                                            ui.separator();
                                                        }
                                                        let val = match &draft.detected.git_commit {
                                                            Some(sha) => format!(
                                                                "{br} ({})",
                                                                sha.chars()
                                                                    .take(7)
                                                                    .collect::<String>()
                                                            ),
                                                            None => br.clone(),
                                                        };
                                                        drawer_kv_row(
                                                            ui,
                                                            p,
                                                            &t_pub(MsgKey::MonitorDetectBranch),
                                                            &val,
                                                        );
                                                    }
                                                });
                                            } else {
                                                ui.text(crate::t_str(MsgKey::MonitorDetectNone))
                                                    .text_size(FS_SUB)
                                                    .text_color(p.text3);
                                            }
                                        });
                                }

                                ui.row()
                                    .w_fill()
                                    .justify_between()
                                    .items_center()
                                    .gap(10.0)
                                    .body(|ui| {
                                        ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                                            ui.text(t_pub(MsgKey::MonitorManualVerTitle))
                                                .text_size(FS_CTRL)
                                                .font_medium()
                                                .text_color(p.text1);
                                            ui.text(t_pub(MsgKey::MonitorManualVerSub))
                                                .text_size(FS_META)
                                                .text_color(p.text3);
                                        });
                                        ui.switch(&mut draft.manual_version_on, "");
                                    });

                                if draft.manual_version_on {
                                    ui.text_input(&mut draft.manual_version)
                                        .placeholder(crate::t_str(MsgKey::MonitorManualVerPh))
                                        .small()
                                        .w_fill()
                                        .reject_multiline_paste();
                                }
                            }
                        });
                    });
                });

            // Docked validation error above footer
            if let Some(err) = &draft.error {
                drawer_error_dock(ui, err);
            }

            ui.separator();
            ui.row()
                .w_fill()
                .justify_end()
                .items_center()
                .gap(8.0)
                .pt(10.0)
                .body(|ui| {
                    if ui
                        .button(t_pub(MsgKey::CommonCancel))
                        .outline()
                        .small()
                        .clicked()
                    {
                        request_close = true;
                    }
                    if ui
                        .button(t_pub(MsgKey::MonitorBtnSaveCheck))
                        .primary()
                        .small()
                        .clicked()
                    {
                        submit_req = true;
                    }
                });
        }
    });

    if let Some(m) = scan_modal.as_mut() {
        if select_all_scan_req {
            let q_low = m.query.trim().to_ascii_lowercase();
            let matches_q = |name: &str, extra: Option<&str>, sub: Option<&str>| -> bool {
                if q_low.is_empty() {
                    return true;
                }
                name.to_ascii_lowercase().contains(&q_low)
                    || extra.is_some_and(|e| e.to_ascii_lowercase().contains(&q_low))
                    || sub.is_some_and(|s| s.to_ascii_lowercase().contains(&q_low))
            };
            for it in &mut m.items {
                if !it.already_tracked
                    && (it.candidate.source_kind == SourceKind::Skill
                        || it.candidate.github_slug.is_some())
                {
                    let slug = it
                        .candidate
                        .github_slug
                        .as_ref()
                        .map(|(o, r)| format!("{o}/{r}"))
                        .or_else(|| it.candidate.skill_source_url.clone());
                    if matches_q(
                        &it.candidate.display_name,
                        Some(it.candidate.tool_name),
                        slug.as_deref(),
                    ) {
                        it.selected = true;
                    }
                }
            }
            for it in &mut m.npm_items {
                if !it.already_tracked
                    && matches_q(
                        &it.candidate.package_name,
                        Some(it.candidate.manager),
                        Some(&it.candidate.version),
                    )
                {
                    it.selected = true;
                }
            }
            for it in &mut m.apps {
                if !it.already_tracked && it.candidate.github_slug.is_some() {
                    let slug = it
                        .candidate
                        .github_slug
                        .as_ref()
                        .map(|(o, r)| format!("{o}/{r}"));
                    if matches_q(
                        &it.candidate.display_name,
                        it.candidate.version.as_deref(),
                        slug.as_deref(),
                    ) {
                        it.selected = true;
                    }
                }
            }
        }
        if clear_sel_scan_req {
            for it in &mut m.items {
                it.selected = false;
            }
            for it in &mut m.npm_items {
                it.selected = false;
            }
            for it in &mut m.apps {
                it.selected = false;
            }
        }
    }
    state.monitor.ai_scan_modal = scan_modal;

    if start_scan_on_switch {
        start_local_scan(state);
    }

    if let Some((kind, path_str, note_hint)) = pick_single_from_scan {
        draft.add_mode = MonitorAddMode::Manual;
        draft.source_kind = SourceKind::GitHub;
        draft.target_kind = kind;
        draft.local_path = path_str;
        draft.last_probed_path.clear();
        draft.last_suggested_query.clear();
        draft.suggestions.clear();
        draft.repo_input.clear();
        draft.repo_auto_filled = false;
        if let Some(n) = note_hint
            && draft.note_name.trim().is_empty()
        {
            draft.note_name = n;
        }
        draft.error = None;
    }

    if import_scan_req && let Some(m) = state.monitor.ai_scan_modal.take() {
        let added = import_selected_scan_items(state, &m);
        draft.closing = true;
        ui.close_dialog("monitor_add_drawer");
        if let Err(err) = super::save_ui_store(state) {
            state.toast(ToastKind::Error, err);
        } else if added > 0 {
            state.monitor.frozen_order = None;
            state.toast(
                ToastKind::Success,
                t_args(MsgKey::MonitorAiScanImported, &[&added.to_string()]),
            );
            start_check_all(state);
        }
    }

    if apply_plugin_fix && let Some(fixed) = draft.detected.plugin_data_correction.clone() {
        draft.local_path = fixed.to_string_lossy().to_string();
        draft.target_kind = TargetKind::Directory;
        draft.last_probed_path.clear();
        draft.error = None;
    }

    if browse_exe {
        crate::ui::prepare_file_dialog(ui, state);
        let dlg = FileDialog::open_file()
            .title(t_pub(MsgKey::MonitorBrowseExeTitle))
            .filter(t_pub(MsgKey::MonitorFilterExe), &["exe"])
            .filter(t_pub(MsgKey::MonitorFilterAllFiles), &["*"]);
        ui.show_file_dialog("monitor_browse_exe", dlg);
    }
    if browse_dir {
        crate::ui::prepare_file_dialog(ui, state);
        let dlg = FileDialog::open_folder().title(t_pub(MsgKey::MonitorBrowseDirTitle));
        ui.show_file_dialog("monitor_browse_dir", dlg);
    }

    if submit_req {
        if draft.source_kind == SourceKind::Npm {
            let pkg = draft.npm_input.trim().to_string();
            if draft.target_kind != TargetKind::WatchOnly && draft.local_path.trim().is_empty() {
                draft.error = Some(t_pub(MsgKey::MonitorErrPathEmpty));
            } else if !core_mon::is_valid_npm_package_name(&pkg) {
                draft.error = Some(t_pub(MsgKey::MonitorErrNpmInvalid));
            } else {
                let trimmed_path = if draft.target_kind == TargetKind::WatchOnly {
                    String::new()
                } else {
                    draft.local_path.trim().trim_matches('"').to_string()
                };
                let dup = state.monitor.store.repos.iter().any(|r| {
                    draft.editing_id.as_deref() != Some(r.id.as_str())
                        && r.is_npm()
                        && r.effective_npm_package()
                            .is_some_and(|p| p.eq_ignore_ascii_case(&pkg))
                });
                if dup {
                    draft.error = Some(t_pub(MsgKey::MonitorErrNpmDup));
                } else {
                    let detected = if draft.target_kind == TargetKind::WatchOnly {
                        detector::DetectedLocalInfo::default()
                    } else {
                        detector::detect_local_target(draft.target_kind, &trimmed_path)
                    };
                    let manual_note = draft.note_name.trim();
                    let (note_name, auto_note) = if !manual_note.is_empty() {
                        (Some(manual_note.to_string()), false)
                    } else {
                        (Some(pkg.clone()), true)
                    };
                    let manual_ver =
                        if draft.manual_version_on && !draft.manual_version.trim().is_empty() {
                            Some(draft.manual_version.trim().to_string())
                        } else {
                            None
                        };
                    let saved_id = if let Some(edit_id) = draft.editing_id.clone() {
                        let mut final_id = edit_id.clone();
                        let desired_id = format!("npm:{}", pkg.to_ascii_lowercase());
                        let can_rekey = desired_id != edit_id
                            && !state.monitor.store.repos.iter().any(|r| r.id == desired_id);
                        if let Some(existing) = state
                            .monitor
                            .store
                            .repos
                            .iter_mut()
                            .find(|r| r.id == edit_id)
                        {
                            let pkg_changed = existing
                                .effective_npm_package()
                                .is_none_or(|p| !p.eq_ignore_ascii_case(&pkg));
                            if pkg_changed && can_rekey {
                                existing.id = desired_id.clone();
                                final_id = desired_id;
                            }
                            existing.npm_package = Some(pkg.clone());
                            existing.repo = pkg;
                            existing.note_name = note_name;
                            existing.auto_note = auto_note;
                            existing.target_kind = draft.target_kind;
                            existing.local_path = trimmed_path;
                            existing.manual_version = manual_ver;
                            existing.detected_version = detected.version;
                            existing.detected_source = detected.source;
                            if pkg_changed {
                                if final_id != edit_id {
                                    state.monitor.store.snapshots.remove(&edit_id);
                                } else if let Some(snap) =
                                    state.monitor.store.snapshots.get_mut(&edit_id)
                                {
                                    snap.etag = None;
                                    snap.latest_release = None;
                                }
                            }
                        }
                        if state.monitor.detail_id.as_deref() == Some(edit_id.as_str()) {
                            state.monitor.detail_id = Some(final_id.clone());
                        }
                        state.monitor.frozen_order = None;
                        final_id
                    } else {
                        let now = service::now_unix_secs();
                        let base_id = format!("npm:{}", pkg.to_ascii_lowercase());
                        let new_id = if state.monitor.store.repos.iter().any(|r| r.id == base_id) {
                            format!("{base_id}:{now}")
                        } else {
                            base_id
                        };
                        let tracked = TrackedRepo {
                            id: new_id.clone(),
                            source_kind: SourceKind::Npm,
                            repo: pkg.clone(),
                            npm_package: Some(pkg),
                            note_name,
                            auto_note,
                            target_kind: draft.target_kind,
                            local_path: trimmed_path,
                            manual_version: manual_ver,
                            added_at: now,
                            detected_version: detected.version,
                            detected_source: detected.source,
                            ..TrackedRepo::default()
                        };
                        state.monitor.store.repos.push(tracked);
                        state.monitor.frozen_order = None;
                        new_id
                    };

                    if let Err(err) = super::save_ui_store(state) {
                        if draft.editing_id.is_some() {
                            draft.editing_id = Some(saved_id);
                        }
                        draft.error = Some(err);
                    } else {
                        draft.closing = true;
                        ui.close_dialog("monitor_add_drawer");
                        state.monitor.add_drawer = Some(draft);
                        start_check_one(state, saved_id);
                        return;
                    }
                }
            }
        } else {
            let parsed_slug = core_mon::parse_github_repo_slug(&draft.repo_input);
            if draft.target_kind != TargetKind::WatchOnly && draft.local_path.trim().is_empty() {
                draft.error = Some(t_pub(MsgKey::MonitorErrPathEmpty));
            } else if let Some((owner, repo_name)) = parsed_slug {
                let trimmed_path = if draft.target_kind == TargetKind::WatchOnly {
                    String::new()
                } else {
                    draft.local_path.trim().trim_matches('"').to_string()
                };

                let dup = state.monitor.store.repos.iter().any(|r| {
                    draft.editing_id.as_deref() != Some(r.id.as_str())
                        && r.owner.eq_ignore_ascii_case(&owner)
                        && r.repo.eq_ignore_ascii_case(&repo_name)
                        && r.local_path.eq_ignore_ascii_case(&trimmed_path)
                });

                if dup {
                    draft.error = Some(t_pub(MsgKey::MonitorErrRepoDup));
                } else {
                    let detected = if draft.target_kind == TargetKind::WatchOnly {
                        detector::DetectedLocalInfo::default()
                    } else {
                        detector::detect_local_target(draft.target_kind, &trimmed_path)
                    };

                    let manual_note = draft.note_name.trim();
                    let (note_name, auto_note) = if !manual_note.is_empty() {
                        (Some(manual_note.to_string()), false)
                    } else if let Some(auto_n) = detected.display_name.clone() {
                        (Some(auto_n), true)
                    } else {
                        (None, false)
                    };

                    let manual_ver =
                        if draft.manual_version_on && !draft.manual_version.trim().is_empty() {
                            Some(draft.manual_version.trim().to_string())
                        } else {
                            None
                        };

                    let saved_id = if let Some(edit_id) = draft.editing_id.clone() {
                        if let Some(existing) = state
                            .monitor
                            .store
                            .repos
                            .iter_mut()
                            .find(|r| r.id == edit_id)
                        {
                            let pre_changed =
                                existing.include_prerelease != draft.include_prerelease;
                            let slug_changed = !existing.owner.eq_ignore_ascii_case(&owner)
                                || !existing.repo.eq_ignore_ascii_case(&repo_name);
                            existing.owner = owner;
                            existing.repo = repo_name;
                            existing.note_name = note_name;
                            existing.auto_note = auto_note;
                            existing.target_kind = draft.target_kind;
                            existing.local_path = trimmed_path;
                            existing.manual_version = manual_ver;
                            existing.include_prerelease = draft.include_prerelease;
                            existing.track_commits_fallback = draft.track_commits_fallback;
                            existing.detected_version = detected.version;
                            existing.detected_source = detected.source;
                            existing.detected_commit = detected.git_commit;
                            existing.detected_branch = detected.git_branch;

                            // Clear release ETag (and any disallowed cached prerelease)
                            // when prerelease flag or repo slug changes!
                            if (pre_changed || slug_changed)
                                && let Some(snap) = state.monitor.store.snapshots.get_mut(&edit_id)
                            {
                                snap.release_page_etag = None;
                                snap.scrub_disallowed_prerelease(draft.include_prerelease);
                                if slug_changed {
                                    snap.etag = None;
                                    snap.commits_etag = None;
                                }
                            }
                        }
                        state.monitor.frozen_order = None;
                        edit_id
                    } else {
                        let now = service::now_unix_secs();
                        let new_id = format!(
                            "local:{now}-{}-{}",
                            owner.to_ascii_lowercase(),
                            repo_name.to_ascii_lowercase()
                        );
                        let tracked = TrackedRepo {
                            id: new_id.clone(),
                            github_id: None,
                            owner,
                            repo: repo_name,
                            note_name,
                            auto_note,
                            target_kind: draft.target_kind,
                            local_path: trimmed_path,
                            manual_version: manual_ver,
                            include_prerelease: draft.include_prerelease,
                            track_commits_fallback: draft.track_commits_fallback,
                            branch: None,
                            pinned_at: None,
                            preferred_asset_pattern: None,
                            added_at: now,
                            detected_version: detected.version,
                            detected_source: detected.source,
                            detected_commit: detected.git_commit,
                            detected_branch: detected.git_branch,
                            ..TrackedRepo::default()
                        };
                        state.monitor.store.repos.push(tracked);
                        state.monitor.frozen_order = None;
                        new_id
                    };

                    if let Err(err) = super::save_ui_store(state) {
                        draft.error = Some(err);
                    } else {
                        draft.closing = true;
                        ui.close_dialog("monitor_add_drawer");
                        state.monitor.add_drawer = Some(draft);
                        start_check_one(state, saved_id);
                        return;
                    }
                }
            } else {
                draft.error = Some(t_pub(MsgKey::MonitorErrRepoInvalid));
            }
        }
    }

    if request_close {
        if draft.is_dirty() {
            state.monitor.add_drawer = Some(draft);
            state.open_confirm(ConfirmModal::DiscardMonitorAddDrawer);
            return;
        }
        draft.closing = true;
        ui.close_dialog("monitor_add_drawer");
    }

    if draft.closing && !drawn {
        state.monitor.add_drawer = None;
    } else {
        state.monitor.add_drawer = Some(draft);
    }
}

// ============================================================================
// Drawer 2: Project Detail (404px)
// ============================================================================

pub fn render_detail_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let Some(detail_id) = state.monitor.detail_id.clone() else {
        return;
    };
    if ui.dialog_dismissed("monitor_detail_drawer") {
        state.monitor.detail_closing = true;
    }

    let Some(repo) = state
        .monitor
        .store
        .repos
        .iter()
        .find(|r| r.id == detail_id)
        .cloned()
    else {
        state.monitor.detail_id = None;
        return;
    };
    let snap = state.monitor.store.snapshots.get(&detail_id).cloned();
    let status = core_mon::compute_status(&repo, snap.as_ref());
    let is_busy = state.monitor.checking
        || state.monitor.checking_single_id.as_deref() == Some(detail_id.as_str());

    if repo.target_kind == TargetKind::Exe && !repo.local_path.is_empty() {
        ensure_exe_icon(state, &repo.local_path);
    }
    let icon_entry = if repo.target_kind == TargetKind::Exe && !repo.local_path.is_empty() {
        state
            .monitor
            .exe_icons
            .get(&repo.local_path.to_ascii_lowercase())
            .cloned()
    } else {
        None
    };

    let mut request_close = false;
    let mut toggle_pin = false;
    let mut open_edit = false;
    let mut recheck = false;
    let mut open_url: Option<String> = None;
    let mut open_local_path: Option<String> = None;
    let mut download_asset_req: Option<(String, String)> = None;
    let mut cancel_download_req = false;
    let mut copy_update_cmd: Option<String> = None;
    let mut run_terminal_update = false;
    const MONITOR_COPY_KEY: &str = "monitor_detail_copy_cmd";
    if ui.take_copy_result(MONITOR_COPY_KEY) == Some(cpui::CopyOutcome::Copied) {
        state.toast(ToastKind::Success, t_pub(MsgKey::MonitorDetailCmdCopied));
    }

    let active_dl_snapshot = state.monitor.active_download.as_ref().map(|dl| {
        (
            dl.repo_id.clone(),
            dl.asset_name.clone(),
            dl.done_bytes.load(Ordering::Relaxed),
            dl.total_bytes.load(Ordering::Relaxed),
        )
    });
    let completed_dls = state.monitor.completed_downloads.clone();
    let accel_prefs = crate::github::accel::current_prefs();
    let accel_rt = crate::github::accel::runtime_snapshot();
    let fastest_mirror = if accel_prefs.enabled {
        crate::github::accel::fastest_available_node(&accel_prefs, &accel_rt)
    } else {
        None
    };

    let drawn = crate::ui::widgets::right_drawer(ui, p, "monitor_detail_drawer", 404.0, |ui| {
        // Header
        if drawer_header_with(ui, p, crate::t_str(MsgKey::MonitorDetailTitle), |ui| {
            let pin_tip = t_pub(if repo.pinned_at.is_some() {
                MsgKey::MonitorBtnUnpin
            } else {
                MsgKey::MonitorBtnPin
            });
            if crate::ui::widgets::pin_toggle_icon_btn(ui, p, repo.pinned_at.is_some(), &pin_tip) {
                toggle_pin = true;
            }
        }) {
            request_close = true;
        }

        ui.scroll()
            .w_fill()
            .h(Sizing::FILL)
            .py(12.0)
            .pr(10.0)
            .gap(12.0)
            .body(|ui| {
                ui.column().w_fill().gap(12.0).body(|ui| {
                    // Summary card
                    sheet_card(ui, p, "", |ui| {
                        ui.row().w_fill().items_center().gap(10.0).body(|ui| {
                            let (bmp, lg, dg) = match &icon_entry {
                                Some((b, l, d)) => (b.as_ref(), *l, *d),
                                None => (None, false, false),
                            };
                            let fallback_icon = match repo.source_kind {
                                SourceKind::Npm => IconName::Terminal,
                                SourceKind::Skill => IconName::Sparkle,
                                SourceKind::GitHub => match repo.target_kind {
                                    TargetKind::Exe => IconName::Terminal,
                                    TargetKind::Directory => IconName::Folder,
                                    TargetKind::WatchOnly => IconName::Globe,
                                },
                            };
                            let style = AppIconStyle::outlined(p, fallback_icon, 34.0, 18.0);
                            render_app_icon(ui, p, bmp, lg, dg, style);

                            ui.column().w(Sizing::FILL).gap(2.0).body(|ui| {
                                let dname = repo.display_name();
                                let mut dn_el = ui
                                    .text(dname)
                                    .w(Sizing::FILL)
                                    .text_size(FS_BODY)
                                    .font_semibold()
                                    .text_color(p.text1)
                                    .truncate();
                                if text_display_cols(dname) >= 14 {
                                    dn_el = dn_el.tooltip(dname);
                                }
                                drop(dn_el);
                                let slug = repo.slug();
                                let mut sl_el = ui
                                    .text(&slug)
                                    .w(Sizing::FILL)
                                    .text_size(FS_SUB)
                                    .text_color(p.text3)
                                    .truncate();
                                if text_display_cols(&slug) >= 16 {
                                    sl_el = sl_el.tooltip(&slug);
                                }
                                drop(sl_el);
                            });
                            let (st_lbl, st_tone) = status_badge(status);
                            pill_tag(ui, p, &st_lbl, st_tone);
                        });

                        // Compact version summary strip (action-first hierarchy: local path tucked at bottom)
                        let ver_summary = format_version_summary(&repo, snap.as_ref(), status);
                        let pub_date = snap.as_ref().and_then(|s| {
                            s.latest_release
                                .as_ref()
                                .and_then(|r| r.effective_time_str())
                                .or(s.last_commit_date.as_deref())
                                .map(format_date_short)
                        });
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .gap(8.0)
                            .bg(p.l0)
                            .rounded(R_CTRL)
                            .px(10.0)
                            .py(7.0)
                            .body(|ui| {
                                ui.text(&ver_summary)
                                    .w(Sizing::FILL)
                                    .text_size(FS_CTRL)
                                    .tabular_nums(true)
                                    .font_medium()
                                    .text_color(if status.is_updatable() {
                                        p.primary
                                    } else {
                                        p.text1
                                    })
                                    .truncate();
                                if let Some(ref d) = pub_date {
                                    ui.text(d)
                                        .text_size(FS_META)
                                        .tabular_nums(true)
                                        .text_color(p.text3);
                                }
                            });

                        if let Some(err) = snap.as_ref().and_then(|s| s.last_error.as_deref()) {
                            ui.alert(format!("{}: {err}", t_pub(MsgKey::MonitorDetailError)))
                                .danger();
                        }
                    });

                    // Non-GitHub sources (npm / Skill): Primary action FIRST, then suite breakdown
                    if repo.is_npm() || repo.is_skill() {
                        if let Some(cmd) = repo.update_command() {
                            sheet_card(ui, p, crate::t_str(MsgKey::MonitorDetailUpdateSec), |ui| {
                                ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                    let btn_lbl = if status.is_updatable() {
                                        t_pub(MsgKey::MonitorDetailRunUpdate)
                                    } else {
                                        t_pub(MsgKey::MonitorDetailRerunUpdate)
                                    };
                                    let mut btn = ui
                                        .button(&btn_lbl)
                                        .small()
                                        .icon(IconName::Terminal)
                                        .w(Sizing::FILL);
                                    if status.is_updatable() {
                                        btn = btn.primary();
                                    } else {
                                        btn = btn.outline();
                                    }
                                    if btn.clicked() {
                                        run_terminal_update = true;
                                    }
                                    if outline_icon_btn(
                                        ui,
                                        IconName::Copy,
                                        crate::t_str(MsgKey::MonitorDetailCopyCmd),
                                        false,
                                    ) {
                                        copy_update_cmd = Some(cmd.clone());
                                    }
                                });
                                crate::ui::widgets::render_mono_path_box(ui, p, &cmd, R_CTRL);
                            });
                        }

                        if repo.is_well_known_suite()
                            && let Some(entries) = snap
                                .as_ref()
                                .map(|s| &s.suite_skills)
                                .filter(|e| !e.is_empty())
                        {
                            let suite_title = t_args(
                                MsgKey::MonitorDetailSuiteList,
                                &[&entries.len().to_string()],
                            );
                            sheet_card(ui, p, &suite_title, |ui| {
                                ui.scroll().w_fill().h(192.0).body(|ui| {
                                    ui.column().w_fill().gap(5.0).body(|ui| {
                                        for entry in entries {
                                            ui.row()
                                                .w_fill()
                                                .justify_between()
                                                .items_center()
                                                .gap(8.0)
                                                .bg(p.l0)
                                                .border(1.0, p.outline)
                                                .rounded(R_CTRL)
                                                .px(9.0)
                                                .py(5.0)
                                                .body(|ui| {
                                                    ui.text(&entry.name)
                                                        .w(Sizing::FILL)
                                                        .text_size(FS_SUB)
                                                        .font_medium()
                                                        .text_color(p.text1)
                                                        .truncate();
                                                    let (lbl, tone) = if entry.updated {
                                                        (
                                                            t_pub(MsgKey::MonitorStatusUpdate),
                                                            TagTone::Primary,
                                                        )
                                                    } else {
                                                        (
                                                            t_pub(MsgKey::MonitorStatusLatest),
                                                            TagTone::Neutral,
                                                        )
                                                    };
                                                    pill_tag(ui, p, &lbl, tone);
                                                });
                                        }
                                    });
                                });
                            });
                        }
                    } else if let Some(rel) = snap.as_ref().and_then(|s| s.latest_release.as_ref())
                    {
                        sheet_card(ui, p, crate::t_str(MsgKey::MonitorDetailAssets), |ui| {
                            if let Some((ref node, ms)) = fastest_mirror {
                                ui.row().w_fill().justify_end().body(|ui| {
                                    let tag = t_args(
                                        MsgKey::MonitorNetFastest,
                                        &[node.host(), &ms.to_string()],
                                    );
                                    pill_tag(ui, p, &tag, TagTone::Success);
                                });
                            }
                            if rel.assets.is_empty() {
                                ui.text(crate::t_str(MsgKey::MonitorDetailAssetsEmpty))
                                    .text_size(FS_SUB)
                                    .text_color(p.text3);
                            } else {
                                let is_x64 = cfg!(target_arch = "x86_64");
                                let sorted = core_mon::sort_windows_assets(
                                    &rel.assets,
                                    repo.preferred_asset_pattern.as_deref(),
                                    is_x64,
                                );
                                for asset in sorted.into_iter().take(6) {
                                    let is_this_downloading = active_dl_snapshot
                                        .as_ref()
                                        .is_some_and(|(rid, aname, _, _)| {
                                            rid == &detail_id && aname == &asset.name
                                        });
                                    let done_entry =
                                        completed_dls.get(&(detail_id.clone(), asset.name.clone()));
                                    ui.column()
                                        .w_fill()
                                        .gap(6.0)
                                        .bg(p.l0)
                                        .border(1.0, p.outline)
                                        .rounded(R_ROW)
                                        .px(10.0)
                                        .py(7.0)
                                        .body(|ui| {
                                            ui.row()
                                                .w_fill()
                                                .justify_between()
                                                .items_center()
                                                .gap(8.0)
                                                .body(|ui| {
                                                    let info_resp = ui
                                                        .column()
                                                        .w(Sizing::FILL)
                                                        .gap(1.0)
                                                        .body_with_response(|ui| {
                                                            ui.text(&asset.name)
                                                                .text_size(FS_SUB)
                                                                .font_medium()
                                                                .text_color(p.text1)
                                                                .truncate_middle();
                                                            let sub = if let Some((_, mirror)) =
                                                                done_entry
                                                            {
                                                                let via = match mirror {
                                                                    Some(h) => t_args(
                                                                        MsgKey::MonitorDlVia,
                                                                        &[h],
                                                                    ),
                                                                    None => t_pub(
                                                                        MsgKey::MonitorDlDirect,
                                                                    ),
                                                                };
                                                                format!(
                                                                    "{} · {via}",
                                                                    format_bytes(asset.size)
                                                                )
                                                            } else {
                                                                format_bytes(asset.size)
                                                            };
                                                            ui.text(&sub)
                                                                .text_size(FS_META)
                                                                .tabular_nums(true)
                                                                .text_color(p.text3);
                                                        });
                                                    ui.tooltip_with(&info_resp, &asset.name);
                                                    if is_this_downloading {
                                                        if ui
                                                            .button(t_pub(MsgKey::MonitorDlCancel))
                                                            .small()
                                                            .clicked()
                                                        {
                                                            cancel_download_req = true;
                                                        }
                                                    } else if let Some((saved_path, _)) = done_entry
                                                    {
                                                        if ui
                                                            .button(t_pub(MsgKey::MonitorDlOpenDir))
                                                            .small()
                                                            .clicked()
                                                        {
                                                            open_local_path = Some(
                                                                saved_path
                                                                    .to_string_lossy()
                                                                    .to_string(),
                                                            );
                                                        }
                                                    } else {
                                                        let any_dl = active_dl_snapshot.is_some();
                                                        if ui
                                                            .button(t_pub(MsgKey::MonitorDlBtn))
                                                            .small()
                                                            .disabled(any_dl)
                                                            .clicked()
                                                            && !any_dl
                                                        {
                                                            download_asset_req = Some((
                                                                asset.name.clone(),
                                                                asset.download_url.clone(),
                                                            ));
                                                        }
                                                    }
                                                });
                                            if is_this_downloading
                                                && let Some((_, _, done, tot)) = &active_dl_snapshot
                                            {
                                                let denom =
                                                    if *tot > 0 { *tot } else { asset.size };
                                                let frac = (denom > 0).then(|| {
                                                    (*done as f64 / denom as f64).clamp(0.0, 1.0)
                                                });
                                                ui.progress(frac).w_fill();
                                            }
                                        });
                                }
                            }
                        });

                        // Release notes card (Markdown rendered via native cpui::RichText)
                        sheet_card(ui, p, crate::t_str(MsgKey::MonitorDetailNotes), |ui| {
                            let body_clean = rel.body.trim();
                            ui.column()
                                .w_fill()
                                .bg(p.l0)
                                .border(1.0, p.outline)
                                .rounded(R_ROW)
                                .px(10.0)
                                .py(8.0)
                                .body(|ui| {
                                    if body_clean.is_empty() {
                                        ui.text(crate::t_str(MsgKey::MonitorDetailNoNotes))
                                            .text_size(FS_SUB)
                                            .text_color(p.text3);
                                    } else if let Some(clicked) =
                                        markdown::render_markdown_notes(ui, p, body_clean)
                                    {
                                        open_url = Some(clicked);
                                    }
                                });
                        });
                    } else if let Some(commits) = snap
                        .as_ref()
                        .map(|s| &s.recent_commits)
                        .filter(|c| !c.is_empty())
                    {
                        // Git commit list card
                        sheet_card(ui, p, crate::t_str(MsgKey::MonitorDetailCommits), |ui| {
                            for c in commits.iter().take(8) {
                                ui.column()
                                    .w_fill()
                                    .bg(p.l0)
                                    .border(1.0, p.outline)
                                    .rounded(R_ROW)
                                    .px(10.0)
                                    .py(6.0)
                                    .gap(2.0)
                                    .body(|ui| {
                                        let subj = c.subject();
                                        let mut c_el = ui
                                            .text(subj)
                                            .w_fill()
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text1)
                                            .truncate();
                                        if text_display_cols(subj) >= 18 {
                                            c_el = c_el.tooltip(subj);
                                        }
                                        drop(c_el);
                                        let meta = match (&c.author, &c.date) {
                                            (Some(a), Some(d)) => format!(
                                                "{} · {a} · {}",
                                                c.short_sha(),
                                                format_date_short(d)
                                            ),
                                            (_, Some(d)) => format!(
                                                "{} · {}",
                                                c.short_sha(),
                                                format_date_short(d)
                                            ),
                                            _ => c.short_sha().to_string(),
                                        };
                                        ui.text(&meta)
                                            .text_size(FS_META)
                                            .tabular_nums(true)
                                            .text_color(p.text3);
                                    });
                            }
                        });
                    }

                    // Bottom collapsible low-frequency metadata card (Local path & Skill fingerprint)
                    let has_local_path = !repo.local_path.is_empty();
                    let has_fingerprint = repo.is_skill()
                        && !repo.is_well_known_suite()
                        && (repo.detected_digest.is_some()
                            || repo.detected_commit.is_some()
                            || snap
                                .as_ref()
                                .and_then(|s| s.remote_skill_hash.as_ref())
                                .is_some());
                    if has_local_path || has_fingerprint {
                        let fold_label = if repo.is_skill() && has_fingerprint {
                            crate::t_str(MsgKey::MonitorDetailPathAndHash)
                        } else {
                            crate::t_str(MsgKey::MonitorDetailPath)
                        };
                        sheet_card(ui, p, "", |ui| {
                            let hdr_resp = ui
                                .row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .rounded(R_CTRL)
                                .px(2.0)
                                .py(2.0)
                                .hover(|s| s.bg(p.row_hover))
                                .body_with_response(|ui| {
                                    ui.text(fold_label)
                                        .text_size(FS_SUB)
                                        .font_medium()
                                        .text_color(p.text2);
                                    ui.icon(if state.monitor.detail_show_local_path {
                                        IconName::ChevronUp
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .size(14.0)
                                    .text_color(p.text3);
                                });
                            if hdr_resp.clicked() {
                                state.monitor.detail_show_local_path =
                                    !state.monitor.detail_show_local_path;
                            }

                            if state.monitor.detail_show_local_path {
                                ui.separator();
                                if has_fingerprint {
                                    let lh = repo
                                        .detected_digest
                                        .as_deref()
                                        .or(repo.detected_commit.as_deref())
                                        .map(|s| s.chars().take(7).collect::<String>());
                                    let rh = snap.as_ref().and_then(|s| {
                                        s.remote_skill_hash
                                            .as_deref()
                                            .or(s.last_commit_sha.as_deref())
                                            .map(|h| h.chars().take(7).collect::<String>())
                                    });
                                    let fp_val = match (lh, rh) {
                                        (Some(l), Some(r)) if !l.eq_ignore_ascii_case(&r) => {
                                            format!("{l} → {r}")
                                        }
                                        (Some(l), _) => l,
                                        (None, Some(r)) => r,
                                        (None, None) => "—".into(),
                                    };
                                    drawer_kv_group(ui, |ui| {
                                        drawer_kv_row(
                                            ui,
                                            p,
                                            crate::t_str(MsgKey::MonitorDetailFingerprint),
                                            &fp_val,
                                        );
                                    });
                                }
                                if has_local_path {
                                    crate::ui::widgets::render_mono_path_box(
                                        ui,
                                        p,
                                        &repo.local_path,
                                        R_CTRL,
                                    );
                                    ui.row().body(|ui| {
                                        if ghost_accent_btn(
                                            ui,
                                            p,
                                            crate::t_str(MsgKey::CtxmOpenFileLoc),
                                            None,
                                        ) {
                                            open_local_path = Some(repo.local_path.clone());
                                        }
                                    });
                                }
                            }
                        });
                    }
                });
            });

        ui.separator();
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .gap(8.0)
            .pt(10.0)
            .body(|ui| {
                let (web_lbl, web_url) = if repo.is_npm() {
                    let pkg = repo.effective_npm_package().unwrap_or(&repo.repo);
                    (
                        t_pub(MsgKey::MonitorDetailOpenNpm),
                        format!("https://www.npmjs.com/package/{pkg}"),
                    )
                } else if repo.is_skill() {
                    let url = snap
                        .as_ref()
                        .map(|s| s.html_url.clone())
                        .filter(|u| !u.is_empty())
                        .or_else(|| {
                            if repo.is_well_known_suite() {
                                repo.skill_source_url.clone()
                            } else {
                                Some(format!("https://github.com/{}/{}", repo.owner, repo.repo))
                            }
                        })
                        .unwrap_or_default();
                    (t_pub(MsgKey::MonitorDetailOpenSource), url)
                } else if let Some(rel) = snap.as_ref().and_then(|s| s.latest_release.as_ref()) {
                    let url = if !rel.html_url.is_empty() {
                        rel.html_url.clone()
                    } else {
                        format!(
                            "https://github.com/{}/{}/releases/tag/{}",
                            repo.owner, repo.repo, rel.tag_name
                        )
                    };
                    (t_pub(MsgKey::MonitorDetailOpenRelease), url)
                } else {
                    (
                        t_pub(MsgKey::MonitorDetailOpenRepo),
                        format!("https://github.com/{}/{}", repo.owner, repo.repo),
                    )
                };
                if !web_url.is_empty()
                    && ghost_accent_btn(ui, p, &web_lbl, Some(IconName::ArrowUpRight))
                {
                    open_url = Some(web_url);
                }

                ui.row().items_center().gap(6.0).body(|ui| {
                    if !repo.is_skill()
                        && ui
                            .button(t_pub(MsgKey::MonitorDetailEdit))
                            .outline()
                            .small()
                            .clicked()
                    {
                        open_edit = true;
                    }
                    const RECHECK_BTN_W: f32 = 96.0;
                    let recheck_lbl = t_pub(if is_busy {
                        MsgKey::MonitorChecking
                    } else {
                        MsgKey::MonitorDetailRecheck
                    });
                    if ui
                        .button(&recheck_lbl)
                        .outline()
                        .small()
                        .w(RECHECK_BTN_W)
                        .icon_size(12.0)
                        .loading(is_busy)
                        .clicked()
                        && !is_busy
                    {
                        recheck = true;
                    }
                });
            });
    });

    if let Some(url) = open_url {
        let lower = url.trim().to_ascii_lowercase();
        if lower.starts_with("https://") || lower.starts_with("http://") {
            crate::ui::pages::settings_page::open_shell_target(url.trim());
        }
    }
    if let Some(cmd) = copy_update_cmd {
        ui.copy_text_with_id(MONITOR_COPY_KEY, &cmd);
    }
    if run_terminal_update {
        match service::launch_terminal_update(&repo) {
            Ok(()) => state.toast(ToastKind::Success, t_pub(MsgKey::MonitorDetailTermLaunched)),
            Err(err) => state.toast(
                ToastKind::Error,
                t_args(MsgKey::MonitorDetailTermFailed, &[&err]),
            ),
        }
    }
    if cancel_download_req && let Some(dl) = &state.monitor.active_download {
        dl.cancel.store(true, Ordering::Relaxed);
    }
    if let Some((aname, aurl)) = download_asset_req {
        start_asset_download(state, detail_id.clone(), aname, aurl);
    }
    if let Some(path) = open_local_path
        && let Err(err) = crate::ctx::inspect::open_file_location(&path)
    {
        state.toast(ToastKind::Error, err);
    }
    if toggle_pin {
        if let Some(r) = state
            .monitor
            .store
            .repos
            .iter_mut()
            .find(|r| r.id == detail_id)
        {
            r.pinned_at = if r.pinned_at.is_some() {
                None
            } else {
                Some(service::now_unix_secs())
            };
            state.monitor.frozen_order = None;
        }
        let _ = super::save_ui_store(state);
    }
    if recheck {
        start_check_one(state, detail_id.clone());
    }
    if open_edit {
        state.monitor.detail_closing = true;
        ui.close_dialog("monitor_detail_drawer");
        state.monitor.add_drawer = Some(MonitorAddDrawer::from_existing(&repo));
        state.open_dialog_queue.push("monitor_add_drawer");
    }
    if request_close {
        state.monitor.detail_closing = true;
        ui.close_dialog("monitor_detail_drawer");
    }
    if state.monitor.detail_closing && !drawn {
        state.monitor.detail_id = None;
        state.monitor.detail_closing = false;
    }
}

// ============================================================================
// Helpers for inline Local Scan inside the unified Add Drawer
// ============================================================================

fn scan_addon_subtitle(c: &detector::AiToolAddonCandidate) -> Option<String> {
    match c.source_kind {
        SourceKind::Skill => match c.skill_protocol {
            SkillProtocol::WellKnownSuite => c.skill_source_url.clone(),
            SkillProtocol::GitHubPath => c.github_slug.as_ref().map(|(o, r)| {
                if let Some(sp) = c
                    .skill_path
                    .as_deref()
                    .filter(|s| !s.is_empty() && *s != "SKILL.md")
                {
                    let dir = sp.strip_suffix("/SKILL.md").unwrap_or(sp);
                    format!("{o}/{r} · {dir}")
                } else {
                    format!("{o}/{r}")
                }
            }),
        },
        _ => c.github_slug.as_ref().map(|(o, r)| format!("{o}/{r}")),
    }
}

fn count_selected_scan_items(m: &AiAddonScanModal) -> usize {
    let sel_apps = m
        .apps
        .iter()
        .filter(|i| i.selected && !i.already_tracked && i.candidate.github_slug.is_some())
        .count();
    let sel_addons = m
        .items
        .iter()
        .filter(|i| {
            i.selected
                && !i.already_tracked
                && (i.candidate.source_kind == SourceKind::Skill
                    || i.candidate.github_slug.is_some())
        })
        .count();
    let sel_npm = m
        .npm_items
        .iter()
        .filter(|i| i.selected && !i.already_tracked)
        .count();
    sel_apps + sel_addons + sel_npm
}

fn import_selected_scan_items(state: &mut UiState, modal: &AiAddonScanModal) -> usize {
    let now = service::now_unix_secs();
    let mut added = 0usize;

    for item in &modal.apps {
        if !item.selected || item.already_tracked {
            continue;
        }
        let Some((owner, repo_name)) = &item.candidate.github_slug else {
            continue;
        };
        let (target_kind, local_path, manual_version, detected) =
            if let Some(exe) = &item.candidate.exe_path {
                let det = detector::detect_local_target(TargetKind::Exe, exe);
                let mv = if det.version.is_none() {
                    item.candidate.version.clone()
                } else {
                    None
                };
                (TargetKind::Exe, exe.clone(), mv, det)
            } else if let Some(dir) = &item.candidate.install_dir {
                let det = detector::detect_local_target(TargetKind::Directory, dir);
                let mv = if det.version.is_none() {
                    item.candidate.version.clone()
                } else {
                    None
                };
                (TargetKind::Directory, dir.clone(), mv, det)
            } else {
                (
                    TargetKind::WatchOnly,
                    String::new(),
                    item.candidate.version.clone(),
                    detector::DetectedLocalInfo::default(),
                )
            };
        let id = format!(
            "local:{now}-{}-{}-{added}",
            owner.to_ascii_lowercase(),
            repo_name.to_ascii_lowercase()
        );
        state.monitor.store.repos.push(TrackedRepo {
            id,
            github_id: None,
            owner: owner.clone(),
            repo: repo_name.clone(),
            note_name: Some(item.candidate.display_name.clone()),
            auto_note: true,
            target_kind,
            local_path,
            manual_version,
            include_prerelease: true,
            track_commits_fallback: true,
            branch: None,
            pinned_at: None,
            preferred_asset_pattern: None,
            added_at: now,
            detected_version: detected.version,
            detected_source: detected.source,
            detected_commit: detected.git_commit,
            detected_branch: detected.git_branch,
            ..TrackedRepo::default()
        });
        added += 1;
    }

    for item in &modal.items {
        if !item.selected || item.already_tracked {
            continue;
        }
        let path_str = item.candidate.install_dir.to_string_lossy().to_string();
        if item.candidate.source_kind == SourceKind::Skill {
            match item.candidate.skill_protocol {
                SkillProtocol::WellKnownSuite => {
                    let Some(base_url) = item.candidate.skill_source_url.clone() else {
                        continue;
                    };
                    let id = format!(
                        "skill:wk:{}",
                        base_url.trim_end_matches('/').to_ascii_lowercase()
                    );
                    let suite_title = base_url
                        .trim()
                        .strip_prefix("https://")
                        .or_else(|| base_url.trim().strip_prefix("http://"))
                        .map(|s| s.trim_end_matches('/').to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| item.candidate.display_name.clone());
                    state.monitor.store.repos.push(TrackedRepo {
                        id,
                        source_kind: SourceKind::Skill,
                        skill_protocol: SkillProtocol::WellKnownSuite,
                        skill_source_url: Some(base_url),
                        note_name: Some(suite_title),
                        auto_note: false,
                        target_kind: TargetKind::Directory,
                        local_path: path_str,
                        added_at: now,
                        detected_version: Some(item.candidate.suite_count.to_string()),
                        detected_source: VersionSource::WellKnown,
                        ..TrackedRepo::default()
                    });
                    added += 1;
                }
                SkillProtocol::GitHubPath => {
                    let Some((owner, repo_name)) = &item.candidate.github_slug else {
                        continue;
                    };
                    let sk_name = item
                        .candidate
                        .skill_name
                        .clone()
                        .unwrap_or_else(|| item.candidate.display_name.clone());
                    let id = format!(
                        "skill:gh:{}/{}:{}",
                        owner.to_ascii_lowercase(),
                        repo_name.to_ascii_lowercase(),
                        sk_name.to_ascii_lowercase()
                    );
                    let detected = detector::detect_local_target(TargetKind::Directory, &path_str);
                    state.monitor.store.repos.push(TrackedRepo {
                        id,
                        source_kind: SourceKind::Skill,
                        owner: owner.clone(),
                        repo: repo_name.clone(),
                        skill_protocol: SkillProtocol::GitHubPath,
                        skill_name: Some(sk_name),
                        skill_path: item.candidate.skill_path.clone(),
                        note_name: Some(item.candidate.display_name.clone()),
                        auto_note: false,
                        target_kind: TargetKind::Directory,
                        local_path: path_str,
                        added_at: now,
                        detected_version: detected.version,
                        detected_source: VersionSource::SkillLock,
                        detected_commit: item.candidate.skill_commit.clone(),
                        detected_digest: item.candidate.skill_digest.clone(),
                        ..TrackedRepo::default()
                    });
                    added += 1;
                }
            }
            continue;
        }
        let Some((owner, repo_name)) = &item.candidate.github_slug else {
            continue;
        };
        let detected = detector::detect_local_target(TargetKind::Directory, &path_str);
        let id = format!(
            "local:{now}-{}-{}-{added}",
            owner.to_ascii_lowercase(),
            repo_name.to_ascii_lowercase()
        );
        state.monitor.store.repos.push(TrackedRepo {
            id,
            github_id: None,
            owner: owner.clone(),
            repo: repo_name.clone(),
            note_name: Some(item.candidate.display_name.clone()),
            auto_note: true,
            target_kind: TargetKind::Directory,
            local_path: path_str,
            manual_version: None,
            include_prerelease: true,
            track_commits_fallback: true,
            branch: None,
            pinned_at: None,
            preferred_asset_pattern: None,
            added_at: now,
            detected_version: detected.version,
            detected_source: detected.source,
            detected_commit: detected.git_commit,
            detected_branch: detected.git_branch,
            ..TrackedRepo::default()
        });
        added += 1;
    }

    for item in &modal.npm_items {
        if !item.selected || item.already_tracked {
            continue;
        }
        let pkg = item.candidate.package_name.clone();
        let id = format!("npm:{}", pkg.to_ascii_lowercase());
        state.monitor.store.repos.push(TrackedRepo {
            id,
            source_kind: SourceKind::Npm,
            repo: pkg.clone(),
            npm_package: Some(pkg.clone()),
            note_name: Some(pkg),
            auto_note: true,
            target_kind: TargetKind::Directory,
            local_path: item.candidate.install_dir.to_string_lossy().to_string(),
            added_at: now,
            detected_version: Some(item.candidate.version.clone()),
            detected_source: VersionSource::PackageJson,
            ..TrackedRepo::default()
        });
        added += 1;
    }

    added
}
