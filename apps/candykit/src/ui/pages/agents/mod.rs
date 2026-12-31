//! AI Quota (`AI 额度`) page, detail sheet, and Feature Settings sheet.

use std::time::{Duration, Instant};

use candykit_core::agent_usage::{
    AgentProviderId, AgentSyncInterval, AgentUsageStore, MANUAL_REFRESH_COOLDOWN_SECS,
    OPEN_REFRESH_COOLDOWN_SECS, ProviderSnapshot, ProviderStatus, QuotaWindow, format_countdown,
    format_tokens, format_usd, mask_account,
};
use candykit_core::i18n::MsgKey;
use cpui::{IconName, Side, Sizing, Ui};

use crate::ui::state::{ToastKind, UiState};
use crate::ui::tokens::{
    CandyPalette, FS_BODY, FS_CTRL, FS_META, FS_SUB, R_CARD, R_CTRL, R_ROW, W_CTRL_SM,
};
use crate::ui::widgets::{
    ContainerDynExt, SheetDynExt, TagTone, UiDynExt, draw_provider_logo, drawer_header,
    drawer_header_leading, drawer_kv_group, drawer_kv_row, l1_card, outline_icon_btn, pill_tag,
    render_mono_path_box, row_divider, section_label, select_index, setting_row,
    setting_row_leading, setting_switch_row, setting_switch_row_leading, sheet_canvas_theme,
    sheet_card, sheet_inner_theme, sheet_list_card,
};
use crate::{cfg_map, edit_config, t_args, t_pub};

pub(crate) const SLOT_AGENTS_REFRESH: &str = "agents.refresh";
pub(crate) const SLOT_AGENTS_VERIFY_KEY: &str = "agents.verify_key";

pub(crate) fn ensure_loaded(state: &mut UiState) {
    if state.agents.loaded {
        return;
    }
    state.agents.store = crate::agent_usage::load_store();
    state.agents.detected = crate::agent_usage::detect_local_sources();
    state.agents.openrouter_saved = state.agents.detected.openrouter;
    state.agents.deepseek_saved = state.agents.detected.deepseek;
    state.agents.loaded = true;
}

/// Whether AI Quota is active and should appear on Home & Tray surfaces.
pub(crate) fn is_active_for_surfaces(state: &mut UiState) -> bool {
    ensure_loaded(state);
    cfg_map(|c| c.agent_usage.enabled && !c.agent_usage.enabled_providers.is_empty())
}

/// Low-quota badge count for the left navigation rail.
pub(crate) fn low_badge_count(state: &mut UiState) -> usize {
    if !state.agents.loaded {
        return 0;
    }
    let (enabled, list) = cfg_map(|c| {
        (
            c.agent_usage.enabled,
            c.agent_usage.enabled_providers.clone(),
        )
    });
    if !enabled || list.is_empty() {
        return 0;
    }
    state.agents.store.low_count(&list)
}

/// Silently triggers a background refresh when opening the main window or tray
/// subview, gated by the 5-minute cooldown and feature toggle.
pub(crate) fn maybe_refresh_on_open(state: &mut UiState) {
    ensure_loaded(state);
    let (enabled, refresh_on_open, providers) = cfg_map(|c| {
        (
            c.agent_usage.enabled,
            c.agent_usage.refresh_on_open,
            c.agent_usage.enabled_providers.clone(),
        )
    });
    if !enabled || !refresh_on_open || providers.is_empty() || state.agents.refreshing {
        return;
    }
    let now = crate::agent_usage::logs::now_unix_secs();
    if now - state.agents.store.last_sync_unix >= OPEN_REFRESH_COOLDOWN_SECS {
        start_refresh(state, None);
    }
}

pub(crate) fn start_refresh(state: &mut UiState, force_id: Option<AgentProviderId>) {
    ensure_loaded(state);
    if state.agents.refreshing {
        return;
    }
    if force_id.is_none()
        && let Some(last) = state.agents.last_manual_refresh
        && last.elapsed() < Duration::from_secs(MANUAL_REFRESH_COOLDOWN_SECS as u64)
    {
        return;
    }
    let providers = cfg_map(|c| c.agent_usage.enabled_providers.clone());
    if providers.is_empty() {
        return;
    }
    state.agents.refreshing = true;
    state.agents.last_manual_refresh = Some(Instant::now());
    let store = state.agents.store.clone();
    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_AGENTS_REFRESH, move |_token| {
            crate::agent_usage::refresh_providers(&providers, store, force_id)
        });
}

pub(crate) fn on_refresh_finished(state: &mut UiState, store: AgentUsageStore) {
    state.agents.store.last_sync_unix = state.agents.store.last_sync_unix.max(store.last_sync_unix);
    for (key, snap) in store.snapshots {
        let keep_existing = state
            .agents
            .store
            .snapshots
            .get(&key)
            .is_some_and(|cur| cur.updated_at_unix > snap.updated_at_unix);
        if !keep_existing {
            state.agents.store.snapshots.insert(key, snap);
        }
    }
    state.agents.refreshing = false;
    state.agents.detected = crate::agent_usage::detect_local_sources();
}

pub(crate) fn on_key_verified(
    state: &mut UiState,
    id: AgentProviderId,
    res: Result<ProviderSnapshot, String>,
) {
    state.agents.verifying_key = None;
    match res {
        Ok(snap) => {
            state.agents.store.upsert(snap);
            crate::agent_usage::save_store(&state.agents.store);
            match id {
                AgentProviderId::OpenRouter => {
                    state.agents.openrouter_saved = true;
                    state.agents.openrouter_input.clear();
                }
                AgentProviderId::DeepSeek => {
                    state.agents.deepseek_saved = true;
                    state.agents.deepseek_input.clear();
                }
                _ => {}
            }
            let _ = edit_config(|c| {
                if !c.agent_usage.enabled_providers.contains(&id) {
                    c.agent_usage.enabled_providers.push(id);
                }
            });
            state.agents.key_error = None;
            state.toast(ToastKind::Success, t_pub(MsgKey::AgentsKeySaved));
        }
        Err(err) => {
            state.agents.key_error = Some(err);
        }
    }
}

pub(crate) fn enable_with_detected(state: &mut UiState) {
    ensure_loaded(state);
    let detected = state.agents.detected.detected_providers();
    let _ = edit_config(|c| {
        c.agent_usage.enabled = true;
        if c.agent_usage.enabled_providers.is_empty() {
            c.agent_usage.enabled_providers = detected;
        }
    });
    start_refresh(state, None);
}

pub(crate) fn open_detail_key(state: &mut UiState, id: AgentProviderId, key: String) {
    ensure_loaded(state);
    state.agents.detail_id = Some(id);
    state.agents.detail_key = Some(key);
    state.open_dialog_queue.push("agents_detail_drawer");
}

pub(crate) fn open_settings(state: &mut UiState) {
    ensure_loaded(state);
    state.agents.detected = crate::agent_usage::detect_local_sources();
    state.agents.openrouter_saved = state.agents.detected.openrouter;
    state.agents.deepseek_saved = state.agents.detected.deepseek;
    state.agents.key_error = None;
    state.agents.settings_drawer_open = true;
    state.open_dialog_queue.push("agents_settings_drawer");
}

pub(crate) fn overlay_open(s: &UiState) -> bool {
    s.agents.detail_id.is_some() || s.agents.settings_drawer_open
}

// ============================================================================
// Topbar pill & sticky sub-toolbar
// ============================================================================

pub fn render_topbar_pill(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    ensure_loaded(state);
    let (enabled, providers) = cfg_map(|c| {
        (
            c.agent_usage.enabled,
            c.agent_usage.enabled_providers.clone(),
        )
    });
    if !enabled {
        let _ = crate::ui::topbar_pill(ui, p, crate::t_str(MsgKey::AgentsTopbarOff), false, false);
        return;
    }
    let low = state.agents.store.low_count(&providers);
    if low > 0 {
        let label = t_args(MsgKey::AgentsTopbarLow, &[&low.to_string()]);
        let _ = crate::ui::topbar_pill(ui, p, &label, true, false);
    }
}

pub fn render_header(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    ensure_loaded(state);
    let (enabled, hide_accounts, providers) = cfg_map(|c| {
        (
            c.agent_usage.enabled,
            c.agent_usage.hide_accounts,
            c.agent_usage.enabled_providers.clone(),
        )
    });
    if !enabled {
        return;
    }

    ui.row()
        .w_fill()
        .justify_end()
        .items_center()
        .gap(6.0)
        .body(|ui| {
            // 3 pure 28x28 icon buttons (Hide accounts / Feature Settings / Refresh)
            let mask_icon = if hide_accounts {
                IconName::EyeOff
            } else {
                IconName::Eye
            };
            let mask_tip = if hide_accounts {
                t_pub(MsgKey::AgentsBtnShowAcct)
            } else {
                t_pub(MsgKey::AgentsBtnHideAcct)
            };
            if outline_icon_btn(ui, mask_icon, &mask_tip, false) {
                let _ = edit_config(|c| c.agent_usage.hide_accounts = !hide_accounts);
            }

            if outline_icon_btn(
                ui,
                IconName::Settings,
                crate::t_str(MsgKey::FeatureSettings),
                false,
            ) {
                open_settings(state);
            }

            if state.agents.refreshing {
                let spin_resp = ui
                    .row()
                    .w(28.0)
                    .h(28.0)
                    .rounded(R_CTRL)
                    .bg(if p.dark { p.l2 } else { p.l1 })
                    .border(1.0, p.outline)
                    .items_center()
                    .justify_center()
                    .body_with_response(|ui| {
                        ui.spinner().size(14.0);
                    });
                ui.tooltip_with(&spin_resp, t_pub(MsgKey::AgentsRefreshing));
            } else if outline_icon_btn(
                ui,
                IconName::Refresh,
                crate::t_str(MsgKey::AgentsBtnRefresh),
                providers.is_empty(),
            ) {
                start_refresh(state, None);
            }
        });
}

// ============================================================================
// Main Page Body
// ============================================================================

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    ensure_loaded(state);
    let (enabled, hide_accounts, providers) = cfg_map(|c| {
        (
            c.agent_usage.enabled,
            c.agent_usage.hide_accounts,
            c.agent_usage.enabled_providers.clone(),
        )
    });

    if !enabled {
        render_disabled_onboarding(ui, p, state);
        return;
    }

    let now = crate::agent_usage::logs::now_unix_secs();
    let mut open_detail_req: Option<(AgentProviderId, String)> = None;
    let mut retry_req = None;

    ui.column().w_fill().gap(8.0).body(|ui| {
        // Fixed stable order (prevents row jumping across refreshes)
        for id in AgentProviderId::ACTIVE_SUPPORTED {
            if !providers.contains(&id) {
                continue;
            }
            let snaps: Vec<ProviderSnapshot> = state
                .agents
                .store
                .snapshots_for(id)
                .into_iter()
                .cloned()
                .collect();
            if snaps.len() >= 2 {
                render_multi_account_card(
                    ui,
                    p,
                    id,
                    &snaps,
                    hide_accounts,
                    now,
                    &mut open_detail_req,
                );
            } else {
                let snap = snaps
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| ProviderSnapshot {
                        id,
                        status: ProviderStatus::Unauthenticated,
                        ..Default::default()
                    });
                render_provider_card(
                    ui,
                    p,
                    &snap,
                    hide_accounts,
                    now,
                    &mut open_detail_req,
                    &mut retry_req,
                );
            }
        }
    });

    if let Some(id) = retry_req {
        start_refresh(state, Some(id));
    } else if let Some((id, key)) = open_detail_req {
        open_detail_key(state, id, key);
    }
}

fn render_disabled_onboarding(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let mut enable_clicked = false;
    let mut open_key_settings = false;
    let detected = state.agents.detected.clone();

    ui.column().w_fill().gap(10.0).body(|ui| {
        l1_card(ui, p, |ui| {
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .px(12.0)
                .py(12.0)
                .gap(12.0)
                .body(|ui| {
                    ui.column().w(Sizing::FILL).gap(2.0).body(|ui| {
                        ui.text(crate::t_str(MsgKey::AgentsEnableTitle))
                            .text_size(FS_BODY)
                            .font_semibold()
                            .text_color(p.text1);
                        ui.text(crate::t_str(MsgKey::AgentsEnableDesc))
                            .text_size(FS_SUB)
                            .text_color(p.text2);
                    });
                    if ui
                        .button(t_pub(MsgKey::AgentsEnableBtn))
                        .primary()
                        .small()
                        .clicked()
                    {
                        enable_clicked = true;
                    }
                });
        });

        section_label(ui, p, crate::t_str(MsgKey::AgentsDetectedHeading));

        l1_card(ui, p, |ui| {
            render_detected_row(
                ui,
                p,
                AgentProviderId::Antigravity,
                crate::t_str(MsgKey::AgentsDetectedAgy),
                detected.antigravity,
            );
            row_divider(ui, p);
            render_detected_row(
                ui,
                p,
                AgentProviderId::ClaudeCode,
                "%USERPROFILE%\\.claude\\.credentials.json",
                detected.claude,
            );
            row_divider(ui, p);
            render_detected_row(
                ui,
                p,
                AgentProviderId::CodexCli,
                "%USERPROFILE%\\.codex\\auth.json",
                detected.codex,
            );
            row_divider(ui, p);
            render_detected_row(
                ui,
                p,
                AgentProviderId::GitHubCopilot,
                crate::t_str(MsgKey::AgentsDetectedGithub),
                detected.copilot,
            );
            row_divider(ui, p);
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .px(12.0)
                .py(9.0)
                .gap(10.0)
                .body(|ui| {
                    ui.row().w(Sizing::FILL).items_center().gap(9.0).body(|ui| {
                        ui.icon(IconName::Lock).size(16.0).text_color(p.text2);
                        ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                            ui.text("OpenRouter / DeepSeek")
                                .text_size(FS_BODY)
                                .font_medium()
                                .text_color(p.text1);
                            ui.text(crate::t_str(MsgKey::AgentsDetectedApikey))
                                .text_size(FS_SUB)
                                .text_color(p.text3);
                        });
                    });
                    if ui.button(crate::t_str(MsgKey::AgentsAddKeyBtn)).small().clicked() {
                        open_key_settings = true;
                    }
                });
        });

        ui.text(crate::t_str(MsgKey::AgentsPrivacyFoot))
            .text_size(FS_META)
            .text_color(p.text3)
            .mx(2.0);
    });

    if enable_clicked {
        enable_with_detected(state);
    } else if open_key_settings {
        enable_with_detected(state);
        open_settings(state);
    }
}

fn render_detected_row(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    id: AgentProviderId,
    sub: &str,
    detected: bool,
) {
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .px(12.0)
        .py(9.0)
        .gap(10.0)
        .body(|ui| {
            ui.row().w(Sizing::FILL).items_center().gap(9.0).body(|ui| {
                draw_provider_logo(ui, id, 16.0, p.text2);
                ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                    ui.text(id.display_name())
                        .text_size(FS_BODY)
                        .font_medium()
                        .text_color(p.text1);
                    ui.text(sub)
                        .text_size(FS_SUB)
                        .text_color(p.text3)
                        .truncate();
                });
            });
            if detected {
                pill_tag(ui, p, crate::t_str(MsgKey::AgentsStatusOk), TagTone::Success);
            } else {
                pill_tag(ui, p, crate::t_str(MsgKey::AgentsNotLoggedIn), TagTone::Neutral);
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn render_multi_account_card(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    id: AgentProviderId,
    snaps: &[ProviderSnapshot],
    hide_accounts: bool,
    now: i64,
    open_detail_req: &mut Option<(AgentProviderId, String)>,
) {
    l1_card(ui, p, |ui| {
        ui.column().w_fill().gap(0.0).body(|ui| {
            // Clean provider header without redundant count pill
            ui.row()
                .w_fill()
                .px(11.0)
                .pt(9.0)
                .pb(6.0)
                .items_center()
                .justify_between()
                .body(|ui| {
                    ui.row().items_center().gap(7.0).body(|ui| {
                        draw_provider_logo(ui, id, 16.0, p.text2);
                        ui.text(id.display_name())
                            .text_size(FS_BODY)
                            .font_semibold()
                            .text_color(p.text1);
                    });
                });

            for snap in snaps {
                row_divider(ui, p);
                let acct_text = if snap.account.is_empty() {
                    "—".to_string()
                } else if hide_accounts {
                    mask_account(&snap.account)
                } else {
                    snap.account.clone()
                };
                let (status_lbl, status_tone) = match snap.status {
                    ProviderStatus::Ok => (t_pub(MsgKey::AgentsStatusOk), TagTone::Success),
                    ProviderStatus::Low => (t_pub(MsgKey::AgentsStatusLow), TagTone::Warning),
                    ProviderStatus::Backoff => {
                        (t_pub(MsgKey::AgentsStatusBackoff), TagTone::Neutral)
                    }
                    ProviderStatus::Unauthenticated => {
                        (t_pub(MsgKey::AgentsStatusUnauth), TagTone::Neutral)
                    }
                    ProviderStatus::Error => (t_pub(MsgKey::AgentsStatusError), TagTone::Error),
                };

                ui.column().w_fill().p(3.0).body(|ui| {
                    let resp = ui
                        .column()
                        .w_fill()
                        .rounded(R_ROW)
                        .px(9.0)
                        .py(8.0)
                        .gap(7.0)
                        .hover(|s| s.bg(p.row_hover))
                        .active(|s| s.bg(p.row_active))
                        .body_with_response(|ui| {
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .gap(8.0)
                                .body(|ui| {
                                    ui.row().w(Sizing::FILL).items_center().gap(6.0).body(|ui| {
                                        ui.text(&acct_text)
                                            .text_size(FS_CTRL)
                                            .font_medium()
                                            .text_color(p.text1)
                                            .truncate();
                                        if !snap.plan.is_empty() {
                                            pill_tag(ui, p, &snap.plan, TagTone::Neutral);
                                        }
                                    });
                                    pill_tag(ui, p, &status_lbl, status_tone);
                                });

                            if !snap.windows.is_empty() {
                                let cols = snap.windows.len().clamp(1, 2) as u32;
                                ui.grid_cols(cols).w_fill().gap(12.0).body(|ui| {
                                    for w in &snap.windows {
                                        render_window_meter(ui, p, w, now);
                                    }
                                });
                            }
                        });
                    if resp.clicked() {
                        *open_detail_req = Some((snap.id, snap.store_key()));
                    }
                });
            }
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_provider_card(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    snap: &ProviderSnapshot,
    hide_accounts: bool,
    now: i64,
    open_detail_req: &mut Option<(AgentProviderId, String)>,
    retry_req: &mut Option<AgentProviderId>,
) {
    let acct_text = if snap.account.is_empty() {
        String::new()
    } else if hide_accounts {
        mask_account(&snap.account)
    } else {
        snap.account.clone()
    };

    let (status_lbl, status_tone) = match snap.status {
        ProviderStatus::Ok => (t_pub(MsgKey::AgentsStatusOk), TagTone::Success),
        ProviderStatus::Low => (t_pub(MsgKey::AgentsStatusLow), TagTone::Warning),
        ProviderStatus::Backoff => (t_pub(MsgKey::AgentsStatusBackoff), TagTone::Neutral),
        ProviderStatus::Unauthenticated => (t_pub(MsgKey::AgentsStatusUnauth), TagTone::Neutral),
        ProviderStatus::Error => (t_pub(MsgKey::AgentsStatusError), TagTone::Error),
    };

    let mut card = ui
        .column()
        .w_fill()
        .bg(p.l1)
        .border(1.0, p.outline)
        .rounded(R_CARD)
        .px(13.0)
        .py(11.0)
        .gap(8.0)
        .hover(move |s| s.bg(p.row_hover).border(1.0, p.outline_hover))
        .active(move |s| s.bg(p.row_active).border(1.0, p.outline_hover));
    if !p.dark {
        card = card.shadow(4.0, 1.0, p.shadow_card);
    }
    let resp = card.body_with_response(|ui| {
        // Header: Name + Plan + Account | Status pill
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .gap(8.0)
            .body(|ui| {
                ui.column().w(Sizing::FILL).gap(1.0).body(|ui| {
                    ui.row().items_center().gap(6.0).body(|ui| {
                        draw_provider_logo(ui, snap.id, 16.0, p.text2);
                        ui.text(snap.id.display_name())
                            .text_size(FS_BODY)
                            .font_semibold()
                            .text_color(p.text1);
                        if !snap.plan.is_empty() {
                            pill_tag(ui, p, &snap.plan, TagTone::Neutral);
                        }
                    });
                    if !acct_text.is_empty() {
                        ui.text(&acct_text)
                            .text_size(FS_META)
                            .text_color(p.text3)
                            .truncate();
                    }
                });
                ui.row().items_center().gap(6.0).body(|ui| {
                    if format_usage_line(snap).is_none() && snap.updated_at_unix > 0 {
                        let ago = format_updated_ago(snap.updated_at_unix, now);
                        ui.text(&ago)
                            .text_size(FS_META)
                            .tabular_nums(true)
                            .text_color(p.text3);
                    }
                    pill_tag(ui, p, &status_lbl, status_tone);
                });
            });

        // Optional 429 rate-limit notice or compact error hint
        if snap.is_in_backoff(now)
            && let Some(until) = snap.retry_after_unix
        {
            let wait = format_countdown(until, now);
            let msg = t_args(MsgKey::AgentsBackoffNotice, &[&wait]);
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .px(9.0)
                .py(6.0)
                .rounded(R_CTRL)
                .bg(p.warning_bg)
                .gap(8.0)
                .body(|ui| {
                    ui.text(&msg)
                        .text_size(FS_SUB)
                        .text_color(p.warning)
                        .w(Sizing::FILL);
                    if ui.button(crate::t_str(MsgKey::AgentsRetryNow)).small().clicked() {
                        *retry_req = Some(snap.id);
                    }
                });
        } else if let Some(err) = &snap.error_message {
            let msg = localize_error(err);
            ui.text(&msg)
                .text_size(FS_SUB)
                .text_color(if snap.status == ProviderStatus::Error {
                    p.error
                } else {
                    p.text3
                })
                .truncate();
        }

        // Quota windows (1 or 2 columns)
        if !snap.windows.is_empty() {
            let cols = snap.windows.len().clamp(1, 2) as u32;
            ui.grid_cols(cols).w_fill().gap(12.0).body(|ui| {
                for w in &snap.windows {
                    render_window_meter(ui, p, w, now);
                }
            });
        }

        // Compact footer only when today's local token/request stats exist
        if let Some(usage_str) = format_usage_line(snap) {
            row_divider(ui, p);
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .gap(8.0)
                .body(|ui| {
                    ui.text(&usage_str)
                        .text_size(FS_META)
                        .tabular_nums(true)
                        .text_color(p.text3);
                    if snap.updated_at_unix > 0 {
                        let ago = format_updated_ago(snap.updated_at_unix, now);
                        ui.text(&ago)
                            .text_size(FS_META)
                            .tabular_nums(true)
                            .text_color(p.text3);
                    }
                });
        }
    });
    if resp.clicked() && retry_req.is_none() {
        *open_detail_req = Some((snap.id, snap.store_key()));
    }
}

fn window_label(raw: &str) -> String {
    match raw {
        "5h" => t_pub(MsgKey::AgentsWin5h),
        "7d" => t_pub(MsgKey::AgentsWin7d),
        "monthly" => t_pub(MsgKey::AgentsWinMonthly),
        "balance" => t_pub(MsgKey::AgentsWinBalance),
        other => other.to_string(),
    }
}

fn render_window_meter(ui: &mut Ui<'_>, p: &CandyPalette, w: &QuotaWindow, now: i64) {
    let is_low = w.remain_pct <= candykit_core::agent_usage::LOW_QUOTA_THRESHOLD_PCT;
    let detail = t_args(MsgKey::AgentsRemain, &[&w.detail]);
    let reset = if let Some(ts) = w.reset_at_unix {
        t_args(MsgKey::AgentsResetIn, &[&format_countdown(ts, now)])
    } else {
        w.reset_hint.clone()
    };

    ui.column().w_fill().gap(4.0).body(|ui| {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .gap(6.0)
            .body(|ui| {
                ui.text(window_label(&w.label))
                    .text_size(FS_SUB)
                    .font_medium()
                    .text_color(p.text2);
                ui.row().items_center().gap(6.0).body(|ui| {
                    ui.text(&detail)
                        .text_size(FS_SUB)
                        .font_semibold()
                        .tabular_nums(true)
                        .text_color(if is_low { p.warning } else { p.text1 });
                    if !reset.is_empty() {
                        ui.text(&reset)
                            .text_size(FS_META)
                            .tabular_nums(true)
                            .text_color(p.text3);
                    }
                });
            });

        let frac = (f64::from(w.remain_pct) / 100.0).clamp(0.0, 1.0);
        let mut bar_theme = ui.theme();
        let track = p.text1.alpha(if p.dark { 0.14 } else { 0.10 });
        bar_theme.accent = if is_low { p.warning } else { p.primary };
        bar_theme.muted = track;
        bar_theme.secondary = track;
        ui.with_theme_body(bar_theme, |ui| {
            ui.progress(frac).w_fill();
        });
    });
}

fn format_updated_ago(updated_at: i64, now: i64) -> String {
    let diff = (now - updated_at).max(0);
    if diff < 60 {
        t_pub(MsgKey::AgentsJustNow)
    } else if diff < 3600 {
        t_args(MsgKey::AgentsMinsAgo, &[&(diff / 60).to_string()])
    } else {
        t_args(MsgKey::AgentsHoursAgo, &[&(diff / 3600).to_string()])
    }
}

fn format_usage_line(snap: &ProviderSnapshot) -> Option<String> {
    let u = snap.usage.as_ref()?;
    if let Some(reqs) = u.today_requests {
        let req_str = t_args(MsgKey::AgentsReqCount, &[&reqs.to_string()]);
        return Some(format!("{} · {req_str}", t_pub(MsgKey::AgentsPeriodToday)));
    }
    if u.today_tokens > 0 {
        return Some(format!(
            "{} · {} tokens",
            t_pub(MsgKey::AgentsPeriodToday),
            format_tokens(u.today_tokens)
        ));
    }
    None
}

// ============================================================================
// Right-side Drawers (Detail Sheet & Feature Settings Sheet)
// ============================================================================

pub fn render_overlays(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    render_detail_drawer(ui, p, state);
    render_settings_drawer(ui, p, state);
}

fn render_detail_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let Some(id) = state.agents.detail_id else {
        return;
    };
    if ui.dialog_dismissed("agents_detail_drawer") {
        state.agents.detail_id = None;
        return;
    }

    let hide_accounts = cfg_map(|c| c.agent_usage.hide_accounts);
    let snap = state
        .agents
        .detail_key
        .as_deref()
        .and_then(|k| state.agents.store.get_by_key(k))
        .or_else(|| state.agents.store.get(id))
        .cloned()
        .unwrap_or_else(|| ProviderSnapshot {
            id,
            ..Default::default()
        });
    let snap_key = snap.store_key();
    let multi_for_id = state.agents.store.snapshots_for(id).len() >= 2;
    let now = crate::agent_usage::logs::now_unix_secs();
    let acct = if snap.account.is_empty() {
        "—".to_string()
    } else if hide_accounts {
        mask_account(&snap.account)
    } else {
        snap.account.clone()
    };

    let mut close_req = false;
    let mut refresh_req = false;
    let mut remove_req = false;
    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);

    ui.with_theme_body(canvas_th, |ui| {
        ui.sheet("agents_detail_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        if drawer_header_leading(ui, p, id.display_name(), |ui| {
                            draw_provider_logo(ui, id, 17.0, p.text2);
                        }) {
                            close_req = true;
                        }
                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .py(12.0)
                            .pl(14.0)
                            .pr(10.0)
                            .body(|ui| {
                                ui.column().w_fill().gap(10.0).body(|ui| {
                                    if let Some(err) = &snap.error_message {
                                        let msg = localize_error(err);
                                        ui.alert(&msg).warning();
                                    }

                                    sheet_card(
                                        ui,
                                        p,
                                        crate::t_str(MsgKey::AgentsDrawerAcctSection),
                                        |ui| {
                                            drawer_kv_group(ui, |ui| {
                                                drawer_kv_row(
                                                    ui,
                                                    p,
                                                    crate::t_str(MsgKey::AgentsDrawerAcctLabel),
                                                    &acct,
                                                );
                                                if let Some(u) = &snap.usage {
                                                    drawer_kv_row(
                                                        ui,
                                                        p,
                                                        crate::t_str(MsgKey::AgentsDrawerToday),
                                                        &format!(
                                                            "{} · {}",
                                                            format_tokens(u.today_tokens),
                                                            format_usd(u.today_cost_usd)
                                                        ),
                                                    );
                                                    drawer_kv_row(
                                                        ui,
                                                        p,
                                                        crate::t_str(MsgKey::AgentsDrawerWeek),
                                                        &format!(
                                                            "{} · {}",
                                                            format_tokens(u.week_tokens),
                                                            format_usd(u.week_cost_usd)
                                                        ),
                                                    );
                                                }
                                            });
                                        },
                                    );

                                    if !snap.windows.is_empty() {
                                        sheet_card(
                                            ui,
                                            p,
                                            crate::t_str(MsgKey::AgentsDrawerWindows),
                                            |ui| {
                                                ui.column().w_fill().gap(10.0).body(|ui| {
                                                    for w in &snap.windows {
                                                        render_window_meter(ui, p, w, now);
                                                    }
                                                });
                                            },
                                        );
                                    }

                                    if !snap.cred_path.is_empty() || !snap.log_path.is_empty() {
                                        sheet_card(
                                            ui,
                                            p,
                                            crate::t_str(MsgKey::AgentsDrawerSources),
                                            |ui| {
                                                ui.column().w_fill().gap(6.0).body(|ui| {
                                                    if !snap.cred_path.is_empty() {
                                                        ui.text(t_pub(
                                                            MsgKey::AgentsDrawerCredPath,
                                                        ))
                                                        .text_size(FS_META)
                                                        .text_color(p.text3);
                                                        render_mono_path_box(
                                                            ui,
                                                            p,
                                                            &snap.cred_path,
                                                            R_CTRL,
                                                        );
                                                    }
                                                    if !snap.log_path.is_empty() {
                                                        ui.text(crate::t_str(MsgKey::AgentsDrawerLogPath))
                                                            .text_size(FS_META)
                                                            .text_color(p.text3);
                                                        render_mono_path_box(
                                                            ui,
                                                            p,
                                                            &snap.log_path,
                                                            R_CTRL,
                                                        );
                                                    }
                                                });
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
                            .px(16.0)
                            .py(10.0)
                            .gap(8.0)
                            .body(|ui| {
                                if multi_for_id {
                                    if ui
                                        .button(t_pub(MsgKey::AgentsKeyClear))
                                        .ghost()
                                        .small()
                                        .clicked()
                                    {
                                        remove_req = true;
                                        close_req = true;
                                    }
                                } else {
                                    ui.spacer();
                                }
                                ui.row().items_center().gap(8.0).body(|ui| {
                                    if ui
                                        .button(t_pub(MsgKey::BtnClose))
                                        .outline()
                                        .small()
                                        .clicked()
                                    {
                                        close_req = true;
                                    }
                                    if ui
                                        .button(t_pub(MsgKey::AgentsBtnRefresh))
                                        .primary()
                                        .small()
                                        .clicked()
                                    {
                                        refresh_req = true;
                                        close_req = true;
                                    }
                                });
                            });
                    });
                });
            });
    });

    if remove_req {
        state.agents.store.remove_by_key(&snap_key);
        crate::agent_usage::save_store(&state.agents.store);
    }
    if close_req {
        state.agents.detail_id = None;
        state.agents.detail_key = None;
        ui.close_dialog("agents_detail_drawer");
    }
    if refresh_req {
        start_refresh(state, Some(id));
    }
}

fn render_settings_drawer(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.agents.settings_drawer_open {
        return;
    }
    if ui.dialog_dismissed("agents_settings_drawer") {
        state.agents.settings_drawer_open = false;
        return;
    }

    let mut cfg = cfg_map(|c| c.agent_usage.clone());
    let detected = state.agents.detected.clone();
    let mut cfg_changed = false;
    let mut close_req = false;
    let mut verify_req: Option<(AgentProviderId, String)> = None;
    let mut clear_req: Option<AgentProviderId> = None;

    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);

    ui.with_theme_body(canvas_th, |ui| {
        ui.sheet("agents_settings_drawer")
            .side(Side::Right)
            .size(404.0)
            .body(|ui| {
                ui.with_theme_body(inner_th, |ui| {
                    ui.column().fill().body(|ui| {
                        if drawer_header(ui, p, crate::t_str(MsgKey::FeatureSettings)) {
                            close_req = true;
                        }

                        ui.scroll()
                            .w_fill()
                            .h(Sizing::FILL)
                            .py(12.0)
                            .pl(14.0)
                            .pr(10.0)
                            .body(|ui| {
                                ui.column().w_fill().gap(10.0).body(|ui| {
                                    // Master switch
                                    sheet_list_card(ui, p, "", |ui| {
                                        if setting_switch_row(
                                            ui,
                                            p,
                                            crate::t_str(MsgKey::AgentsEnableTitle),
                                            Some(crate::t_str(MsgKey::AgentsEnableDesc)),
                                            false,
                                            &mut cfg.enabled,
                                            None,
                                        ) {
                                            cfg_changed = true;
                                        }
                                    });

                                    // Local CLI & Integration sources
                                    sheet_list_card(
                                        ui,
                                        p,
                                        crate::t_str(MsgKey::AgentsSetCliGroup),
                                        |ui| {
                                            for id in [
                                                AgentProviderId::Antigravity,
                                                AgentProviderId::ClaudeCode,
                                                AgentProviderId::CodexCli,
                                                AgentProviderId::GitHubCopilot,
                                            ] {
                                                let mut on = cfg.enabled_providers.contains(&id);
                                                let sub = if detected.is_detected(id) {
                                                    t_pub(MsgKey::AgentsStatusOk)
                                                } else {
                                                    t_pub(MsgKey::AgentsNotLoggedIn)
                                                };
                                                if setting_switch_row_leading(
                                                    ui,
                                                    p,
                                                    id.display_name(),
                                                    Some(&sub),
                                                    false,
                                                    &mut on,
                                                    None,
                                                    |ui| {
                                                        draw_provider_logo(ui, id, 16.0, p.text2);
                                                    },
                                                ) {
                                                    if on {
                                                        if !cfg.enabled_providers.contains(&id) {
                                                            cfg.enabled_providers.push(id);
                                                        }
                                                    } else {
                                                        cfg.enabled_providers.retain(|x| *x != id);
                                                    }
                                                    cfg_changed = true;
                                                }
                                            }
                                            // Probe-only Gemini CLI status row
                                            setting_row_leading(
                                                ui,
                                                p,
                                                AgentProviderId::GeminiCli.display_name(),
                                                Some(crate::t_str(MsgKey::AgentsNotLoggedIn)),
                                                false,
                                                |ui| {
                                                    draw_provider_logo(
                                                        ui,
                                                        AgentProviderId::GeminiCli,
                                                        16.0,
                                                        p.text2,
                                                    );
                                                },
                                                |ui| {
                                                    pill_tag(
                                                        ui,
                                                        p,
                                                        crate::t_str(MsgKey::AgentsNotLoggedIn),
                                                        TagTone::Neutral,
                                                    );
                                                },
                                            );
                                        },
                                    );

                                    // API Key balances (OpenRouter & DeepSeek)
                                    sheet_card(ui, p, crate::t_str(MsgKey::AgentsSetApikeyGroup), |ui| {
                                        ui.column().w_fill().gap(10.0).body(|ui| {
                                            render_apikey_block(
                                                ui,
                                                p,
                                                AgentProviderId::OpenRouter,
                                                &mut state.agents.openrouter_input,
                                                state.agents.openrouter_saved,
                                                state.agents.verifying_key
                                                    == Some(AgentProviderId::OpenRouter),
                                                &mut verify_req,
                                                &mut clear_req,
                                            );
                                            row_divider(ui, p);
                                            render_apikey_block(
                                                ui,
                                                p,
                                                AgentProviderId::DeepSeek,
                                                &mut state.agents.deepseek_input,
                                                state.agents.deepseek_saved,
                                                state.agents.verifying_key
                                                    == Some(AgentProviderId::DeepSeek),
                                                &mut verify_req,
                                                &mut clear_req,
                                            );
                                            if let Some(err) = &state.agents.key_error {
                                                let msg = localize_error(err);
                                                ui.text(&msg)
                                                    .text_size(FS_META)
                                                    .text_color(p.error);
                                            }
                                        });
                                    });

                                    // Refresh & Display
                                    sheet_list_card(
                                        ui,
                                        p,
                                        crate::t_str(MsgKey::AgentsSetRefreshGroup),
                                        |ui| {
                                            if setting_switch_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::AgentsSetRefreshOpen),
                                                Some(crate::t_str(MsgKey::AgentsSetRefreshOpenSub)),
                                                false,
                                                &mut cfg.refresh_on_open,
                                                None,
                                            ) {
                                                cfg_changed = true;
                                            }
                                            if setting_switch_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::AgentsSetHideAcct),
                                                None,
                                                false,
                                                &mut cfg.hide_accounts,
                                                None,
                                            ) {
                                                cfg_changed = true;
                                            }
                                            let labels = [
                                                t_pub(MsgKey::AgentsInterval15m),
                                                t_pub(MsgKey::AgentsInterval30m),
                                                t_pub(MsgKey::AgentsIntervalManual),
                                            ];
                                            let label_refs: [&str; 3] =
                                                [&labels[0], &labels[1], &labels[2]];
                                            let idx = AgentSyncInterval::ALL
                                                .iter()
                                                .position(|&x| x == cfg.sync_interval)
                                                .unwrap_or(0);
                                            setting_row(
                                                ui,
                                                p,
                                                crate::t_str(MsgKey::AgentsSetInterval),
                                                Some(crate::t_str(MsgKey::AgentsSetIntervalSub)),
                                                false,
                                                |ui| {
                                                    if let Some(new_idx) = select_index(
                                                        ui,
                                                        idx,
                                                        &label_refs,
                                                        Sizing::Fixed(W_CTRL_SM),
                                                        false,
                                                        None,
                                                    ) {
                                                        cfg.sync_interval =
                                                            AgentSyncInterval::ALL[new_idx];
                                                        cfg_changed = true;
                                                    }
                                                },
                                            );
                                        },
                                    );
                                });
                            });

                        ui.separator();
                        ui.row()
                            .w_fill()
                            .justify_end()
                            .px(16.0)
                            .py(10.0)
                            .body(|ui| {
                                if ui
                                    .button(t_pub(MsgKey::BtnClose))
                                    .primary()
                                    .small()
                                    .clicked()
                                {
                                    close_req = true;
                                }
                            });
                    });
                });
            });
    });

    if cfg_changed {
        let _ = edit_config(|c| c.agent_usage = cfg);
    }
    if let Some((id, key)) = verify_req {
        state.agents.verifying_key = Some(id);
        state.agents.key_error = None;
        crate::app::AppRuntime::global().tasks().spawn_latest(
            SLOT_AGENTS_VERIFY_KEY,
            move |_token| {
                let res = crate::agent_usage::verify_and_save_api_key(id, &key);
                (id, res)
            },
        );
    }
    if let Some(id) = clear_req {
        crate::agent_usage::clear_api_key(id);
        match id {
            AgentProviderId::OpenRouter => state.agents.openrouter_saved = false,
            AgentProviderId::DeepSeek => state.agents.deepseek_saved = false,
            _ => {}
        }
        let _ = edit_config(|c| c.agent_usage.enabled_providers.retain(|x| *x != id));
    }
    if close_req {
        state.agents.settings_drawer_open = false;
        ui.close_dialog("agents_settings_drawer");
    }
}

fn localize_error(raw: &str) -> String {
    match raw {
        "err:agy_missing" | "agy CLI not found on PATH" => t_pub(MsgKey::AgentsErrAgyMissing),
        "err:auth" => t_pub(MsgKey::AgentsErrAuth),
        "err:rate_limit" | "HTTP 429" => t_pub(MsgKey::AgentsErrRateLimit),
        "err:key_empty" | "API key is empty" => t_pub(MsgKey::AgentsErrKeyEmpty),
        other => {
            if let Some(code) = other.strip_prefix("err:http:") {
                t_args(MsgKey::AgentsErrHttp, &[code])
            } else {
                other.to_string()
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_apikey_block(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    id: AgentProviderId,
    input: &mut String,
    saved: bool,
    verifying: bool,
    verify_req: &mut Option<(AgentProviderId, String)>,
    clear_req: &mut Option<AgentProviderId>,
) {
    ui.column().w_fill().gap(6.0).body(|ui| {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .body(|ui| {
                ui.row().items_center().gap(6.0).body(|ui| {
                    draw_provider_logo(ui, id, 15.0, p.text2);
                    ui.text(id.display_name())
                        .text_size(FS_CTRL)
                        .font_medium()
                        .text_color(p.text1);
                });
                let st = if saved {
                    t_pub(MsgKey::AgentsKeySaved)
                } else {
                    t_pub(MsgKey::AgentsKeyUnset)
                };
                ui.text(&st)
                    .text_size(FS_META)
                    .text_color(if saved { p.success } else { p.text3 });
            });
        ui.row().w_fill().items_center().gap(6.0).body(|ui| {
            ui.text_input(input)
                .password()
                .placeholder(crate::t_str(MsgKey::AgentsKeyPh))
                .small()
                .w(Sizing::FILL);
            let can_verify = !verifying && !input.trim().is_empty();
            if ui
                .button(t_pub(MsgKey::AgentsKeyVerify))
                .small()
                .disabled(!can_verify)
                .clicked()
                && can_verify
            {
                *verify_req = Some((id, input.clone()));
            }
            if saved
                && ui
                    .button(t_pub(MsgKey::AgentsKeyClear))
                    .ghost()
                    .small()
                    .clicked()
            {
                *clear_req = Some(id);
            }
        });
    });
}
