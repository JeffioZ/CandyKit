use super::*;

fn code_box(ui: &mut Ui<'_>, p: &CandyPalette, text: &str) {
    render_mono_path_box(ui, p, text, R_CTRL);
}

pub fn render_detail_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let Some(target) = state.startup.detail.clone() else {
        return;
    };
    if ui.dialog_dismissed("startup_detail_drawer") {
        state.startup.detail_closing = true;
    }

    let mut request_close = false;
    let mut open_file_req: Option<String> = None;
    let mut open_reg_req: Option<String> = None;
    let mut open_sched_req = false;
    let mut copy_req: Option<String> = None;
    let mut delete_app_req: Option<String> = None;
    let mut run_task_req: Option<(String, String)> = None;
    let mut svc_type_req: Option<(ServiceItem, ServiceStartType)> = None;
    let mut svc_ctrl_req: Option<(ServiceItem, ServiceAction)> = None;

    let copied_active = state
        .startup
        .copied_until
        .is_some_and(|until| Instant::now() < until);

    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);

    let mut drawn = false;
    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui
            .sheet("startup_detail_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                ui.with_theme_body(inner_th, |ui| match &target {
                    StartupDetailTarget::App(id) => {
                        let Some(item) = state
                            .startup
                            .snapshot
                            .apps
                            .iter()
                            .find(|a| &a.id == id)
                            .cloned()
                        else {
                            request_close = true;
                            return;
                        };
                        ui.column().fill().body(|ui| {
                            if drawer_header(ui, p, &item.name) {
                                request_close = true;
                            }
                            ui.scroll()
                                .w_fill()
                                .h(Sizing::FILL)
                                .py(12.0)
                                .pr(10.0)
                                .gap(12.0)
                                .body(|ui| {
                                    sheet_card(ui, p, "", |ui| {
                                        drawer_kv_group(ui, |ui| {
                                            drawer_kv_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupKvPublisher),
                                                &item.publisher,
                                            );
                                            ui.separator();
                                            let loc_s = if item.requires_admin {
                                                format!(
                                                    "{} ({})",
                                                    loc_label(item.location),
                                                    t_pub(MsgKey::StartupNeedsAdmin)
                                                )
                                            } else {
                                                loc_label(item.location)
                                            };
                                            drawer_kv_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupKvLocation),
                                                &loc_s,
                                            );
                                            ui.separator();
                                            drawer_kv_pill_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupKvSig),
                                                &t_pub(if item.signed {
                                                    MsgKey::StartupSigned
                                                } else {
                                                    MsgKey::StartupUnsigned
                                                }),
                                                if item.signed {
                                                    TagTone::Success
                                                } else {
                                                    TagTone::Neutral
                                                },
                                            );
                                            ui.separator();
                                            let (st_s, st_tone) = if item.broken {
                                                (
                                                    t_pub(MsgKey::StartupStatusBroken),
                                                    TagTone::Warning,
                                                )
                                            } else if item.enabled {
                                                (
                                                    t_pub(MsgKey::StartupStatusEnabled),
                                                    TagTone::Success,
                                                )
                                            } else {
                                                (
                                                    t_pub(MsgKey::StartupStatusDisabled),
                                                    TagTone::Neutral,
                                                )
                                            };
                                            drawer_kv_pill_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupKvState),
                                                &st_s,
                                                st_tone,
                                            );
                                        });
                                    });
                                    sheet_card(ui, p, crate::t_str(MsgKey::StartupKvCmd), |ui| {
                                        ui.column().w_fill().gap(8.0).body(|ui| {
                                            code_box(ui, p, &item.command);
                                            ui.row().w_fill().gap(6.0).body(|ui| {
                                                if !item.target_path.is_empty()
                                                    && !item.broken
                                                    && ghost_accent_btn(
                                                        ui,
                                                        p,
                                                        crate::t_str(MsgKey::CtxmOpenFileLoc),
                                                        None,
                                                    )
                                                {
                                                    open_file_req = Some(item.target_path.clone());
                                                }
                                                let copy_lbl = if copied_active {
                                                    t_pub(MsgKey::StartupCopied)
                                                } else {
                                                    t_pub(MsgKey::StartupCopyCmd)
                                                };
                                                if ghost_accent_btn(ui, p, &copy_lbl, None) {
                                                    copy_req = Some(item.command.clone());
                                                }
                                            });
                                            ui.text(crate::t_str(MsgKey::StartupKvSource))
                                                .text_size(FS_SUB)
                                                .font_medium()
                                                .text_color(p.text2);
                                            code_box(ui, p, &item.reg_source);
                                            if item.reg_source.starts_with("HK") {
                                                ui.row().w_fill().gap(6.0).body(|ui| {
                                                    if ghost_accent_btn(
                                                        ui,
                                                        p,
                                                        crate::t_str(MsgKey::CtxmOpenReg),
                                                        None,
                                                    ) {
                                                        open_reg_req =
                                                            Some(item.reg_source.clone());
                                                    }
                                                });
                                            }
                                        });
                                    });
                                });
                            ui.separator();
                            let pending_del = state
                                .startup
                                .pending_ops
                                .contains_key(&format!("app_del:{}", item.id));
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .pt(10.0)
                                .body(|ui| {
                                    if item.location != StartupLocation::Uwp {
                                        if ui
                                            .button(t_pub(MsgKey::StartupDelAppBtn))
                                            .danger()
                                            .small()
                                            .disabled(state.startup.op_busy || pending_del)
                                            .clicked()
                                        {
                                            delete_app_req = Some(item.id.clone());
                                        }
                                    } else {
                                        ui.spacer();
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
                    }
                    StartupDetailTarget::Task(id) => {
                        let Some(t) = state
                            .startup
                            .snapshot
                            .tasks
                            .iter()
                            .find(|x| &x.id == id)
                            .cloned()
                        else {
                            request_close = true;
                            return;
                        };
                        ui.column().fill().body(|ui| {
                            if drawer_header(ui, p, &t.name) {
                                request_close = true;
                            }
                            ui.scroll()
                                .w_fill()
                                .h(Sizing::FILL)
                                .py(12.0)
                                .pr(10.0)
                                .gap(12.0)
                                .body(|ui| {
                                    sheet_card(ui, p, "", |ui| {
                                        drawer_kv_group(ui, |ui| {
                                            drawer_kv_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupTaskAuthor),
                                                &t.author,
                                            );
                                            ui.separator();
                                            drawer_kv_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupTaskTrigger),
                                                &t.trigger_text,
                                            );
                                            ui.separator();
                                            let res_s = format!(
                                                "{} · {}",
                                                t.last_run,
                                                crate::startup::tasks::format_result_code(
                                                    t.last_result_code,
                                                    state.lang
                                                )
                                            );
                                            drawer_kv_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupTaskLast),
                                                &res_s,
                                            );
                                            ui.separator();
                                            drawer_kv_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupTaskNext),
                                                &t.next_run,
                                            );
                                        });
                                    });
                                    sheet_card(
                                        ui,
                                        p,
                                        crate::t_str(MsgKey::StartupTaskExec),
                                        |ui| {
                                            ui.column().w_fill().gap(8.0).body(|ui| {
                                                let cmd_s = if t.command.is_empty() {
                                                    "—"
                                                } else {
                                                    &t.command
                                                };
                                                code_box(ui, p, cmd_s);
                                                ui.row().w_fill().gap(6.0).body(|ui| {
                                                    if !t.target_path.is_empty()
                                                        && ghost_accent_btn(
                                                            ui,
                                                            p,
                                                            crate::t_str(MsgKey::CtxmOpenFileLoc),
                                                            None,
                                                        )
                                                    {
                                                        open_file_req = Some(t.target_path.clone());
                                                    }
                                                    if !t.command.is_empty() {
                                                        let copy_lbl = if copied_active {
                                                            t_pub(MsgKey::StartupCopied)
                                                        } else {
                                                            t_pub(MsgKey::StartupCopyCmd)
                                                        };
                                                        if ghost_accent_btn(ui, p, &copy_lbl, None)
                                                        {
                                                            copy_req = Some(t.command.clone());
                                                        }
                                                    }
                                                    if ghost_accent_btn(
                                                        ui,
                                                        p,
                                                        crate::t_str(MsgKey::StartupOpenTaskschd),
                                                        None,
                                                    ) {
                                                        open_sched_req = true;
                                                    }
                                                });
                                                ui.text(crate::t_str(MsgKey::StartupTaskPath))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                code_box(ui, p, &t.folder);
                                            });
                                        },
                                    );
                                });
                            ui.separator();
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .pt(10.0)
                                .body(|ui| {
                                    let mut run_btn = ui
                                        .button(t_pub(MsgKey::StartupTaskRunNow))
                                        .outline()
                                        .small();
                                    if state.startup.op_busy {
                                        run_btn = run_btn.disabled(true);
                                    }
                                    if run_btn.clicked() && !state.startup.op_busy {
                                        run_task_req = Some((t.full_path.clone(), t.name.clone()));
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
                    }
                    StartupDetailTarget::Service(id) => {
                        let Some(s) = state
                            .startup
                            .snapshot
                            .services
                            .iter()
                            .find(|x| &x.id == id)
                            .cloned()
                        else {
                            request_close = true;
                            return;
                        };
                        let pending_type = state
                            .startup
                            .pending_ops
                            .get(&format!("svc_type:{}", s.id))
                            .and_then(|op| match op {
                                PendingStartupOp::ServiceStartType { start_type, .. } => {
                                    Some(*start_type)
                                }
                                _ => None,
                            });
                        let cur_type = pending_type.unwrap_or(s.start_type);
                        let type_idx = match cur_type {
                            ServiceStartType::Auto => 0,
                            ServiceStartType::DelayedAuto => 1,
                            ServiceStartType::Manual => 2,
                            ServiceStartType::Disabled => 3,
                        };

                        ui.column().fill().body(|ui| {
                            if drawer_header(ui, p, &s.display_name) {
                                request_close = true;
                            }
                            ui.scroll()
                                .w_fill()
                                .h(Sizing::FILL)
                                .py(12.0)
                                .pr(10.0)
                                .gap(12.0)
                                .body(|ui| {
                                    if s.is_protected {
                                        ui.alert(t_pub(MsgKey::StartupSvcProtectedAlert)).warning();
                                    } else if s.is_microsoft {
                                        ui.alert(t_pub(MsgKey::StartupSvcMsAlert)).warning();
                                    }

                                    sheet_card(ui, p, "", |ui| {
                                        drawer_kv_group(ui, |ui| {
                                            drawer_kv_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupSvcId),
                                                &s.service_name,
                                            );
                                            ui.separator();
                                            let run_s = if let Some(pid) = s.pid {
                                                format!(
                                                    "{} (PID {pid})",
                                                    t_pub(MsgKey::StartupStateRunning)
                                                )
                                            } else {
                                                t_pub(MsgKey::StartupStateStopped)
                                            };
                                            drawer_kv_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupKvState),
                                                &run_s,
                                            );
                                            ui.separator();
                                            drawer_kv_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::StartupSvcAccount),
                                                if s.account.is_empty() {
                                                    "—"
                                                } else {
                                                    &s.account
                                                },
                                            );
                                            ui.separator();
                                            ui.row()
                                                .w_fill()
                                                .justify_between()
                                                .items_center()
                                                .gap(12.0)
                                                .py(6.0)
                                                .body(|ui| {
                                                    ui.text(crate::t_str(
                                                        MsgKey::StartupSvcStartType,
                                                    ))
                                                    .text_size(FS_CTRL)
                                                    .text_color(p.text3)
                                                    .truncate();
                                                    let labels = [
                                                        t_pub(MsgKey::StartupSvcAuto),
                                                        t_pub(MsgKey::StartupSvcDelayed),
                                                        t_pub(MsgKey::StartupSvcManual),
                                                        t_pub(MsgKey::StartupSvcDisabled),
                                                    ];
                                                    let refs: Vec<&str> =
                                                        labels.iter().map(String::as_str).collect();
                                                    if let Some(next) = select_index(
                                                        ui,
                                                        type_idx,
                                                        &refs,
                                                        Sizing::Fixed(W_CTRL_SM),
                                                        s.is_protected || state.startup.op_busy,
                                                        None,
                                                    ) {
                                                        let next_st = match next {
                                                            0 => ServiceStartType::Auto,
                                                            1 => ServiceStartType::DelayedAuto,
                                                            2 => ServiceStartType::Manual,
                                                            _ => ServiceStartType::Disabled,
                                                        };
                                                        svc_type_req = Some((s.clone(), next_st));
                                                    }
                                                });
                                        });
                                    });

                                    sheet_card(
                                        ui,
                                        p,
                                        crate::t_str(MsgKey::StartupSvcDescHdr),
                                        |ui| {
                                            ui.column().w_fill().gap(8.0).body(|ui| {
                                                if !s.description.is_empty() {
                                                    ui.text(&s.description)
                                                        .text_size(FS_SUB)
                                                        .text_color(p.text2);
                                                }
                                                ui.text(crate::t_str(MsgKey::StartupSvcBin))
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                code_box(ui, p, &s.binary_path);
                                                ui.row().w_fill().gap(6.0).body(|ui| {
                                                    if !s.target_path.is_empty()
                                                        && ghost_accent_btn(
                                                            ui,
                                                            p,
                                                            crate::t_str(MsgKey::CtxmOpenFileLoc),
                                                            None,
                                                        )
                                                    {
                                                        open_file_req = Some(s.target_path.clone());
                                                    }
                                                    if !s.binary_path.is_empty() {
                                                        let copy_lbl = if copied_active {
                                                            t_pub(MsgKey::StartupCopied)
                                                        } else {
                                                            t_pub(MsgKey::StartupCopyCmd)
                                                        };
                                                        if ghost_accent_btn(ui, p, &copy_lbl, None)
                                                        {
                                                            copy_req = Some(s.binary_path.clone());
                                                        }
                                                    }
                                                });
                                            });
                                        },
                                    );
                                });
                            ui.separator();
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .pt(10.0)
                                .body(|ui| {
                                    ui.row().items_center().gap(6.0).body(|ui| {
                                        let mut toggle_btn = ui
                                            .button(t_pub(if s.running {
                                                MsgKey::StartupSvcStopBtn
                                            } else {
                                                MsgKey::StartupSvcStartBtn
                                            }))
                                            .outline()
                                            .small();
                                        if s.is_protected || state.startup.op_busy {
                                            toggle_btn = toggle_btn.disabled(true);
                                        }
                                        if toggle_btn.clicked()
                                            && !s.is_protected
                                            && !state.startup.op_busy
                                        {
                                            svc_ctrl_req = Some((
                                                s.clone(),
                                                if s.running {
                                                    ServiceAction::Stop
                                                } else {
                                                    ServiceAction::Start
                                                },
                                            ));
                                        }
                                        if s.running {
                                            let mut restart_btn = ui
                                                .button(t_pub(MsgKey::StartupSvcRestartBtn))
                                                .outline()
                                                .small();
                                            if s.is_protected || state.startup.op_busy {
                                                restart_btn = restart_btn.disabled(true);
                                            }
                                            if restart_btn.clicked()
                                                && !s.is_protected
                                                && !state.startup.op_busy
                                            {
                                                svc_ctrl_req =
                                                    Some((s.clone(), ServiceAction::Restart));
                                            }
                                        }
                                    });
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
                    }
                });
            });
    });

    if let Some(path) = open_file_req
        && let Err(err) = crate::startup::open_file_location(&path)
    {
        state.toast(ToastKind::Error, err);
    }
    if let Some(reg) = open_reg_req
        && let Err(err) = crate::startup::open_registry_key(&reg)
    {
        state.toast(ToastKind::Error, err);
    }
    if open_sched_req && let Err(err) = crate::startup::open_task_scheduler() {
        state.toast(ToastKind::Error, err);
    }
    if let Some(txt) = copy_req {
        crate::startup::copy_text_to_clipboard(&txt);
        state.startup.copied_until = Some(Instant::now() + Duration::from_millis(1400));
        // Single-slot timer: the finished task wakes cpui to clear the "copied" state;
        // repeated copies supersede the previous timer instead of stacking threads.
        crate::app::AppRuntime::global()
            .tasks()
            .spawn_latest("startup.copied_reset", |_token| {
                std::thread::sleep(Duration::from_millis(1450));
            });
    }
    if let Some(id) = delete_app_req {
        state.startup.pending_delete_app_id = Some(id);
        state.open_confirm(ConfirmModal::DeleteStartupApp);
    }
    if let Some((full_path, name)) = run_task_req
        && !state.startup.op_busy
    {
        state.startup.op_busy = true;
        crate::app::AppRuntime::global()
            .tasks()
            .spawn_latest(SLOT_STARTUP_OP, move |_token| {
                let result = crate::startup::tasks::run_task_now(&full_path);
                StartupOpResult::RunTaskNow { name, result }
            });
    }
    if let Some((s, next_st)) = svc_type_req {
        let key = format!("svc_type:{}", s.id);
        if next_st == s.start_type {
            state.startup.pending_ops.remove(&key);
        } else {
            let op = PendingStartupOp::ServiceStartType {
                id: s.id.clone(),
                service_name: s.service_name.clone(),
                start_type: next_st,
            };
            if s.is_microsoft && next_st == ServiceStartType::Disabled {
                state.startup.pending_ms_svc_op = Some((
                    t_args(MsgKey::StartupMsSvcDisableTitle, &[&s.display_name]),
                    t_pub(MsgKey::StartupMsSvcDisableDesc),
                    op,
                ));
                state.open_confirm(ConfirmModal::ConfirmMsServiceOp);
            } else {
                state.startup.pending_ops.insert(key, op);
            }
        }
    }
    if let Some((s, action)) = svc_ctrl_req {
        let op = PendingStartupOp::ServiceControl {
            id: s.id.clone(),
            service_name: s.service_name.clone(),
            action,
        };
        if s.is_microsoft && action == ServiceAction::Stop {
            state.startup.pending_ms_svc_op = Some((
                t_args(MsgKey::StartupMsSvcStopTitle, &[&s.display_name]),
                t_pub(MsgKey::StartupMsSvcStopDesc),
                op,
            ));
            state.open_confirm(ConfirmModal::ConfirmMsServiceOp);
        } else {
            let key = op.dedup_key();
            state.startup.pending_ops.insert(key, op);
            request_close = true;
        }
    }

    if request_close {
        state.startup.detail_closing = true;
        ui.close_dialog("startup_detail_drawer");
    } else if state.startup.detail_closing && !drawn {
        state.startup.detail = None;
        state.startup.detail_closing = false;
    }
}

// ============================================================================
// Add Startup App Drawer (404px Sheet)
// ============================================================================

pub fn render_add_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if state.startup.add_drawer.is_none() {
        return;
    }
    if let Some([path]) = ui.file_dialog_result("startup_browse_exe")
        && let Some(d) = state.startup.add_drawer.as_mut()
    {
        let p_str = path.to_string_lossy().into_owned();
        d.command = if p_str.contains(' ') {
            format!("\"{p_str}\"")
        } else {
            p_str
        };
        if d.name.trim().is_empty()
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            d.name = stem.to_string();
        }
        d.error = None;
    }

    if ui.dialog_dismissed("startup_add_drawer") {
        let dirty = state
            .startup
            .add_drawer
            .as_ref()
            .is_some_and(|d| !d.closing && d.is_dirty());
        if dirty {
            ui.open_dialog("startup_add_drawer");
            state.open_confirm(ConfirmModal::DiscardAddStartupDrawer);
        } else if let Some(d) = state.startup.add_drawer.as_mut() {
            d.closing = true;
        }
    }

    let mut request_close = false;
    let mut browse_req = false;
    let mut submit_req = false;
    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);

    let mut drawn = false;
    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui
            .sheet("startup_add_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                let Some(drawer) = state.startup.add_drawer.as_mut() else {
                    return;
                };
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        if drawer_header(ui, p, crate::t_str(MsgKey::StartupAddTitle)) {
                            request_close = true;
                        }

                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .py(12.0)
                            .pr(10.0)
                            .gap(12.0)
                            .body(|ui| {
                                sheet_card(ui, p, "", |ui| {
                                    ui.column().w_fill().gap(4.0).body(|ui| {
                                        ui.text(crate::t_str(MsgKey::StartupAddFieldName))
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text2);
                                        if ui
                                            .text_input(&mut drawer.name)
                                            .placeholder(crate::t_str(MsgKey::StartupAddNamePh))
                                            .small()
                                            .w_fill()
                                            .changed()
                                        {
                                            drawer.error = None;
                                        }
                                    });
                                    ui.column().w_fill().gap(4.0).body(|ui| {
                                        ui.text(crate::t_str(MsgKey::StartupAddFieldCmd))
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text2);
                                        ui.row().w_fill().gap(6.0).body(|ui| {
                                            if ui
                                                .text_input(&mut drawer.command)
                                                .placeholder("C:\\Program Files\\...\\app.exe")
                                                .small()
                                                .w(Sizing::FILL)
                                                .changed()
                                            {
                                                drawer.error = None;
                                            }
                                            if ui
                                                .button(crate::t_str(MsgKey::BtnBrowse))
                                                .small()
                                                .clicked()
                                            {
                                                browse_req = true;
                                            }
                                        });
                                    });
                                    ui.column().w_fill().gap(4.0).body(|ui| {
                                        ui.text(crate::t_str(MsgKey::StartupAddFieldScope))
                                            .text_size(FS_SUB)
                                            .font_medium()
                                            .text_color(p.text2);
                                        let labels = [
                                            t_pub(MsgKey::StartupAddScopeHkcu),
                                            t_pub(MsgKey::StartupAddScopeHklm),
                                        ];
                                        let refs = [labels[0].as_str(), labels[1].as_str()];
                                        if let Some(next) = select_index(
                                            ui,
                                            drawer.loc_idx,
                                            &refs,
                                            Sizing::FILL,
                                            false,
                                            None,
                                        ) {
                                            drawer.loc_idx = next;
                                            drawer.error = None;
                                        }
                                    });
                                });
                            });

                        if let Some(err) = drawer.error.as_deref() {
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
                                    .button(t_pub(MsgKey::StartupAddBtn))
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

    if browse_req {
        crate::ui::prepare_file_dialog(ui, state);
        let dlg = FileDialog::open_file()
            .title(t_pub(MsgKey::CtxBrowseTitle))
            .filter(
                t_pub(MsgKey::CtxFilterPrograms),
                &["exe", "bat", "cmd", "lnk", "ps1"],
            );
        ui.show_file_dialog("startup_browse_exe", dlg);
    }

    if submit_req && let Some(d) = state.startup.add_drawer.as_mut() {
        let name = d.name.trim().to_string();
        let cmd = d.command.trim().to_string();
        let loc = if d.loc_idx == 1 {
            StartupLocation::HklmRun
        } else {
            StartupLocation::HkcuRun
        };
        let dup_existing = state
            .startup
            .snapshot
            .apps
            .iter()
            .any(|a| a.location == loc && a.key_id.eq_ignore_ascii_case(&name));
        let dup_pending = state.startup.pending_ops.values().any(|op| {
            matches!(
                op,
                PendingStartupOp::AddApp {
                    name: n,
                    location: l,
                    ..
                } if *l == loc && n.eq_ignore_ascii_case(&name)
            )
        });
        if name.is_empty() {
            d.error = Some(t_pub(MsgKey::StartupAddErrName));
        } else if cmd.is_empty() {
            d.error = Some(t_pub(MsgKey::StartupAddErrCmd));
        } else if dup_existing || dup_pending {
            d.error = Some(t_args(MsgKey::StartupAddErrDup, &[&name]));
        } else if loc == StartupLocation::HkcuRun {
            match crate::startup::apps::add_startup_app(loc, &name, &cmd) {
                Ok(()) => {
                    d.closing = true;
                    ui.close_dialog("startup_add_drawer");
                    start_async_scan(state, false);
                    state.toast(ToastKind::Success, t_args(MsgKey::StartupAddDone, &[&name]));
                }
                Err(err) => {
                    d.error = Some(err);
                }
            }
        } else {
            d.closing = true;
            ui.close_dialog("startup_add_drawer");
            let toast_name = name.clone();
            let op = PendingStartupOp::AddApp {
                name,
                command: cmd,
                location: loc,
            };
            state.startup.pending_ops.insert(op.dedup_key(), op);
            state.toast(
                ToastKind::Info,
                t_args(MsgKey::StartupAddQueued, &[&toast_name]),
            );
        }
    }

    if request_close {
        let dirty = state
            .startup
            .add_drawer
            .as_ref()
            .is_some_and(|d| d.is_dirty());
        if dirty {
            state.open_confirm(ConfirmModal::DiscardAddStartupDrawer);
        } else {
            if let Some(d) = state.startup.add_drawer.as_mut() {
                d.closing = true;
            }
            ui.close_dialog("startup_add_drawer");
        }
    } else if state.startup.add_drawer.as_ref().is_some_and(|d| d.closing) && !drawn {
        state.startup.add_drawer = None;
    }
}
