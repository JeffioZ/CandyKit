//! Window-level sticky UAC pending bar shown whenever Context Menu Manager or
//! Startup & Services has queued administrator-level changes.

use candykit_core::i18n::MsgKey;
use cpui::{Sizing, Ui};

use crate::t_args;
use crate::ui::state::{ConfirmModal, UiState};
use crate::ui::tokens::{CandyPalette, FS_SUB, R_ROW, decel};
use crate::ui::widgets::ContainerDynExt;

pub(crate) fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let ctx_cnt = state.ctx_mgr.pending_hklm.len();
    let startup_cnt = state.startup.pending_ops.len();
    let hosts_cnt = state.hosts.pending_count();
    let total = ctx_cnt + startup_cnt + hosts_cnt;
    let hosts_only_direct =
        hosts_cnt > 0 && ctx_cnt == 0 && startup_cnt == 0 && state.hosts.can_write_directly;
    let show = total > 0;
    let mut display_total = 1usize;
    ui.local_mut(
        "unified_uac_last_n",
        || 1usize,
        |cached| {
            if total > 0 {
                *cached = total;
            }
            display_total = *cached;
        },
    );
    let t = ui.animate_with(
        "unified_uac_bar_t",
        if show { 1.0 } else { 0.0 },
        decel(if show { 0.16 } else { 0.12 }, state.reduced_motion),
    );
    if t <= 0.01 {
        return;
    }
    let x = ((t - 0.55) / 0.45).clamp(0.0, 1.0);
    let reveal = x * x * (3.0 - 2.0 * x);
    let busy = state.ctx_mgr.op_busy || state.startup.op_busy || state.hosts.op_busy;
    let hc = crate::theme::contrast::active();
    let (bg, border, fg) = if hc {
        (p.l0, p.primary, p.text1)
    } else if p.dark {
        (
            p.l1.mix(p.warning, 0.14),
            p.l1.mix(p.warning, 0.34),
            p.warning,
        )
    } else {
        (p.warning_bg, p.warning_bg.mix(p.warning, 0.24), p.warning)
    };
    let mut wrap = ui.column().w_fill().px(20.0).pb(8.0 * t).opacity(reveal);
    if t < 0.999 {
        wrap = wrap.h(46.0 * t).overflow_hidden();
    }
    wrap.body(|ui| {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .gap(8.0)
            .bg(bg)
            .border(1.0, border)
            .rounded(R_ROW)
            .px(12.0)
            .py(7.0)
            .body(|ui| {
                let banner_msg = if hosts_only_direct {
                    t_args(MsgKey::HostsUacBannerDirect, &[&display_total.to_string()])
                } else {
                    t_args(MsgKey::StartupUacBanner, &[&display_total.to_string()])
                };
                ui.text(banner_msg)
                    .w(Sizing::FILL)
                    .text_size(FS_SUB)
                    .font_medium()
                    .tabular_nums(true)
                    .text_color(fg);
                ui.row().items_center().gap(6.0).body(|ui| {
                    let mut discard = ui
                        .button(crate::t_str(MsgKey::CtxmDiscardHklm))
                        .outline()
                        .small();
                    if busy {
                        discard = discard.disabled(true);
                    }
                    if discard.clicked() && !busy && show {
                        state.ctx_mgr.pending_hklm.clear();
                        state.startup.pending_ops.clear();
                        if hosts_cnt > 0 {
                            state.hosts.draft = state.hosts.committed.clone();
                            state.hosts.trash = state.hosts.committed_trash.clone();
                        }
                    }
                    let apply_lbl = if hosts_only_direct {
                        t_args(MsgKey::HostsApplyDirect, &[&display_total.to_string()])
                    } else {
                        t_args(MsgKey::CtxmApplyHklm, &[&display_total.to_string()])
                    };
                    let mut apply = ui.button(apply_lbl).primary().small();
                    if busy {
                        apply = apply.disabled(true);
                    }
                    if apply.clicked() && !busy && show {
                        if hosts_cnt > 0 && ctx_cnt == 0 && startup_cnt == 0 {
                            crate::ui::pages::hosts::request_apply_pending(state);
                        } else if startup_cnt > 0 && ctx_cnt == 0 {
                            state.open_confirm(ConfirmModal::ApplyPendingStartup);
                        } else {
                            state.open_confirm(ConfirmModal::ApplyPendingHklm);
                        }
                    }
                });
            });
    });
}
