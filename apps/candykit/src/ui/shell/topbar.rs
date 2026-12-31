//! Merged `48px` draggable window topbar, status pills, pin & hide-to-tray controls.

use candykit_core::i18n::MsgKey;
use cpui::{Style, Ui};

use crate::selfupdate::Phase;
use crate::ui::chrome::apply_window_pinned;
use crate::ui::pages::table::spec_for;
use crate::ui::state::{UiState, UpdateModal};
use crate::ui::tokens::{CandyPalette, FS_PAGE, FS_SUB};
use crate::ui::widgets::ContainerDynExt;
use crate::{t_args, t_pub};

#[inline(never)]
pub(crate) fn topbar_pill(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    label: &str,
    interactive: bool,
    tabular: bool,
) -> cpui::Response {
    let hc = crate::theme::contrast::active();
    let (pill_bg, pill_bg_hover, pill_bg_active, pill_border, pill_border_hover) = if hc {
        (p.primary, p.primary, p.primary, p.primary, p.text1)
    } else {
        (
            p.l0.mix(p.primary, if p.dark { 0.16 } else { 0.10 }),
            p.l0.mix(p.primary, if p.dark { 0.24 } else { 0.16 }),
            p.l0.mix(p.primary, if p.dark { 0.30 } else { 0.22 }),
            p.l0.mix(p.primary, if p.dark { 0.36 } else { 0.24 }),
            p.l0.mix(p.primary, if p.dark { 0.52 } else { 0.40 }),
        )
    };
    let dot_bg = if hc { p.on_primary } else { p.primary };
    let mut pill = ui
        .row()
        .h(24.0)
        .px(9.0)
        .rounded(99.0)
        .items_center()
        .gap(5.0)
        .bg(pill_bg)
        .border(1.0, pill_border);
    if interactive {
        pill = pill
            .hover(move |s| s.bg(pill_bg_hover).border(1.0, pill_border_hover))
            .active(move |s| s.bg(pill_bg_active).border(1.0, pill_border_hover));
    }
    pill.body_with_response(|ui| {
        ui.container(Style::default().w(6.0).h(6.0).rounded(99.0).bg(dot_bg));
        let mut txt = ui
            .text(label)
            .text_size(FS_SUB)
            .font_medium()
            .text_color(p.on_primary_container);
        if tabular {
            txt = txt.tabular_nums(true);
        }
        let _ = txt;
    })
}

/// Renders the 48px draggable topbar; returns `true` when the user clicked the
/// hide-to-tray close button.
pub(crate) fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) -> bool {
    let downloading_update = match crate::selfupdate::phase() {
        Phase::Downloading { version, percent } => Some((version, percent)),
        _ => None,
    };
    let stable_update_ver = if downloading_update.is_none() && state.show_stable_update_pill {
        crate::selfupdate::pending_update_version()
    } else {
        None
    };

    let spec = spec_for(state.page);
    let page_title = candykit_core::i18n::get(state.lang, spec.title);
    let mut hide_requested = false;

    ui.row()
        .w_fill()
        .h(48.0)
        .pl(20.0)
        .pr(10.0)
        .justify_between()
        .items_center()
        .drag_window()
        .body(|ui| {
            ui.row().items_center().gap(10.0).body(|ui| {
                ui.text(page_title)
                    .text_size(FS_PAGE)
                    .font_semibold()
                    .text_color(p.text1);

                if let Some(pill_fn) = spec.topbar_pill {
                    pill_fn(ui, p, state);
                }
            });

            ui.row().items_center().gap(4.0).body(|ui| {
                let top_update_pill: Option<(String, String, bool)> =
                    if let Some((ver, pct)) = &downloading_update {
                        Some((
                            t_args(MsgKey::PanelUpdateDownloading, &[&pct.to_string()]),
                            ver.clone(),
                            ver.contains('-'),
                        ))
                    } else {
                        stable_update_ver.as_ref().map(|ver| {
                            (t_args(MsgKey::TitleUpdatePill, &[ver]), ver.clone(), false)
                        })
                    };
                if let Some((pill_lbl, ver, prerelease)) = top_update_pill {
                    let resp = topbar_pill(ui, p, &pill_lbl, true, true);
                    if resp.clicked() {
                        state.open_update(UpdateModal {
                            version: ver,
                            prerelease,
                            offer: None,
                            closing: false,
                        });
                    }
                    // Visual separation between app update pill and window controls.
                    ui.container(Style::default().w(1.0).h(14.0).mx(5.0).bg(p.divider));
                }

                let pin_tip = t_pub(if state.pinned {
                    MsgKey::TipUnpinWindow
                } else {
                    MsgKey::TipPinWindow
                });
                if crate::ui::widgets::pin_toggle_icon_btn(ui, p, state.pinned, &pin_tip) {
                    state.pinned = !state.pinned;
                    apply_window_pinned(ui, state);
                    crate::automation::save_window_pinned(state.pinned);
                }

                if crate::ui::widgets::window_close_btn(ui, p, crate::t_str(MsgKey::TipCloseTray)) {
                    hide_requested = true;
                }
            });
        });

    hide_requested
}
