//! Right-side `404px` drawers and AGY scan modal for Project Updates:
//! - `render_add_drawer`: Add / Edit project (local EXE / folder / watch-only,
//!   real-time detection preview, `plugin_data` auto-correction, prerelease & commit switches).
//! - `render_detail_drawer`: Project summary, Windows-prioritized release assets,
//!   release notes / commit log, pin & browser links.
//! - `render_agy_scan_modal`: One-click batch import from `%USERPROFILE%\.gemini\config\plugins`.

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
    }

    let is_edit = draft.editing_id.is_some();
    let title = t_pub(if is_edit {
        MsgKey::MonitorDrawerEditTitle
    } else {
        MsgKey::MonitorDrawerAddTitle
    });

    let mut request_close = false;
    let mut browse_exe = false;
    let mut browse_dir = false;
    let mut open_ai_scan = false;
    let mut apply_plugin_fix = false;
    let mut submit_req = false;

    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);

    let mut drawn = false;
    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui
            .sheet("monitor_add_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        // Drawer header
                        if drawer_header(ui, p, &title) {
                            request_close = true;
                        }

                        // Scrollable cards
                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .py(12.0)
                            .pr(10.0)
                            .gap(12.0)
                            .body(|ui| {
                                ui.column().w_fill().gap(12.0).body(|ui| {
                                    // Card 1: Local Target & Version Detection
                                    sheet_card(ui, p, &t_pub(MsgKey::MonitorSecLocal), |ui| {
                                        ui.row().w_fill().justify_between().items_center().body(
                                            |ui| {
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
                                            },
                                        );

                                        if draft.target_kind != TargetKind::WatchOnly {
                                            ui.column().w_fill().gap(5.0).body(|ui| {
                                                ui.row()
                                                    .w_fill()
                                                    .justify_between()
                                                    .items_center()
                                                    .body(|ui| {
                                                        ui.text(t_pub(
                                                            if draft.target_kind == TargetKind::Exe
                                                            {
                                                                MsgKey::MonitorPathExeLabel
                                                            } else {
                                                                MsgKey::MonitorPathDirLabel
                                                            },
                                                        ))
                                                        .text_size(FS_SUB)
                                                        .font_medium()
                                                        .text_color(p.text2);

                                                        if ghost_accent_btn(
                                                            ui,
                                                            p,
                                                            &t_pub(MsgKey::MonitorScanAiLink),
                                                            None,
                                                        ) {
                                                            open_ai_scan = true;
                                                        }
                                                    });

                                                ui.row().w_fill().items_center().gap(6.0).body(
                                                    |ui| {
                                                        ui.text_input(&mut draft.local_path)
                                                            .placeholder(t_pub(
                                                                if draft.target_kind
                                                                    == TargetKind::Exe
                                                                {
                                                                    MsgKey::MonitorPathExePh
                                                                } else {
                                                                    MsgKey::MonitorPathDirPh
                                                                },
                                                            ))
                                                            .small()
                                                            .w(Sizing::FILL);
                                                        if ui
                                                            .button(t_pub(MsgKey::BtnBrowse))
                                                            .small()
                                                            .clicked()
                                                        {
                                                            if draft.target_kind == TargetKind::Exe
                                                            {
                                                                browse_exe = true;
                                                            } else {
                                                                browse_dir = true;
                                                            }
                                                        }
                                                    },
                                                );
                                            });

                                            // AGY plugin_data mis-selection correction alert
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
                                                        ui.text(t_pub(MsgKey::MonitorPluginDataWarn))
                                                            .text_size(FS_SUB)
                                                            .text_color(p.warning);
                                                        ui.row().body(|ui| {
                                                            if ui
                                                                .button(t_pub(
                                                                    MsgKey::MonitorPluginDataFix,
                                                                ))
                                                                .small()
                                                                .clicked()
                                                            {
                                                                apply_plugin_fix = true;
                                                            }
                                                        });
                                                    });
                                            }

                                            // Live detection preview box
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
                                                                ui.text(t_pub(
                                                                    MsgKey::MonitorDetectTitle,
                                                                ))
                                                                .text_size(FS_SUB)
                                                                .font_medium()
                                                                .text_color(p.text2);
                                                                if let Some(src) =
                                                                    version_source_label(
                                                                        draft.detected.source,
                                                                    )
                                                                {
                                                                    pill_tag(
                                                                        ui,
                                                                        p,
                                                                        &src,
                                                                        TagTone::Success,
                                                                    );
                                                                }
                                                            });
                                                        if has_det {
                                                            drawer_kv_group(ui, |ui| {
                                                                let mut prev = false;
                                                                if let Some(ver) =
                                                                    &draft.detected.version
                                                                {
                                                                    drawer_kv_row(
                                                                        ui,
                                                                        p,
                                                                        &t_pub(
                                                                            MsgKey::MonitorDetectVer,
                                                                        ),
                                                                        ver,
                                                                    );
                                                                    prev = true;
                                                                }
                                                                if let Some(br) =
                                                                    &draft.detected.git_branch
                                                                {
                                                                    if prev {
                                                                        ui.separator();
                                                                    }
                                                                    let val = match &draft
                                                                        .detected
                                                                        .git_commit
                                                                    {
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
                                                                        &t_pub(
                                                                            MsgKey::MonitorDetectBranch,
                                                                        ),
                                                                        &val,
                                                                    );
                                                                }
                                                            });
                                                        } else {
                                                            ui.text(t_pub(MsgKey::MonitorDetectNone))
                                                                .text_size(FS_SUB)
                                                                .text_color(p.text3);
                                                        }
                                                    });
                                            }

                                            // Manual version override switch
                                            ui.row()
                                                .w_fill()
                                                .justify_between()
                                                .items_center()
                                                .gap(10.0)
                                                .body(|ui| {
                                                    ui.column().w(Sizing::FILL).gap(1.0).body(
                                                        |ui| {
                                                            ui.text(t_pub(
                                                                MsgKey::MonitorManualVerTitle,
                                                            ))
                                                            .text_size(FS_CTRL)
                                                            .font_medium()
                                                            .text_color(p.text1);
                                                            ui.text(t_pub(
                                                                MsgKey::MonitorManualVerSub,
                                                            ))
                                                            .text_size(FS_META)
                                                            .text_color(p.text3);
                                                        },
                                                    );
                                                    ui.switch(&mut draft.manual_version_on, "");
                                                });

                                            if draft.manual_version_on {
                                                ui.text_input(&mut draft.manual_version)
                                                    .placeholder(t_pub(MsgKey::MonitorManualVerPh))
                                                    .small()
                                                    .w_fill();
                                            }
                                        }
                                    });

                                    // Card 2: GitHub Repository
                                    sheet_card(ui, p, &t_pub(MsgKey::MonitorSecRepo), |ui| {
                                        ui.column().w_fill().gap(5.0).body(|ui| {
                                            ui.row()
                                                .w_fill()
                                                .justify_between()
                                                .items_center()
                                                .body(|ui| {
                                                    ui.text(t_pub(MsgKey::MonitorRepoLabel))
                                                        .text_size(FS_SUB)
                                                        .font_medium()
                                                        .text_color(p.text2);
                                                    ui.text(t_pub(MsgKey::MonitorRepoHint))
                                                        .text_size(FS_META)
                                                        .text_color(p.text3);
                                                });
                                            let before_repo = draft.repo_input.clone();
                                            ui.text_input(&mut draft.repo_input)
                                                .placeholder(t_pub(MsgKey::MonitorRepoPh))
                                                .small()
                                                .w_fill();
                                            if draft.repo_input != before_repo {
                                                draft.repo_auto_filled = false;
                                            }

                                            if draft.suggesting {
                                                ui.row()
                                                    .w_fill()
                                                    .items_center()
                                                    .gap(6.0)
                                                    .pt(2.0)
                                                    .body(|ui| {
                                                        ui.spinner().size(12.0);
                                                        ui.text(t_pub(MsgKey::MonitorSuggesting))
                                                            .text_size(FS_META)
                                                            .text_color(p.text3);
                                                    });
                                            } else if !draft.suggestions.is_empty() {
                                                let mut picked_slug: Option<String> = None;
                                                ui.column().w_fill().gap(4.0).pt(2.0).body(|ui| {
                                                    ui.text(t_pub(MsgKey::MonitorSuggestLabel))
                                                        .text_size(FS_META)
                                                        .text_color(p.text3);
                                                    for sug in &draft.suggestions {
                                                        let is_cur = draft
                                                            .repo_input
                                                            .trim()
                                                            .eq_ignore_ascii_case(&sug.full_name);
                                                        let border_col = if is_cur {
                                                            p.primary
                                                        } else {
                                                            p.outline
                                                        };
                                                        let bg_col = if is_cur {
                                                            p.primary_container
                                                        } else {
                                                            p.l0
                                                        };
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
                                                                        if text_display_cols(
                                                                            &sug.full_name,
                                                                        ) >= 16
                                                                        {
                                                                            n_el = n_el.tooltip(
                                                                                &sug.full_name,
                                                                            );
                                                                        }
                                                                        drop(n_el);
                                                                        ui.text(format_stars(
                                                                            sug.stars,
                                                                        ))
                                                                        .text_size(FS_META)
                                                                        .tabular_nums(true)
                                                                        .text_color(p.text3);
                                                                    });
                                                                if let Some(desc) = &sug.description
                                                                {
                                                                    let mut d_el = ui
                                                                        .text(desc)
                                                                        .w_fill()
                                                                        .text_size(FS_META)
                                                                        .text_color(p.text3)
                                                                        .truncate();
                                                                    if text_display_cols(desc) >= 20
                                                                    {
                                                                        d_el = d_el.tooltip(desc);
                                                                    }
                                                                    drop(d_el);
                                                                }
                                                            });
                                                        if resp.clicked() {
                                                            picked_slug =
                                                                Some(sug.full_name.clone());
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
                                            ui.text(t_pub(MsgKey::MonitorNameLabel))
                                                .text_size(FS_SUB)
                                                .font_medium()
                                                .text_color(p.text2);
                                            ui.text_input(&mut draft.note_name)
                                                .placeholder(t_pub(MsgKey::MonitorNamePh))
                                                .small()
                                                .w_fill();
                                        });

                                        ui.row()
                                            .w_fill()
                                            .justify_between()
                                            .items_center()
                                            .gap(10.0)
                                            .body(|ui| {
                                                ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                                                    ui.text(t_pub(MsgKey::MonitorPreTitle))
                                                        .text_size(FS_CTRL)
                                                        .font_medium()
                                                        .text_color(p.text1);
                                                    ui.text(t_pub(MsgKey::MonitorPreSub))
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
                                                    ui.column().w(Sizing::FILL).gap(1.0).body(
                                                        |ui| {
                                                            ui.text(t_pub(
                                                                MsgKey::MonitorGitCommitTitle,
                                                            ))
                                                            .text_size(FS_CTRL)
                                                            .font_medium()
                                                            .text_color(p.text1);
                                                            ui.text(t_pub(
                                                                MsgKey::MonitorGitCommitSub,
                                                            ))
                                                            .text_size(FS_META)
                                                            .text_color(p.text3);
                                                        },
                                                    );
                                                    ui.switch(
                                                        &mut draft.track_commits_fallback,
                                                        "",
                                                    );
                                                });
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
                    });
                });
            });
    });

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
    if open_ai_scan {
        let initial_tab = if draft.target_kind == TargetKind::Directory {
            LocalScanTab::AiAddons
        } else {
            LocalScanTab::InstalledApps
        };
        open_ai_scan_modal(state, initial_tab);
    }

    if submit_req {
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
                        let pre_changed = existing.include_prerelease != draft.include_prerelease;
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
                    };
                    state.monitor.store.repos.push(tracked);
                    state.monitor.frozen_order = None;
                    new_id
                };

                if let Err(err) = service::save_store(&state.monitor.store) {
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

    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);

    let mut drawn = false;
    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui
            .sheet("monitor_detail_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        // Header
                        if drawer_header_with(ui, p, &t_pub(MsgKey::MonitorDetailTitle), |ui| {
                            let pin_tip = t_pub(if repo.pinned_at.is_some() {
                                MsgKey::MonitorBtnUnpin
                            } else {
                                MsgKey::MonitorBtnPin
                            });
                            if crate::ui::widgets::pin_toggle_icon_btn(
                                ui,
                                p,
                                repo.pinned_at.is_some(),
                                &pin_tip,
                            ) {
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
                                            let fallback_icon = match repo.target_kind {
                                                TargetKind::Exe => IconName::Terminal,
                                                TargetKind::Directory => IconName::Folder,
                                                TargetKind::WatchOnly => IconName::Globe,
                                            };
                                            let style = AppIconStyle::outlined(
                                                p,
                                                fallback_icon,
                                                34.0,
                                                18.0,
                                            );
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

                                        ui.separator();

                                        drawer_kv_group(ui, |ui| {
                                            let local_v = repo
                                                .effective_local_version()
                                                .map(version_compare::display_version_short)
                                                .map(ToString::to_string)
                                                .or_else(|| {
                                                    repo.detected_commit
                                                        .as_deref()
                                                        .map(|s| s.chars().take(7).collect())
                                                })
                                                .unwrap_or_else(|| "—".into());
                                            drawer_kv_row(
                                                ui,
                                                p,
                                                &t_pub(MsgKey::MonitorDetailLocalVer),
                                                &local_v,
                                            );

                                            ui.separator();
                                            let remote_v = snap
                                                .as_ref()
                                                .and_then(|s| {
                                                    if let Some(rel) = &s.latest_release {
                                                        Some(
                                                            version_compare::display_version_short(
                                                                &rel.comparable_version(),
                                                            )
                                                            .to_string(),
                                                        )
                                                    } else {
                                                        s.last_commit_sha
                                                            .as_deref()
                                                            .map(|c| c.chars().take(7).collect())
                                                    }
                                                })
                                                .unwrap_or_else(|| "—".into());
                                            drawer_kv_row(
                                                ui,
                                                p,
                                                &t_pub(MsgKey::MonitorDetailRemoteVer),
                                                &remote_v,
                                            );

                                            if let Some(date_str) = snap.as_ref().and_then(|s| {
                                                s.latest_release
                                                    .as_ref()
                                                    .and_then(|r| r.effective_time_str())
                                                    .or(s.last_commit_date.as_deref())
                                            }) {
                                                ui.separator();
                                                drawer_kv_row(
                                                    ui,
                                                    p,
                                                    &t_pub(MsgKey::MonitorDetailPublished),
                                                    &format_date_short(date_str),
                                                );
                                            }
                                        });

                                        if !repo.local_path.is_empty() {
                                            row_divider(ui, p);
                                            ui.column().w_fill().gap(6.0).body(|ui| {
                                                ui.text(t_pub(MsgKey::MonitorDetailPath))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                crate::ui::widgets::render_mono_path_box(
                                                    ui,
                                                    p,
                                                    &repo.local_path,
                                                    crate::ui::widgets::MONO_PATH_COLS_CARD,
                                                    R_CTRL,
                                                );
                                                ui.row().body(|ui| {
                                                    if ghost_accent_btn(
                                                        ui,
                                                        p,
                                                        &t_pub(MsgKey::CtxmOpenFileLoc),
                                                        None,
                                                    ) {
                                                        open_local_path =
                                                            Some(repo.local_path.clone());
                                                    }
                                                });
                                            });
                                        }

                                        if let Some(err) =
                                            snap.as_ref().and_then(|s| s.last_error.as_deref())
                                        {
                                            ui.alert(format!(
                                                "{}: {err}",
                                                t_pub(MsgKey::MonitorDetailError)
                                            ))
                                            .danger();
                                        }
                                    });

                                    // Release Assets card (Windows prioritized, in-place accelerated download)
                                    if let Some(rel) =
                                        snap.as_ref().and_then(|s| s.latest_release.as_ref())
                                    {
                                        sheet_card(
                                            ui,
                                            p,
                                            &t_pub(MsgKey::MonitorDetailAssets),
                                            |ui| {
                                                if let Some((ref node, ms)) = fastest_mirror {
                                                    ui.row()
                                                        .w_fill()
                                                        .justify_end()
                                                        .body(|ui| {
                                                            let tag = t_args(
                                                                MsgKey::MonitorNetFastest,
                                                                &[node.host(), &ms.to_string()],
                                                            );
                                                            pill_tag(ui, p, &tag, TagTone::Success);
                                                        });
                                                }
                                                if rel.assets.is_empty() {
                                                    ui.text(t_pub(MsgKey::MonitorDetailAssetsEmpty))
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
                                                                rid == &detail_id
                                                                    && aname == &asset.name
                                                            });
                                                        let done_entry = completed_dls.get(&(
                                                            detail_id.clone(),
                                                            asset.name.clone(),
                                                        ));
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
                                                                                    .text_size(
                                                                                        FS_SUB,
                                                                                    )
                                                                                    .font_medium()
                                                                                    .text_color(
                                                                                        p.text1,
                                                                                    )
                                                                                    .truncate();
                                                                                let sub = if let Some(
                                                                                    (_, mirror),
                                                                                ) = done_entry
                                                                                {
                                                                                    let via = match mirror {
                                                                                        Some(h) => t_args(MsgKey::MonitorDlVia, &[h]),
                                                                                        None => t_pub(MsgKey::MonitorDlDirect),
                                                                                    };
                                                                                    format!(
                                                                                        "{} · {via}",
                                                                                        format_bytes(asset.size)
                                                                                    )
                                                                                } else {
                                                                                    format_bytes(
                                                                                        asset.size,
                                                                                    )
                                                                                };
                                                                                ui.text(&sub)
                                                                                    .text_size(
                                                                                        FS_META,
                                                                                    )
                                                                                    .tabular_nums(
                                                                                        true,
                                                                                    )
                                                                                    .text_color(
                                                                                        p.text3,
                                                                                    );
                                                                            });
                                                                        ui.tooltip_with(
                                                                            &info_resp,
                                                                            &asset.name,
                                                                        );
                                                                        if is_this_downloading {
                                                                            if ui
                                                                                .button(t_pub(
                                                                                    MsgKey::MonitorDlCancel,
                                                                                ))
                                                                                .small()
                                                                                .clicked()
                                                                            {
                                                                                cancel_download_req =
                                                                                    true;
                                                                            }
                                                                        } else if let Some((
                                                                            saved_path,
                                                                            _,
                                                                        )) = done_entry
                                                                        {
                                                                            if ui
                                                                                .button(t_pub(
                                                                                    MsgKey::MonitorDlOpenDir,
                                                                                ))
                                                                                .small()
                                                                                .clicked()
                                                                            {
                                                                                open_local_path =
                                                                                    Some(
                                                                                        saved_path
                                                                                            .to_string_lossy()
                                                                                            .to_string(),
                                                                                    );
                                                                            }
                                                                        } else {
                                                                            let any_dl =
                                                                                active_dl_snapshot
                                                                                    .is_some();
                                                                            if ui
                                                                                .button(t_pub(
                                                                                    MsgKey::MonitorDlBtn,
                                                                                ))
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
                                                                    && let Some((_, _, done, tot)) =
                                                                        &active_dl_snapshot
                                                                {
                                                                    let denom = if *tot > 0 {
                                                                        *tot
                                                                    } else {
                                                                        asset.size
                                                                    };
                                                                    let frac = (denom > 0).then(
                                                                        || {
                                                                            (*done as f64
                                                                                / denom as f64)
                                                                                .clamp(0.0, 1.0)
                                                                        },
                                                                    );
                                                                    ui.progress(frac).w_fill();
                                                                }
                                                            });
                                                    }
                                                }
                                            },
                                        );

                                        // Release notes card (Markdown rendered via native cpui::RichText)
                                        sheet_card(ui, p, &t_pub(MsgKey::MonitorDetailNotes), |ui| {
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
                                                        ui.text(t_pub(MsgKey::MonitorDetailNoNotes))
                                                            .text_size(FS_SUB)
                                                            .text_color(p.text3);
                                                    } else if let Some(clicked) =
                                                        markdown::render_markdown_notes(
                                                            ui, p, body_clean,
                                                        )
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
                                        sheet_card(
                                            ui,
                                            p,
                                            &t_pub(MsgKey::MonitorDetailCommits),
                                            |ui| {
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
                                            },
                                        );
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
                                let (web_lbl, web_url) = if let Some(rel) =
                                    snap.as_ref().and_then(|s| s.latest_release.as_ref())
                                {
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
                                if ghost_accent_btn(
                                    ui,
                                    p,
                                    &web_lbl,
                                    Some(IconName::ArrowUpRight),
                                ) {
                                    open_url = Some(web_url);
                                }

                                ui.row().items_center().gap(6.0).body(|ui| {
                                    if ui
                                        .button(t_pub(MsgKey::MonitorDetailEdit))
                                        .outline()
                                        .small()
                                        .clicked()
                                    {
                                        open_edit = true;
                                    }
                                    const RECHECK_BTN_W: f32 = 96.0;
                                    if is_busy {
                                        ui.row()
                                            .w(RECHECK_BTN_W)
                                            .h(28.0)
                                            .rounded(R_CTRL)
                                            .bg(p.l0)
                                            .border(1.0, p.outline)
                                            .items_center()
                                            .justify_center()
                                            .gap(6.0)
                                            .body(|ui| {
                                                ui.spinner().size(12.0);
                                                ui.text(t_pub(MsgKey::MonitorChecking))
                                                    .text_size(FS_CTRL)
                                                    .text_color(p.text2);
                                            });
                                    } else if ui
                                        .button(t_pub(MsgKey::MonitorDetailRecheck))
                                        .outline()
                                        .small()
                                        .w(RECHECK_BTN_W)
                                        .clicked()
                                    {
                                        recheck = true;
                                    }
                                });
                            });
                    });
                });
            });
    });

    if let Some(url) = open_url {
        crate::ui::pages::settings_page::open_shell_target(&url);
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
        let _ = service::save_store(&state.monitor.store);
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
// Modal: Unified Scan of Installed Open-Source Apps & AI Tool Plugins/Skills
// ============================================================================

pub fn render_ai_scan_modal(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if ui.dialog_dismissed("monitor_ai_scan_modal")
        && let Some(m) = state.monitor.ai_scan_modal.as_mut()
    {
        m.closing = true;
    }
    let Some(mut modal) = state.monitor.ai_scan_modal.take() else {
        return;
    };

    let mut close_req = false;
    let mut import_req = false;
    let mut pick_single: Option<(TargetKind, String, Option<String>)> = None;
    let mut select_all_req = false;
    let mut clear_sel_req = false;
    let mut drawn = false;

    ui.dialog("monitor_ai_scan_modal").body(|ui| {
        drawn = true;
        ui.column().w(430.0).gap(10.0).body(|ui| {
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .gap(8.0)
                .body(|ui| {
                    ui.text(t_pub(MsgKey::MonitorAiScanTitle))
                        .text_size(FS_MODAL)
                        .font_semibold()
                        .text_color(p.text1);
                    if ghost_icon_btn(
                        ui,
                        p,
                        IconName::Close,
                        &t_pub(MsgKey::BtnClose),
                        false,
                        false,
                    ) {
                        close_req = true;
                    }
                });

            if modal.scanning {
                ui.column()
                    .w_fill()
                    .h(256.0)
                    .justify_center()
                    .items_center()
                    .gap(10.0)
                    .body(|ui| {
                        ui.spinner().size(20.0);
                        ui.text(t_pub(MsgKey::MonitorAiScanScanning))
                            .text_size(FS_CTRL)
                            .text_color(p.text2);
                    });
            } else {
                // Segmented tabs: Installed Apps / AI Plugins & Skills
                let apps_lbl = format!(
                    "{} ({})",
                    t_pub(MsgKey::MonitorAiScanTabApps),
                    modal.apps.len()
                );
                let ai_lbl = format!(
                    "{} ({})",
                    t_pub(MsgKey::MonitorAiScanTabAi),
                    modal.items.len()
                );
                let _ = segmented_choice(
                    ui,
                    p,
                    &mut modal.tab,
                    &[
                        (LocalScanTab::InstalledApps, apps_lbl.as_str()),
                        (LocalScanTab::AiAddons, ai_lbl.as_str()),
                    ],
                );

                // Search bar + Select All / Clear
                ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                    ui.text_input(&mut modal.query)
                        .placeholder(t_pub(MsgKey::MonitorAiScanSearchPh))
                        .small()
                        .w(Sizing::FILL);
                    if ghost_accent_btn(ui, p, &t_pub(MsgKey::MonitorAiScanSelectAll), None) {
                        select_all_req = true;
                    }
                    if ghost_accent_btn(ui, p, &t_pub(MsgKey::MonitorAiScanClearSel), None) {
                        clear_sel_req = true;
                    }
                });

                let q_low = modal.query.trim().to_ascii_lowercase();

                match modal.tab {
                    LocalScanTab::InstalledApps => {
                        if modal.apps.is_empty() {
                            ui.column()
                                .w_fill()
                                .h(240.0)
                                .justify_center()
                                .items_center()
                                .body(|ui| {
                                    ui.empty(t_pub(MsgKey::MonitorAiScanAppsEmpty))
                                        .icon(IconName::Search);
                                });
                        } else {
                            ui.text(t_pub(MsgKey::MonitorAiScanAppsHint))
                                .text_size(FS_META)
                                .text_color(p.text3);
                            let mut matched = 0usize;
                            ui.scroll().w_fill().h(240.0).body(|ui| {
                                ui.column().w_fill().gap(6.0).body(|ui| {
                                    for item in &mut modal.apps {
                                        if !q_low.is_empty() {
                                            let hit_name = item
                                                .candidate
                                                .display_name
                                                .to_ascii_lowercase()
                                                .contains(&q_low);
                                            let hit_slug =
                                                item.candidate.github_slug.as_ref().is_some_and(
                                                    |(o, r)| {
                                                        format!("{o}/{r}")
                                                            .to_ascii_lowercase()
                                                            .contains(&q_low)
                                                    },
                                                );
                                            if !hit_name && !hit_slug {
                                                continue;
                                            }
                                        }
                                        matched += 1;
                                        let disabled = item.already_tracked
                                            || item.candidate.github_slug.is_none();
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
                                        let prev_sel = item.selected;
                                        let row_resp = row.body_with_response(|ui| {
                                            let mut cb = ui.checkbox(&mut item.selected, "");
                                            if disabled {
                                                cb = cb.disabled(true);
                                            }
                                            drop(cb);

                                            ui.column().w(Sizing::FILL).gap(2.0).body(|ui| {
                                                ui.row().w_fill().items_center().gap(6.0).body(
                                                    |ui| {
                                                        let mut dn_el = ui
                                                            .text(&item.candidate.display_name)
                                                            .text_size(FS_CTRL)
                                                            .font_medium()
                                                            .text_color(p.text1)
                                                            .truncate();
                                                        if text_display_cols(
                                                            &item.candidate.display_name,
                                                        ) >= 18
                                                        {
                                                            dn_el = dn_el.tooltip(
                                                                &item.candidate.display_name,
                                                            );
                                                        }
                                                        drop(dn_el);
                                                        if let Some(v) = &item.candidate.version {
                                                            ui.text(v)
                                                                .text_size(FS_META)
                                                                .tabular_nums(true)
                                                                .text_color(p.text3);
                                                        }
                                                    },
                                                );
                                                if let Some((o, r)) = &item.candidate.github_slug {
                                                    let slug = format!("{o}/{r}");
                                                    let mut sl_el = ui
                                                        .text(&slug)
                                                        .text_size(FS_META)
                                                        .text_color(p.text3)
                                                        .truncate();
                                                    if text_display_cols(&slug) >= 20 {
                                                        sl_el = sl_el.tooltip(&slug);
                                                    }
                                                    drop(sl_el);
                                                } else {
                                                    ui.text(t_pub(MsgKey::MonitorAiScanNoRepo))
                                                        .text_size(FS_META)
                                                        .text_color(p.warning);
                                                }
                                            });

                                            if item.already_tracked {
                                                pill_tag(
                                                    ui,
                                                    p,
                                                    &t_pub(MsgKey::MonitorAiScanTracked),
                                                    TagTone::Neutral,
                                                );
                                            } else if item.candidate.github_slug.is_none()
                                                && ui
                                                    .button(t_pub(MsgKey::MonitorAiScanPickOne))
                                                    .small()
                                                    .clicked()
                                            {
                                                if let Some(exe) = &item.candidate.exe_path {
                                                    pick_single = Some((
                                                        TargetKind::Exe,
                                                        exe.clone(),
                                                        Some(item.candidate.display_name.clone()),
                                                    ));
                                                } else if let Some(dir) =
                                                    &item.candidate.install_dir
                                                {
                                                    pick_single = Some((
                                                        TargetKind::Directory,
                                                        dir.clone(),
                                                        Some(item.candidate.display_name.clone()),
                                                    ));
                                                }
                                            }
                                        });
                                        if !disabled
                                            && row_resp.clicked()
                                            && item.selected == prev_sel
                                        {
                                            item.selected = !item.selected;
                                        }
                                    }
                                    if matched == 0 {
                                        ui.column().w_fill().py(40.0).items_center().body(|ui| {
                                            ui.empty(t_pub(MsgKey::MonitorNoMatch))
                                                .icon(IconName::Search);
                                        });
                                    }
                                });
                            });
                        }
                    }
                    LocalScanTab::AiAddons => {
                        if modal.items.is_empty() {
                            ui.column()
                                .w_fill()
                                .h(256.0)
                                .justify_center()
                                .items_center()
                                .body(|ui| {
                                    ui.empty(t_pub(MsgKey::MonitorAiScanEmpty))
                                        .icon(IconName::Search);
                                });
                        } else {
                            let mut matched = 0usize;
                            ui.scroll().w_fill().h(256.0).body(|ui| {
                                ui.column().w_fill().gap(6.0).body(|ui| {
                                    for item in &mut modal.items {
                                        if !q_low.is_empty() {
                                            let hit_name = item
                                                .candidate
                                                .display_name
                                                .to_ascii_lowercase()
                                                .contains(&q_low)
                                                || item
                                                    .candidate
                                                    .tool_name
                                                    .to_ascii_lowercase()
                                                    .contains(&q_low);
                                            let hit_slug =
                                                item.candidate.github_slug.as_ref().is_some_and(
                                                    |(o, r)| {
                                                        format!("{o}/{r}")
                                                            .to_ascii_lowercase()
                                                            .contains(&q_low)
                                                    },
                                                );
                                            if !hit_name && !hit_slug {
                                                continue;
                                            }
                                        }
                                        matched += 1;
                                        let disabled = item.already_tracked
                                            || item.candidate.github_slug.is_none();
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
                                        let prev_sel = item.selected;
                                        let row_resp = row.body_with_response(|ui| {
                                            let mut cb = ui.checkbox(&mut item.selected, "");
                                            if disabled {
                                                cb = cb.disabled(true);
                                            }
                                            drop(cb);

                                            ui.column().w(Sizing::FILL).gap(2.0).body(|ui| {
                                                ui.row().w_fill().items_center().gap(6.0).body(
                                                    |ui| {
                                                        let mut dn_el = ui
                                                            .text(&item.candidate.display_name)
                                                            .text_size(FS_CTRL)
                                                            .font_medium()
                                                            .text_color(p.text1)
                                                            .truncate();
                                                        if text_display_cols(
                                                            &item.candidate.display_name,
                                                        ) >= 18
                                                        {
                                                            dn_el = dn_el.tooltip(
                                                                &item.candidate.display_name,
                                                            );
                                                        }
                                                        drop(dn_el);
                                                        pill_tag(
                                                            ui,
                                                            p,
                                                            item.candidate.tool_name,
                                                            TagTone::Neutral,
                                                        );
                                                        if let Some(v) = &item.candidate.version {
                                                            ui.text(v)
                                                                .text_size(FS_META)
                                                                .tabular_nums(true)
                                                                .text_color(p.text3);
                                                        }
                                                    },
                                                );
                                                if let Some((o, r)) = &item.candidate.github_slug {
                                                    let slug = format!("{o}/{r}");
                                                    let mut sl_el = ui
                                                        .text(&slug)
                                                        .text_size(FS_META)
                                                        .text_color(p.text3)
                                                        .truncate();
                                                    if text_display_cols(&slug) >= 20 {
                                                        sl_el = sl_el.tooltip(&slug);
                                                    }
                                                    drop(sl_el);
                                                } else {
                                                    ui.text(t_pub(MsgKey::MonitorAiScanNoRepo))
                                                        .text_size(FS_META)
                                                        .text_color(p.warning);
                                                }
                                            });

                                            if item.already_tracked {
                                                pill_tag(
                                                    ui,
                                                    p,
                                                    &t_pub(MsgKey::MonitorAiScanTracked),
                                                    TagTone::Neutral,
                                                );
                                            } else if item.candidate.github_slug.is_none()
                                                && ui
                                                    .button(t_pub(MsgKey::MonitorAiScanPickOne))
                                                    .small()
                                                    .clicked()
                                            {
                                                pick_single = Some((
                                                    TargetKind::Directory,
                                                    item.candidate
                                                        .install_dir
                                                        .to_string_lossy()
                                                        .to_string(),
                                                    None,
                                                ));
                                            }
                                        });
                                        if !disabled
                                            && row_resp.clicked()
                                            && item.selected == prev_sel
                                        {
                                            item.selected = !item.selected;
                                        }
                                    }
                                    if matched == 0 {
                                        ui.column().w_fill().py(40.0).items_center().body(|ui| {
                                            ui.empty(t_pub(MsgKey::MonitorNoMatch))
                                                .icon(IconName::Search);
                                        });
                                    }
                                });
                            });
                        }
                    }
                }
            }

            ui.separator();
            let sel_apps = modal
                .apps
                .iter()
                .filter(|i| i.selected && !i.already_tracked && i.candidate.github_slug.is_some())
                .count();
            let sel_addons = modal
                .items
                .iter()
                .filter(|i| i.selected && !i.already_tracked && i.candidate.github_slug.is_some())
                .count();
            let selected_cnt = sel_apps + sel_addons;
            ui.row()
                .w_fill()
                .justify_end()
                .items_center()
                .gap(8.0)
                .body(|ui| {
                    if ui.button(t_pub(MsgKey::CommonCancel)).small().clicked() {
                        close_req = true;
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
                        import_req = true;
                    }
                });
        });
    });

    if select_all_req {
        match modal.tab {
            LocalScanTab::InstalledApps => {
                for it in &mut modal.apps {
                    if !it.already_tracked && it.candidate.github_slug.is_some() {
                        it.selected = true;
                    }
                }
            }
            LocalScanTab::AiAddons => {
                for it in &mut modal.items {
                    if !it.already_tracked && it.candidate.github_slug.is_some() {
                        it.selected = true;
                    }
                }
            }
        }
    }
    if clear_sel_req {
        match modal.tab {
            LocalScanTab::InstalledApps => {
                for it in &mut modal.apps {
                    it.selected = false;
                }
            }
            LocalScanTab::AiAddons => {
                for it in &mut modal.items {
                    it.selected = false;
                }
            }
        }
    }

    if let Some((kind, path_str, note_hint)) = pick_single {
        if let Some(d) = state.monitor.add_drawer.as_mut() {
            d.target_kind = kind;
            d.local_path = path_str;
            d.last_probed_path.clear();
            d.last_suggested_query.clear();
            d.suggestions.clear();
            d.repo_input.clear();
            d.repo_auto_filled = false;
            if let Some(n) = note_hint
                && d.note_name.trim().is_empty()
            {
                d.note_name = n;
            }
            d.error = None;
        } else {
            let mut drawer = MonitorAddDrawer::new_empty(kind);
            drawer.local_path = path_str;
            if let Some(n) = note_hint {
                drawer.note_name = n;
            }
            state.monitor.add_drawer = Some(drawer);
            state.open_dialog_queue.push("monitor_add_drawer");
        }
        modal.closing = true;
        ui.close_dialog("monitor_ai_scan_modal");
    } else if import_req {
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
            });
            added += 1;
        }

        for item in &modal.items {
            if !item.selected || item.already_tracked {
                continue;
            }
            let Some((owner, repo_name)) = &item.candidate.github_slug else {
                continue;
            };
            let path_str = item.candidate.install_dir.to_string_lossy().to_string();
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
            });
            added += 1;
        }
        modal.closing = true;
        ui.close_dialog("monitor_ai_scan_modal");
        if let Some(d) = state.monitor.add_drawer.as_mut()
            && !d.closing
        {
            d.closing = true;
            ui.close_dialog("monitor_add_drawer");
        }
        if let Err(err) = service::save_store(&state.monitor.store) {
            state.toast(ToastKind::Error, err);
        } else if added > 0 {
            state.monitor.frozen_order = None;
            state.toast(
                ToastKind::Success,
                t_args(MsgKey::MonitorAiScanImported, &[&added.to_string()]),
            );
            start_check_all(state);
        }
    } else if close_req {
        modal.closing = true;
        ui.close_dialog("monitor_ai_scan_modal");
    }

    if !(modal.closing && !drawn) {
        state.monitor.ai_scan_modal = Some(modal);
    }
}
