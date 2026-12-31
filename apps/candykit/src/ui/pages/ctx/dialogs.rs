use super::*;

pub(super) struct RestoreDefaultsDialogSpec<'a> {
    pub(super) dialog_id: &'a str,
    pub(super) title: String,
    pub(super) desc: String,
    pub(super) baseline_note: String,
    pub(super) missing_defaults: &'a [String],
    pub(super) defaults_ok_text: String,
    pub(super) default_pills_per_row: usize,
    pub(super) enabled_third: &'a [String],
    pub(super) already_default_text: String,
    pub(super) custom_checkbox_label: Option<String>,
    pub(super) confirm_btn_label: String,
    pub(super) has_changes: bool,
    pub(super) op_busy: bool,
}

/// Shared, full-width Restore System Defaults preview dialog for both New Menu and Send To.
/// Returns `(close_requested, confirm_requested)`.
pub(super) fn render_restore_defaults_dialog(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    spec: &RestoreDefaultsDialogSpec<'_>,
    keep_custom: &mut bool,
) -> (bool, bool) {
    let mut close_req = false;
    let mut confirm_req = false;
    let hc = crate::theme::contrast::active();
    let card_bg = if hc {
        p.l0
    } else if p.dark {
        p.l2
    } else {
        p.l0
    };

    ui.dialog(spec.dialog_id).body(|ui| {
        ui.column().w_fill().gap(14.0).body(|ui| {
            // Header: title + concise description
            ui.column().w_fill().gap(4.0).body(|ui| {
                ui.text(&spec.title)
                    .text_size(FS_MODAL)
                    .font_semibold()
                    .text_color(p.text1);
                ui.text(&spec.desc).text_size(FS_CTRL).text_color(p.text2);
            });

            if spec.has_changes {
                ui.scroll().w_fill().max_h(260.0).body(|ui| {
                    ui.column().w_fill().gap(10.0).body(|ui| {
                        // Section 1: Windows defaults (prominent pills when restoring, compact check row when already OK)
                        ui.column()
                            .w_fill()
                            .bg(card_bg)
                            .border(1.0, p.outline)
                            .rounded(R_SHEET_CARD)
                            .px(12.0)
                            .py(10.0)
                            .gap(8.0)
                            .body(|ui| {
                                if !spec.missing_defaults.is_empty() {
                                    ui.row()
                                        .w_fill()
                                        .justify_between()
                                        .items_center()
                                        .gap(8.0)
                                        .body(|ui| {
                                            ui.row().items_center().gap(6.0).body(|ui| {
                                                ui.icon(IconName::Check)
                                                    .size(14.0)
                                                    .text_color(p.success);
                                                ui.text(crate::t_str(MsgKey::CtxRestoreSectionAdd))
                                                    .text_size(FS_CTRL)
                                                    .font_semibold()
                                                    .text_color(p.text1);
                                            });
                                            pill_tag(
                                                ui,
                                                p,
                                                &t_args(
                                                    MsgKey::CtxRestoreCountBadge,
                                                    &[&spec.missing_defaults.len().to_string()],
                                                ),
                                                TagTone::Success,
                                            );
                                        });
                                    let per_row = spec.default_pills_per_row.max(1);
                                    ui.column().w_fill().gap(6.0).body(|ui| {
                                        for chunk in spec.missing_defaults.chunks(per_row) {
                                            ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                                for item in chunk {
                                                    pill_tag(ui, p, item, TagTone::Success);
                                                }
                                            });
                                        }
                                    });
                                    ui.text(&spec.baseline_note)
                                        .text_size(FS_META)
                                        .text_color(p.text3);
                                } else {
                                    ui.row().w_fill().items_center().gap(8.0).body(|ui| {
                                        ui.icon(IconName::Check).size(14.0).text_color(p.success);
                                        ui.text(&spec.defaults_ok_text)
                                            .text_size(FS_SUB)
                                            .text_color(p.text2);
                                    });
                                }
                            });

                        // Section 2: Third-party items to non-destructively disable (only shown when non-empty)
                        if !spec.enabled_third.is_empty() {
                            ui.column()
                                .w_fill()
                                .bg(card_bg)
                                .border(1.0, p.outline)
                                .rounded(R_SHEET_CARD)
                                .px(12.0)
                                .py(10.0)
                                .gap(8.0)
                                .body(|ui| {
                                    ui.row()
                                        .w_fill()
                                        .justify_between()
                                        .items_center()
                                        .gap(8.0)
                                        .body(|ui| {
                                            ui.row().items_center().gap(6.0).body(|ui| {
                                                ui.icon(IconName::Info)
                                                    .size(14.0)
                                                    .text_color(p.warning);
                                                ui.text(crate::t_str(
                                                    MsgKey::CtxRestoreSectionDisable,
                                                ))
                                                .text_size(FS_CTRL)
                                                .font_semibold()
                                                .text_color(p.text1);
                                            });
                                            pill_tag(
                                                ui,
                                                p,
                                                &t_args(
                                                    MsgKey::CtxRestoreCountBadge,
                                                    &[&spec.enabled_third.len().to_string()],
                                                ),
                                                TagTone::Warning,
                                            );
                                        });
                                    let preview_limit = 8usize;
                                    let shown = &spec.enabled_third
                                        [..spec.enabled_third.len().min(preview_limit)];
                                    ui.column().w_fill().gap(6.0).body(|ui| {
                                        for chunk in shown.chunks(2) {
                                            ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                                for item in chunk {
                                                    pill_tag(ui, p, item, TagTone::Warning);
                                                }
                                            });
                                        }
                                        if spec.enabled_third.len() > preview_limit {
                                            let rem = spec.enabled_third.len() - preview_limit;
                                            ui.text(t_args(
                                                MsgKey::CtxRestoreMoreItems,
                                                &[&rem.to_string()],
                                            ))
                                            .text_size(FS_META)
                                            .text_color(p.text3);
                                        }
                                    });
                                });
                        }
                    });
                });
            } else {
                ui.column()
                    .w_fill()
                    .bg(card_bg)
                    .border(1.0, p.outline)
                    .rounded(R_SHEET_CARD)
                    .px(14.0)
                    .py(16.0)
                    .items_center()
                    .gap(6.0)
                    .body(|ui| {
                        ui.row().items_center().gap(6.0).body(|ui| {
                            ui.icon(IconName::Check).size(15.0).text_color(p.success);
                            ui.text(&spec.already_default_text)
                                .text_size(FS_CTRL)
                                .font_medium()
                                .text_color(p.text1);
                        });
                        ui.text(&spec.baseline_note)
                            .text_size(FS_META)
                            .text_color(p.text3);
                    });
            }

            if let Some(lbl) = &spec.custom_checkbox_label {
                ui.checkbox(keep_custom, lbl);
            }

            ui.separator();

            ui.row()
                .w_fill()
                .justify_end()
                .items_center()
                .gap(8.0)
                .body(|ui| {
                    let cancel_resp = ui
                        .button(crate::t_str(MsgKey::CommonCancel))
                        .small()
                        .response();
                    if cancel_resp.clicked() {
                        close_req = true;
                    }
                    let mut ok_btn = ui.button(&spec.confirm_btn_label).primary().small();
                    if !spec.has_changes || spec.op_busy {
                        ok_btn = ok_btn.disabled(true);
                    }
                    let ok_resp = ok_btn.response();
                    if ok_resp.clicked() && spec.has_changes && !spec.op_busy {
                        confirm_req = true;
                    }
                    ui.focus_on_open(if spec.has_changes && !spec.op_busy {
                        &ok_resp
                    } else {
                        &cancel_resp
                    });
                });
        });
    });

    (close_req, confirm_req)
}
