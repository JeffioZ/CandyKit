//! Drawer 3: Global GitHub Network & Token (`404px` right-side sheet).
//!
//! Shared globally between Project Updates and CandyKit self-update:
//! - Personal Access Token (PAT) stored via Windows DPAPI + real-time quota badge
//! - Download Acceleration Engine (9 built-in mirrors, Auto/Fixed routing, 4KB speed test)
//! - Mirror Nodes list (sorted by latency, per-node toggle, manual/bulk paste, remote JSON subscription)
//! - Background sync frequency, system notification switch, and default download directory

use super::*;
use crate::github::accel::{self, AccelProbeStatus};
use crate::github::api;
use crate::ui::tokens::{W_CTRL_LG, W_CTRL_SM, decel};
use crate::ui::widgets::{render_mono_path_box, select_index};
use candykit_core::repo_monitor::{
    AccelNode, AccelNodeSource, GitHubAccelRouting, MonitorSyncFrequency, parse_accel_node_inputs,
};

pub fn open_network_drawer(state: &mut UiState) {
    match crate::github::token_state() {
        crate::github::TokenState::Ready(tok) => {
            state.monitor.token_has_saved = true;
            state.monitor.token_unreadable = false;
            if state.monitor.token_username.is_none() {
                state.monitor.token_username = crate::github::load_token_username();
            }
            // Silently backfill the cached `@username` once for existing saved tokens
            // created before username persistence was added.
            if state.monitor.token_username.is_none()
                && !state.monitor.token_verifying
                && !api::is_token_rejected()
            {
                crate::app::AppRuntime::global().tasks().spawn_latest(
                    SLOT_MONITOR_VERIFY_TOKEN,
                    move |_token| {
                        let res = api::verify_token(&tok);
                        (None::<String>, res)
                    },
                );
            }
        }
        crate::github::TokenState::Unreadable => {
            state.monitor.token_has_saved = false;
            state.monitor.token_unreadable = true;
            state.monitor.token_username = None;
        }
        crate::github::TokenState::Missing => {
            state.monitor.token_has_saved = false;
            state.monitor.token_unreadable = false;
            state.monitor.token_username = None;
        }
    }
    state.monitor.token_input.clear();
    state.monitor.sub_url_input = crate::cfg_map(|c| c.github.accel.subscription_url.clone());
    state.monitor.network_drawer_open = true;
    state.monitor.network_drawer_closing = false;
    state.open_dialog_queue.push("monitor_network_drawer");
}

pub fn render_network_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.monitor.network_drawer_open {
        return;
    }
    if ui.dialog_dismissed("monitor_network_drawer") {
        state.monitor.network_drawer_closing = true;
    }

    // Consume download folder picker result
    if let Some([path]) = ui.file_dialog_result("monitor_pick_dl_dir") {
        let dir_str = path.to_string_lossy().to_string();
        if let Err(err) = crate::edit_config(|c| c.github.accel.download_dir = dir_str) {
            state.toast(ToastKind::Error, err);
        }
    }

    let cfg = crate::cfg_map(|c| (c.github.accel.clone(), c.monitor.clone()));
    let (mut accel_prefs, mut mon_cfg) = cfg;
    let rt = accel::runtime_snapshot();
    let now_ms = accel::now_ms();
    let fastest = accel::fastest_available_node(&accel_prefs, &rt);
    let ordered_nodes = accel::ordered_nodes_for_display(&accel_prefs, &rt);
    let rate_limit = api::rate_limit_snapshot();
    let token_rejected = api::is_token_rejected();

    let mut request_close = false;
    let mut verify_token_req = false;
    let mut clear_token_req = false;
    let mut speed_test_req = false;
    let mut restore_nodes_req = false;
    let mut add_custom_nodes_req = false;
    let mut fetch_sub_req = false;
    let mut pick_dl_dir_req = false;
    let mut open_dl_dir_req: Option<PathBuf> = None;
    let mut clear_dl_dir_req: Option<PathBuf> = None;
    let mut reset_dl_dir_req = false;
    let mut toggle_node_req: Option<(String, bool)> = None;
    let mut delete_node_req: Option<String> = None;
    let mut accel_changed = false;
    let mut mon_changed = false;

    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);

    let mut drawn = false;
    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui
            .sheet("monitor_network_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        // Header
                        if crate::ui::widgets::drawer_header(ui, p, &t_pub(MsgKey::MonitorNetTitle)) {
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
                                    // Global sharing hint
                                    ui.alert(t_pub(MsgKey::MonitorNetGlobalHint));

                                    // Card 1: Personal Access Token (PAT)
                                    sheet_card(ui, p, &t_pub(MsgKey::MonitorNetSecToken), |ui| {
                                        if state.monitor.token_unreadable {
                                            ui.alert(t_pub(MsgKey::MonitorNetTokenUnreadable))
                                                .warning();
                                        } else if token_rejected {
                                            ui.alert(t_pub(MsgKey::MonitorNetTokenRejected)).warning();
                                        }

                                        ui.row().w_fill().justify_between().items_center().body(
                                            |ui| {
                                                let quota_text = if let Some(rl) = &rate_limit {
                                                    format!("{} / {}", rl.remaining, rl.limit)
                                                } else if state.monitor.token_has_saved {
                                                    "PAT".to_string()
                                                } else {
                                                    "60 / 60".to_string()
                                                };
                                                let quota_tone = if token_rejected {
                                                    TagTone::Warning
                                                } else if rate_limit
                                                    .as_ref()
                                                    .is_some_and(|rl| rl.authenticated)
                                                    || state.monitor.token_has_saved
                                                {
                                                    TagTone::Success
                                                } else {
                                                    TagTone::Neutral
                                                };
                                                let user_hint = state
                                                    .monitor
                                                    .token_username
                                                    .as_deref()
                                                    .map(|u| format!("@{u}"))
                                                    .unwrap_or_else(|| {
                                                        if state.monitor.token_has_saved {
                                                            t_pub(MsgKey::MonitorNetTokenSaved)
                                                        } else {
                                                            t_pub(MsgKey::MonitorNetTokenAnon)
                                                        }
                                                    });
                                                ui.text(&user_hint)
                                                    .text_size(FS_SUB)
                                                    .font_medium()
                                                    .text_color(p.text2);
                                                pill_tag(ui, p, &quota_text, quota_tone);
                                            },
                                        );

                                        ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                            ui.text_input(&mut state.monitor.token_input)
                                                .password()
                                                .placeholder(t_pub(MsgKey::MonitorNetTokenPh))
                                                .small()
                                                .w(Sizing::FILL);
                                            let can_verify = !state.monitor.token_verifying
                                                && !state.monitor.token_input.trim().is_empty();
                                            if ui
                                                .button(t_pub(MsgKey::MonitorNetTokenVerify))
                                                .small()
                                                .disabled(!can_verify)
                                                .clicked()
                                                && can_verify
                                            {
                                                verify_token_req = true;
                                            }
                                        });

                                        ui.row()
                                            .w_fill()
                                            .justify_between()
                                            .items_center()
                                            .gap(8.0)
                                            .body(|ui| {
                                                ui.text(t_pub(MsgKey::MonitorNetTokenSafe))
                                                    .w(Sizing::FILL)
                                                    .text_size(FS_META)
                                                    .text_color(p.text3);
                                                if (state.monitor.token_has_saved
                                                    || state.monitor.token_unreadable)
                                                    && ghost_accent_btn(
                                                        ui,
                                                        p,
                                                        &t_pub(MsgKey::MonitorNetTokenClear),
                                                        None,
                                                    )
                                                {
                                                    clear_token_req = true;
                                                }
                                            });
                                    });

                                    // Card 2: Download Acceleration Engine
                                    let accel_t = ui.animate_with(
                                        "monitor_accel_expand_t",
                                        if accel_prefs.enabled { 1.0 } else { 0.0 },
                                        decel(
                                            if accel_prefs.enabled { 0.20 } else { 0.15 },
                                            state.reduced_motion,
                                        ),
                                    );
                                    let accel_reveal = {
                                        let x = ((accel_t - 0.35) / 0.65).clamp(0.0, 1.0);
                                        x * x * (3.0 - 2.0 * x)
                                    };

                                    sheet_card(ui, p, &t_pub(MsgKey::MonitorNetSecAccel), |ui| {
                                        if accel_prefs.enabled
                                            && let Some((ref node, ms)) = fastest
                                        {
                                            ui.row().w_fill().justify_end().body(|ui| {
                                                let tag = t_args(
                                                    MsgKey::MonitorNetFastest,
                                                    &[node.host(), &ms.to_string()],
                                                );
                                                pill_tag(ui, p, &tag, TagTone::Success);
                                            });
                                        }

                                        let mut en = accel_prefs.enabled;
                                        ui.row()
                                            .w_fill()
                                            .justify_between()
                                            .items_center()
                                            .gap(10.0)
                                            .body(|ui| {
                                                ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                                                    ui.text(t_pub(MsgKey::MonitorNetAccelEnable))
                                                        .text_size(FS_CTRL)
                                                        .font_medium()
                                                        .text_color(p.text1);
                                                    ui.text(t_pub(MsgKey::MonitorNetAccelEnableSub))
                                                        .text_size(FS_META)
                                                        .text_color(p.text3);
                                                });
                                                ui.switch(&mut en, "");
                                            });
                                        if en != accel_prefs.enabled {
                                            accel_prefs.enabled = en;
                                            accel_changed = true;
                                        }

                                        if accel_t > 0.01 {
                                            let est_h = if accel_prefs.routing
                                                == GitHubAccelRouting::Fixed
                                            {
                                                184.0
                                            } else {
                                                132.0
                                            };
                                            let mut opts_wrap = ui
                                                .column()
                                                .w_fill()
                                                .gap(10.0)
                                                .opacity(accel_reveal);
                                            if accel_t < 0.999 {
                                                opts_wrap =
                                                    opts_wrap.h(est_h * accel_t).overflow_hidden();
                                            }
                                            opts_wrap.body(|ui| {
                                                // Routing mode select
                                                let routing_opts = [
                                                    t_pub(MsgKey::MonitorNetRoutingAuto),
                                                    t_pub(MsgKey::MonitorNetRoutingFixed),
                                                ];
                                                let routing_refs: Vec<&str> = routing_opts
                                                    .iter()
                                                    .map(String::as_str)
                                                    .collect();
                                                let cur_routing = match accel_prefs.routing {
                                                    GitHubAccelRouting::Auto => 0,
                                                    GitHubAccelRouting::Fixed => 1,
                                                };
                                                ui.row()
                                                    .w_fill()
                                                    .justify_between()
                                                    .items_center()
                                                    .gap(10.0)
                                                    .body(|ui| {
                                                        ui.column().w(Sizing::FILL).gap(1.0).body(
                                                            |ui| {
                                                                ui.text(t_pub(
                                                                    MsgKey::MonitorNetRouting,
                                                                ))
                                                                .text_size(FS_CTRL)
                                                                .font_medium()
                                                                .text_color(p.text1);
                                                                ui.text(t_pub(
                                                                    MsgKey::MonitorNetRoutingSub,
                                                                ))
                                                                .text_size(FS_META)
                                                                .text_color(p.text3);
                                                            },
                                                        );
                                                        if let Some(next) = select_index(
                                                            ui,
                                                            cur_routing,
                                                            &routing_refs,
                                                            Sizing::Fixed(W_CTRL_SM),
                                                            !accel_prefs.enabled,
                                                            None,
                                                        ) {
                                                            accel_prefs.routing = if next == 1 {
                                                                GitHubAccelRouting::Fixed
                                                            } else {
                                                                GitHubAccelRouting::Auto
                                                            };
                                                            accel_changed = true;
                                                        }
                                                    });

                                                // Conditional fixed node select
                                                if accel_prefs.routing == GitHubAccelRouting::Fixed
                                                    && !accel_prefs.nodes.is_empty()
                                                {
                                                    let node_hosts: Vec<String> = accel_prefs
                                                        .nodes
                                                        .iter()
                                                        .map(|n| n.host().to_string())
                                                        .collect();
                                                    let node_refs: Vec<&str> = node_hosts
                                                        .iter()
                                                        .map(String::as_str)
                                                        .collect();
                                                    let cur_fixed = accel_prefs
                                                        .nodes
                                                        .iter()
                                                        .position(|n| {
                                                            n.id == accel_prefs.fixed_node
                                                        })
                                                        .unwrap_or(0);
                                                    ui.row()
                                                        .w_fill()
                                                        .justify_between()
                                                        .items_center()
                                                        .gap(10.0)
                                                        .body(|ui| {
                                                            ui.column()
                                                                .w(Sizing::FILL)
                                                                .gap(1.0)
                                                                .body(|ui| {
                                                                    ui.text(t_pub(
                                                                        MsgKey::MonitorNetFixedNode,
                                                                    ))
                                                                    .text_size(FS_CTRL)
                                                                    .font_medium()
                                                                    .text_color(p.text1);
                                                                    ui.text(t_pub(
                                                                MsgKey::MonitorNetFixedNodeSub,
                                                            ))
                                                            .text_size(FS_META)
                                                            .text_color(p.text3);
                                                                });
                                                            if let Some(next) = select_index(
                                                                ui,
                                                                cur_fixed,
                                                                &node_refs,
                                                                Sizing::Fixed(W_CTRL_LG),
                                                                !accel_prefs.enabled,
                                                                None,
                                                            ) && let Some(chosen) =
                                                                accel_prefs.nodes.get(next)
                                                            {
                                                                accel_prefs.fixed_node =
                                                                    chosen.id.clone();
                                                                accel_changed = true;
                                                            }
                                                        });
                                                }

                                                // Fallback to direct switch
                                                let mut fb = accel_prefs.fallback_to_direct;
                                                ui.row()
                                                    .w_fill()
                                                    .justify_between()
                                                    .items_center()
                                                    .gap(10.0)
                                                    .body(|ui| {
                                                        ui.column().w(Sizing::FILL).gap(1.0).body(
                                                            |ui| {
                                                                ui.text(t_pub(
                                                                    MsgKey::MonitorNetFallback,
                                                                ))
                                                                .text_size(FS_CTRL)
                                                                .font_medium()
                                                                .text_color(p.text1);
                                                                ui.text(t_pub(
                                                                    MsgKey::MonitorNetFallbackSub,
                                                                ))
                                                                .text_size(FS_META)
                                                                .text_color(p.text3);
                                                            },
                                                        );
                                                        ui.switch(&mut fb, "");
                                                    });
                                                if fb != accel_prefs.fallback_to_direct {
                                                    accel_prefs.fallback_to_direct = fb;
                                                    accel_changed = true;
                                                }

                                                // Speed test & Restore defaults
                                                ui.row()
                                                    .w_fill()
                                                    .justify_between()
                                                    .items_center()
                                                    .pt(2.0)
                                                    .body(|ui| {
                                                        let test_lbl = if rt.testing {
                                                            t_args(
                                                                MsgKey::MonitorNetSpeedTesting,
                                                                &[
                                                                    &rt.test_done.to_string(),
                                                                    &rt.test_total.to_string(),
                                                                ],
                                                            )
                                                        } else {
                                                            t_pub(MsgKey::MonitorNetSpeedTest)
                                                        };
                                                        if ui
                                                            .button(&test_lbl)
                                                            .small()
                                                            .disabled(rt.testing)
                                                            .clicked()
                                                            && !rt.testing
                                                        {
                                                            speed_test_req = true;
                                                        }
                                                        if !accel_prefs.is_built_in_at_default()
                                                            && ghost_accent_btn(
                                                                ui,
                                                                p,
                                                                &t_pub(MsgKey::MonitorNetRestoreNodes),
                                                                None,
                                                            )
                                                        {
                                                            restore_nodes_req = true;
                                                        }
                                                    });
                                            });
                                        }
                                    });

                                    // Card 3: Mirror Nodes List (smoothly revealed when acceleration is enabled)
                                    if accel_t > 0.01 {
                                        let nodes_est_h =
                                            140.0 + (ordered_nodes.len() as f32) * 38.0;
                                        let mut nodes_wrap =
                                            ui.column().w_fill().opacity(accel_reveal);
                                        if accel_t < 0.999 {
                                            nodes_wrap = nodes_wrap
                                                .h(nodes_est_h * accel_t)
                                                .overflow_hidden();
                                        }
                                        nodes_wrap.body(|ui| {
                                            sheet_card(
                                                ui,
                                                p,
                                                &t_pub(MsgKey::MonitorNetSecNodes),
                                                |ui| {
                                                    ui.row()
                                                        .w_fill()
                                                        .justify_between()
                                                        .items_center()
                                                        .body(|ui| {
                                                            ui.text(t_args(
                                                                MsgKey::MonitorNetNodeCount,
                                                                &[&ordered_nodes.len().to_string()],
                                                            ))
                                                            .text_size(FS_META)
                                                            .tabular_nums(true)
                                                            .text_color(p.text3);
                                                        });

                                                    // Direct GitHub baseline comparison row (1:1 with CandyTick)
                                                    let (direct_badge, direct_tone) =
                                                        match rt.direct_probe.status {
                                                            AccelProbeStatus::Available => (
                                                                format!(
                                                                    "{} ms",
                                                                    rt.direct_probe
                                                                        .latency_ms
                                                                        .unwrap_or(0)
                                                                ),
                                                                TagTone::Primary,
                                                            ),
                                                            AccelProbeStatus::Timeout => (
                                                                t_pub(MsgKey::MonitorNetNodeTimeout),
                                                                TagTone::Error,
                                                            ),
                                                            AccelProbeStatus::Blocked => (
                                                                t_pub(MsgKey::MonitorNetNodeBlocked),
                                                                TagTone::Error,
                                                            ),
                                                            AccelProbeStatus::Cooling => (
                                                                t_pub(MsgKey::MonitorNetNodeCooling),
                                                                TagTone::Warning,
                                                            ),
                                                            AccelProbeStatus::Untested => (
                                                                t_pub(MsgKey::MonitorNetNodeUntested),
                                                                TagTone::Neutral,
                                                            ),
                                                        };
                                                    ui.row()
                                                        .w_fill()
                                                        .items_center()
                                                        .gap(6.0)
                                                        .bg(p.l0)
                                                        .border(1.0, p.outline)
                                                        .rounded(R_CTRL)
                                                        .px(8.0)
                                                        .py(5.0)
                                                        .body(|ui| {
                                                            ui.icon(IconName::Globe)
                                                                .size(13.0)
                                                                .text_color(p.primary);
                                                            ui.text(t_pub(
                                                                MsgKey::MonitorNetDirectRow,
                                                            ))
                                                            .w(Sizing::FILL)
                                                            .text_size(FS_SUB)
                                                            .font_medium()
                                                            .text_color(p.text1)
                                                            .truncate();
                                                            pill_tag(
                                                                ui,
                                                                p,
                                                                &direct_badge,
                                                                direct_tone,
                                                            );
                                                        });

                                                    for node in &ordered_nodes {
                                                        let probe =
                                                            rt.effective_probe(&node.id, now_ms);
                                                        let (badge_txt, badge_tone) = match probe
                                                            .status
                                                        {
                                                            AccelProbeStatus::Available => (
                                                                format!(
                                                                    "{} ms",
                                                                    probe.latency_ms.unwrap_or(0)
                                                                ),
                                                                TagTone::Success,
                                                            ),
                                                            AccelProbeStatus::Timeout => (
                                                                t_pub(MsgKey::MonitorNetNodeTimeout),
                                                                TagTone::Error,
                                                            ),
                                                            AccelProbeStatus::Blocked => (
                                                                t_pub(MsgKey::MonitorNetNodeBlocked),
                                                                TagTone::Error,
                                                            ),
                                                            AccelProbeStatus::Cooling => (
                                                                t_pub(MsgKey::MonitorNetNodeCooling),
                                                                TagTone::Warning,
                                                            ),
                                                            AccelProbeStatus::Untested => (
                                                                t_pub(MsgKey::MonitorNetNodeUntested),
                                                                TagTone::Neutral,
                                                            ),
                                                        };
                                                        let mut node_en = node.enabled;
                                                        ui.row()
                                                            .w_fill()
                                                            .items_center()
                                                            .gap(6.0)
                                                            .bg(p.l0)
                                                            .border(1.0, p.outline)
                                                            .rounded(R_CTRL)
                                                            .px(8.0)
                                                            .py(5.0)
                                                            .body(|ui| {
                                                                let host = node.host();
                                                                let mut h_el = ui
                                                                    .text(host)
                                                                    .w(Sizing::FILL)
                                                                    .text_size(FS_SUB)
                                                                    .text_color(if node.enabled {
                                                                        p.text1
                                                                    } else {
                                                                        p.text3
                                                                    })
                                                                    .truncate();
                                                                if crate::ui::widgets::text_display_cols(
                                                                    host,
                                                                ) >= 16
                                                                {
                                                                    h_el = h_el.tooltip(host);
                                                                }
                                                                drop(h_el);
                                                                pill_tag(
                                                                    ui, p, &badge_txt, badge_tone,
                                                                );
                                                                ui.switch(&mut node_en, "");
                                                                if node.source
                                                                    != AccelNodeSource::BuiltIn
                                                                    && ghost_icon_btn(
                                                                        ui,
                                                                        p,
                                                                        IconName::Trash,
                                                                        &t_pub(MsgKey::CtxDelete),
                                                                        true,
                                                                        false,
                                                                    )
                                                                {
                                                                    delete_node_req =
                                                                        Some(node.id.clone());
                                                                }
                                                            });
                                                        if node_en != node.enabled {
                                                            toggle_node_req =
                                                                Some((node.id.clone(), node_en));
                                                        }
                                                    }

                                                    // Add custom / bulk paste nodes
                                                    ui.row()
                                                        .w_fill()
                                                        .items_center()
                                                        .gap(6.0)
                                                        .pt(2.0)
                                                        .body(|ui| {
                                                            ui.text_input(
                                                                &mut state
                                                                    .monitor
                                                                    .custom_node_input,
                                                            )
                                                            .placeholder(t_pub(
                                                                MsgKey::MonitorNetAddNodePh,
                                                            ))
                                                            .small()
                                                            .w(Sizing::FILL);
                                                            if ui
                                                                .button(t_pub(
                                                                    MsgKey::MonitorNetAddNodeBtn,
                                                                ))
                                                                .small()
                                                                .clicked()
                                                            {
                                                                add_custom_nodes_req = true;
                                                            }
                                                        });

                                                    // Remote JSON subscription
                                                    ui.row().w_fill().items_center().gap(6.0).body(
                                                        |ui| {
                                                            ui.text_input(
                                                                &mut state.monitor.sub_url_input,
                                                            )
                                                            .placeholder(t_pub(
                                                                MsgKey::MonitorNetSubPh,
                                                            ))
                                                            .small()
                                                            .w(Sizing::FILL);
                                                            let can_fetch =
                                                                !state.monitor.sub_fetching
                                                                    && !state
                                                                        .monitor
                                                                        .sub_url_input
                                                                        .trim()
                                                                        .is_empty();
                                                            if ui
                                                                .button(t_pub(
                                                                    MsgKey::MonitorNetSubBtn,
                                                                ))
                                                                .small()
                                                                .disabled(!can_fetch)
                                                                .clicked()
                                                                && can_fetch
                                                            {
                                                                fetch_sub_req = true;
                                                            }
                                                        },
                                                    );
                                                },
                                            );
                                        });
                                    }

                                    // Card 4: Sync Frequency & Save Folder
                                    sheet_card(ui, p, &t_pub(MsgKey::MonitorNetSecSync), |ui| {
                                        let mut on_open = mon_cfg.check_on_open;
                                        ui.row()
                                            .w_fill()
                                            .justify_between()
                                            .items_center()
                                            .gap(10.0)
                                            .body(|ui| {
                                                ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                                                    ui.text(t_pub(MsgKey::MonitorNetCheckOnOpen))
                                                        .text_size(FS_CTRL)
                                                        .font_medium()
                                                        .text_color(p.text1);
                                                    ui.text(t_pub(MsgKey::MonitorNetCheckOnOpenSub))
                                                        .text_size(FS_META)
                                                        .text_color(p.text3);
                                                });
                                                ui.switch(&mut on_open, "");
                                            });
                                        if on_open != mon_cfg.check_on_open {
                                            mon_cfg.check_on_open = on_open;
                                            mon_changed = true;
                                        }

                                        let freq_opts = [
                                            t_pub(MsgKey::MonitorNetFreqManual),
                                            t_pub(MsgKey::MonitorNetFreq1h),
                                            t_pub(MsgKey::MonitorNetFreq3h),
                                            t_pub(MsgKey::MonitorNetFreq6h),
                                            t_pub(MsgKey::MonitorNetFreq12h),
                                            t_pub(MsgKey::MonitorNetFreqDaily),
                                        ];
                                        let freq_refs: Vec<&str> =
                                            freq_opts.iter().map(String::as_str).collect();
                                        let cur_freq = match mon_cfg.sync_frequency {
                                            MonitorSyncFrequency::Manual => 0,
                                            MonitorSyncFrequency::Every1Hour => 1,
                                            MonitorSyncFrequency::Every3Hours => 2,
                                            MonitorSyncFrequency::Every6Hours => 3,
                                            MonitorSyncFrequency::Every12Hours => 4,
                                            MonitorSyncFrequency::Daily => 5,
                                        };
                                        ui.row()
                                            .w_fill()
                                            .justify_between()
                                            .items_center()
                                            .gap(10.0)
                                            .body(|ui| {
                                                ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                                                    ui.text(t_pub(MsgKey::MonitorNetSyncFreq))
                                                        .text_size(FS_CTRL)
                                                        .font_medium()
                                                        .text_color(p.text1);
                                                    ui.text(t_pub(MsgKey::MonitorNetSyncFreqSub))
                                                        .text_size(FS_META)
                                                        .text_color(p.text3);
                                                });
                                                if let Some(next) = select_index(
                                                    ui,
                                                    cur_freq,
                                                    &freq_refs,
                                                    Sizing::Fixed(W_CTRL_SM),
                                                    false,
                                                    None,
                                                ) {
                                                    mon_cfg.sync_frequency = match next {
                                                        0 => MonitorSyncFrequency::Manual,
                                                        1 => MonitorSyncFrequency::Every1Hour,
                                                        2 => MonitorSyncFrequency::Every3Hours,
                                                        4 => MonitorSyncFrequency::Every12Hours,
                                                        5 => MonitorSyncFrequency::Daily,
                                                        _ => MonitorSyncFrequency::Every6Hours,
                                                    };
                                                    mon_changed = true;
                                                }
                                            });

                                        let mut notif = mon_cfg.notifications_enabled;
                                        ui.row()
                                            .w_fill()
                                            .justify_between()
                                            .items_center()
                                            .gap(10.0)
                                            .body(|ui| {
                                                ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                                                    ui.text(t_pub(MsgKey::MonitorNetNotify))
                                                        .text_size(FS_CTRL)
                                                        .font_medium()
                                                        .text_color(p.text1);
                                                    ui.text(t_pub(MsgKey::MonitorNetNotifySub))
                                                        .text_size(FS_META)
                                                        .text_color(p.text3);
                                                });
                                                ui.row().items_center().gap(8.0).body(|ui| {
                                                    if ghost_accent_btn(
                                                        ui,
                                                        p,
                                                        &t_pub(MsgKey::MonitorNetNotifyTest),
                                                        None,
                                                    ) {
                                                        crate::tray::show_balloon(
                                                            &t_pub(MsgKey::MonitorNotifyTitle),
                                                            &t_pub(MsgKey::MonitorNotifyTestBody),
                                                        );
                                                    }
                                                    ui.switch(&mut notif, "");
                                                });
                                            });
                                        if notif != mon_cfg.notifications_enabled {
                                            mon_cfg.notifications_enabled = notif;
                                            mon_changed = true;
                                        }

                                        let dl_dir = crate::github::resolve_download_dir(
                                            &accel_prefs.download_dir,
                                        );
                                        let dl_dir_str = dl_dir.to_string_lossy().to_string();
                                        let is_custom_dl_dir =
                                            !accel_prefs.download_dir.trim().is_empty();
                                        ui.column().w_fill().gap(6.0).body(|ui| {
                                            ui.row()
                                                .w_fill()
                                                .h(28.0)
                                                .justify_between()
                                                .items_center()
                                                .body(|ui| {
                                                    ui.text(t_pub(MsgKey::MonitorNetDlDir))
                                                        .text_size(FS_SUB)
                                                        .font_medium()
                                                        .text_color(p.text2);
                                                    if is_custom_dl_dir
                                                        && ghost_accent_btn(
                                                            ui,
                                                            p,
                                                            &t_pub(MsgKey::MonitorNetDlDirReset),
                                                            None,
                                                        )
                                                    {
                                                        reset_dl_dir_req = true;
                                                    }
                                                });
                                            render_mono_path_box(
                                                ui,
                                                p,
                                                &dl_dir_str,
                                                crate::ui::widgets::MONO_PATH_COLS_CARD,
                                                R_CTRL,
                                            );
                                            ui.row()
                                                .w_fill()
                                                .justify_between()
                                                .items_center()
                                                .gap(6.0)
                                                .body(|ui| {
                                                    ui.row().items_center().gap(6.0).body(|ui| {
                                                        if ui
                                                            .button(t_pub(
                                                                MsgKey::MonitorNetDlDirChange,
                                                            ))
                                                            .small()
                                                            .clicked()
                                                        {
                                                            pick_dl_dir_req = true;
                                                        }
                                                        if ui
                                                            .button(t_pub(
                                                                MsgKey::MonitorNetDlDirOpen,
                                                            ))
                                                            .small()
                                                            .clicked()
                                                        {
                                                            open_dl_dir_req = Some(dl_dir.clone());
                                                        }
                                                    });
                                                    let (d_fg, d_hover, d_active) =
                                                        crate::ui::tokens::danger_surface_colors(p);
                                                    let mut d_th = ui.theme();
                                                    d_th.foreground = d_fg;
                                                    d_th.muted = d_hover;
                                                    d_th.secondary = d_active;
                                                    ui.with_theme_body(d_th, |ui| {
                                                        if ui
                                                            .button(t_pub(
                                                                MsgKey::MonitorNetDlDirClear,
                                                            ))
                                                            .ghost()
                                                            .small()
                                                            .clicked()
                                                        {
                                                            clear_dl_dir_req = Some(dl_dir.clone());
                                                        }
                                                    });
                                                });
                                        });
                                    });
                                });
                            });

                        ui.separator();
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .pt(10.0)
                            .body(|ui| {
                                ui.text(t_pub(MsgKey::MonitorNetLiveHint))
                                    .text_size(FS_META)
                                    .text_color(p.text3);
                                if ui
                                    .button(t_pub(MsgKey::MonitorNetDone))
                                    .primary()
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

    // Apply mutations cleanly outside UI closures
    if let Some((id, en)) = toggle_node_req
        && let Some(n) = accel_prefs.nodes.iter_mut().find(|n| n.id == id)
    {
        n.enabled = en;
        accel_changed = true;
    }
    if let Some(id) = delete_node_req {
        accel_prefs.nodes.retain(|n| n.id != id);
        if accel_prefs.fixed_node == id {
            accel_prefs.fixed_node.clear();
        }
        accel_changed = true;
    }
    if restore_nodes_req {
        accel_prefs = accel_prefs.with_restored_built_in_nodes();
        accel_changed = true;
    }
    if add_custom_nodes_req {
        let (urls, _) = parse_accel_node_inputs(&state.monitor.custom_node_input);
        let mut added = 0usize;
        for url in urls {
            if !accel_prefs.nodes.iter().any(|n| n.url == url) {
                let id = format!("custom_{}_{}", service::now_unix_secs(), added);
                accel_prefs.nodes.insert(
                    0,
                    AccelNode {
                        id,
                        url,
                        source: AccelNodeSource::Custom,
                        enabled: true,
                    },
                );
                added += 1;
            }
        }
        if added > 0 {
            state.monitor.custom_node_input.clear();
            accel_changed = true;
            state.toast(
                ToastKind::Success,
                t_args(MsgKey::MonitorNetAddedNodes, &[&added.to_string()]),
            );
        } else {
            state.toast(ToastKind::Warning, t_pub(MsgKey::MonitorNetNoValidNodes));
        }
    }

    if (accel_changed || mon_changed)
        && let Err(err) = crate::edit_config(|c| {
            if accel_changed {
                c.github.accel = accel_prefs.clone();
            }
            if mon_changed {
                c.monitor = mon_cfg.clone();
            }
        })
    {
        state.toast(ToastKind::Error, err);
    }

    if verify_token_req {
        let candidate = state.monitor.token_input.trim().to_string();
        state.monitor.token_verifying = true;
        crate::app::AppRuntime::global().tasks().spawn_latest(
            SLOT_MONITOR_VERIFY_TOKEN,
            move |_token| {
                let res = api::verify_token(&candidate);
                (Some(candidate), res)
            },
        );
    }

    if clear_token_req {
        match crate::github::save_token("") {
            Ok(()) => {
                api::clear_token_rejected();
                state.monitor.token_has_saved = false;
                state.monitor.token_unreadable = false;
                state.monitor.token_username = None;
                state.monitor.token_input.clear();
                state.toast(ToastKind::Info, t_pub(MsgKey::MonitorNetTokenCleared));
            }
            Err(err) => state.toast(ToastKind::Error, err),
        }
    }

    if speed_test_req {
        let prefs_for_test = crate::cfg_map(|c| c.github.accel.clone());
        crate::app::AppRuntime::global()
            .tasks()
            .spawn_latest(SLOT_MONITOR_SPEED_TEST, move |_token| {
                accel::run_speed_test_blocking(&prefs_for_test)
            });
    }

    if fetch_sub_req {
        let sub_url = state.monitor.sub_url_input.trim().to_string();
        state.monitor.sub_fetching = true;
        let _ = crate::edit_config(|c| c.github.accel.subscription_url = sub_url.clone());
        crate::app::AppRuntime::global()
            .tasks()
            .spawn_latest(SLOT_MONITOR_FETCH_SUB, move |_token| {
                accel::fetch_remote_subscription(&sub_url)
            });
    }

    if pick_dl_dir_req {
        crate::ui::prepare_file_dialog(ui, state);
        let dlg = FileDialog::open_folder().title(t_pub(MsgKey::MonitorNetDlDir));
        ui.show_file_dialog("monitor_pick_dl_dir", dlg);
    }

    if let Some(dir) = open_dl_dir_req {
        let _ = std::fs::create_dir_all(&dir);
        crate::ui::pages::settings_page::open_shell_target(&dir.to_string_lossy());
    }

    if reset_dl_dir_req {
        match crate::edit_config(|c| c.github.accel.download_dir.clear()) {
            Ok(()) => state.toast(ToastKind::Info, t_pub(MsgKey::MonitorNetDlDirResetDone)),
            Err(err) => state.toast(ToastKind::Error, err),
        }
    }

    if let Some(dir) = clear_dl_dir_req {
        if state.monitor.active_download.is_some() {
            state.toast(ToastKind::Warning, t_pub(MsgKey::MonitorNetDlDirBusy));
        } else {
            let (count, bytes) = service::inspect_download_dir(&dir);
            if count == 0 {
                state.toast(ToastKind::Info, t_pub(MsgKey::MonitorNetDlDirEmpty));
            } else {
                state.monitor.pending_clear_dl_dir = Some((dir, count, bytes));
                state.open_confirm(ConfirmModal::ClearMonitorDownloads);
            }
        }
    }

    if request_close {
        state.monitor.network_drawer_closing = true;
        ui.close_dialog("monitor_network_drawer");
    }
    if state.monitor.network_drawer_closing && !drawn {
        state.monitor.network_drawer_open = false;
        state.monitor.network_drawer_closing = false;
    }
}
