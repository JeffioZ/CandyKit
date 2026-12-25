//! Left full-height `176px` grouped navigation rail driven by [`PAGES`].

use cpui::{Sizing, Ui};

use crate::ui::pages::table::{NavGroup, PAGES};
use crate::ui::state::{Page, UiState};
use crate::ui::tokens::{CandyPalette, FS_CARD, FS_META, R_CTRL, SIDEBAR_W};
use crate::ui::widgets::{ContainerDynExt, UiDynExt, draw_brand_logo};

pub(crate) fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let ctx_pending = state.ctx_mgr.pending_hklm.len();
    let startup_pending = state.startup.pending_ops.len();
    let hosts_pending = state.hosts.pending_count();
    let monitor_updatable = state.monitor.updatable_count();
    let agents_low = crate::ui::pages::agents::low_badge_count(state);
    let mut nav_page = state.page;

    // Map native cpui::sidebar_item geometry & selection surface to CandyKit tokens.
    // cpui::sidebar_item paints selected at `muted.alpha(1.0)` and hover at `muted.alpha(0.5)`
    // over `L0`. Use a dedicated Mineral Cobalt rail fill with enough separation from `L0`
    // so both hover (50%) and selected (100%) stay clearly legible in Light and Dark modes.
    let mut sb_theme = ui.theme();
    sb_theme.muted = if crate::theme::contrast::active() {
        p.primary_container
    } else {
        cpui::Color::hex(0xCFE0FC).mix(cpui::Color::hex(0x23355C), state.theme_t)
    };
    sb_theme.foreground = p.text1;
    sb_theme.muted_foreground = p.text2;
    sb_theme.row_height = 32.0;
    sb_theme.radius_sm = R_CTRL;

    let rail_bg = if crate::theme::contrast::active() {
        p.l0
    } else {
        p.l0.mix(p.l2, if p.dark { 0.28 } else { 0.32 })
    };
    ui.column()
        .w(SIDEBAR_W)
        .h_fill()
        .bg(rail_bg)
        .px(10.0)
        .pb(10.0)
        .body(|ui| {
            // 48px draggable brand header row aligned horizontally with the 48px merged topbar
            ui.row()
                .w_fill()
                .h(48.0)
                .items_center()
                .justify_between()
                .px(6.0)
                .drag_window()
                .body(|ui| {
                    ui.row().items_center().gap(8.0).body(|ui| {
                        draw_brand_logo(ui, 24.0, state.theme_t);
                        ui.text("CandyKit")
                            .text_size(FS_CARD)
                            .font_semibold()
                            .text_color(p.text1);
                    });
                    ui.text(format!("v{}", crate::APP_VERSION))
                        .text_size(FS_META)
                        .font_medium()
                        .tabular_nums(true)
                        .text_color(p.text3);
                });

            ui.with_theme_body(sb_theme, |ui| {
                let lang = state.lang;
                // Scrollable grouped navigation driven by `PAGES`
                ui.scroll().w_fill().h(Sizing::FILL).body(|ui| {
                    ui.column().w_fill().gap(2.0).body(|ui| {
                        let mut last_group = None;
                        for spec in PAGES.iter().filter(|s| s.group != NavGroup::Footer) {
                            if last_group != Some(spec.group) {
                                if let Some(group_key) = spec.group.label_key() {
                                    ui.sidebar_label(candykit_core::i18n::get(lang, group_key));
                                }
                                last_group = Some(spec.group);
                            }
                            let mut el = ui
                                .sidebar_item(
                                    &mut nav_page,
                                    spec.page,
                                    candykit_core::i18n::get(lang, spec.nav_label),
                                )
                                .icon(spec.icon);
                            let badge = match spec.page {
                                Page::Startup => startup_pending,
                                Page::Ctx => ctx_pending,
                                Page::Agents => agents_low,
                                Page::Monitor => monitor_updatable,
                                Page::Hosts => hosts_pending,
                                _ => 0,
                            };
                            if badge > 0 {
                                el = el.badge(badge);
                            }
                            let _ = el;
                        }
                    });
                });

                // Pinned Footer (`Settings`) driven by `PAGES`
                ui.column().w_fill().pt(8.0).gap(8.0).body(|ui| {
                    ui.separator();
                    for spec in PAGES.iter().filter(|s| s.group == NavGroup::Footer) {
                        ui.sidebar_item(
                            &mut nav_page,
                            spec.page,
                            candykit_core::i18n::get(lang, spec.nav_label),
                        )
                        .icon(spec.icon);
                    }
                });
            });
        });

    if nav_page != state.page {
        state.navigate_to(nav_page);
    }
}
