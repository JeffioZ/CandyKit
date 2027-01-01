use super::*;
use candykit_core::i18n::MsgKey;

pub fn section_label(ui: &mut Ui<'_>, p: &CandyPalette, text: &str) {
    ui.text(text)
        .text_size(FS_CTRL)
        .font_semibold()
        .text_color(p.text3)
        .mt(14.0)
        .mb(6.0)
        .ml(2.0);
}

/// Top section label with tight top spacing.
pub fn section_label_first(ui: &mut Ui<'_>, p: &CandyPalette, text: &str) {
    ui.text(text)
        .text_size(FS_CTRL)
        .font_semibold()
        .text_color(p.text3)
        .mt(2.0)
        .mb(6.0)
        .ml(2.0);
}

/// Pure solid `L1` card container with `1px` `Outline` border and `14px` radius.
#[inline]
pub fn l1_card(ui: &mut Ui<'_>, p: &CandyPalette, body: impl FnOnce(&mut Ui<'_>)) {
    let mut slot = Some(body);
    l1_card_inner(ui, p, false, &mut |ui| {
        if let Some(f) = slot.take() {
            f(ui);
        }
    });
}

/// Height-filling variant of [`l1_card`] for virtual-list pages that own their
/// own scrolling instead of sitting inside an outer scroll container.
#[inline]
pub fn l1_card_fill(ui: &mut Ui<'_>, p: &CandyPalette, body: impl FnOnce(&mut Ui<'_>)) {
    let mut slot = Some(body);
    l1_card_inner(ui, p, true, &mut |ui| {
        if let Some(f) = slot.take() {
            f(ui);
        }
    });
}

#[inline(never)]
fn l1_card_inner(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    fill_h: bool,
    body: &mut dyn FnMut(&mut Ui<'_>),
) {
    let mut c = ui
        .column()
        .w_fill()
        .bg(p.l1)
        .border(1.0, p.outline)
        .rounded(R_CARD)
        .p(2.0);
    if fill_h {
        c = c.h_fill();
    }
    if !p.dark {
        c = c.shadow(4.0, 1.0, p.shadow_card);
    }
    place_container(c, body);
}

/// Virtual list hosted inside an `L1` card that fills the remaining viewport
/// height cleanly without nested scrollbars, yet shrinks snugly to its rows
/// when the content fits on screen.
///
/// The outer `h_fill()` wrapper always spans the exact remaining height (after
/// sticky toolbars, animated UAC bar, refresh banners, and search inputs), so
/// `resp.rect().h` provides a live measurement without hardcoded pixel offsets.
#[inline]
pub fn l1_virtual_list(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    id: &str,
    count: usize,
    row_h: f32,
    mut render_row: impl FnMut(&mut Ui<'_>, usize),
) {
    l1_virtual_list_inner(ui, p, id, count, row_h, &mut render_row);
}

#[inline(never)]
fn l1_virtual_list_inner(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    id: &str,
    count: usize,
    row_h: f32,
    render_row: &mut dyn FnMut(&mut Ui<'_>, usize),
) {
    let mut avail_h = 0.0f32;
    ui.local_mut(
        id,
        || 0.0f32,
        |cached| {
            avail_h = *cached;
        },
    );
    let content_h = count as f32 * row_h;
    // Card border (2px) + vertical padding (4px) = 6px overhead.
    let fits = avail_h > 1.0 && (content_h + 6.0) <= avail_h;

    let resp = ui.column().w_fill().h_fill().body_with_response(|ui| {
        if fits {
            l1_card(ui, p, |ui| {
                ui.list(count)
                    .row_height(row_h)
                    .h(content_h)
                    .show(|ui, pos| render_row(ui, pos));
            });
        } else {
            l1_card_fill(ui, p, |ui| {
                ui.list(count)
                    .row_height(row_h)
                    .h_fill()
                    .show(|ui, pos| render_row(ui, pos));
            });
        }
    });

    let measured = resp.rect().h;
    if measured > 1.0 {
        let next_fits = (content_h + 6.0) <= measured;
        ui.local_mut(
            id,
            || 0.0f32,
            |cached| {
                *cached = measured;
            },
        );
        if next_fits != fits {
            ui.request_repaint();
        }
    }
}

/// Drawer inner `L1` card (`12px` radius, `11px 13px` padding, `10px` gap).
#[inline]
pub fn sheet_card(ui: &mut Ui<'_>, p: &CandyPalette, title: &str, body: impl FnOnce(&mut Ui<'_>)) {
    let mut slot = Some(body);
    sheet_card_inner(ui, p, title, &mut |ui| {
        if let Some(f) = slot.take() {
            f(ui);
        }
    });
}

#[inline(never)]
fn sheet_card_inner(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    title: &str,
    body: &mut dyn FnMut(&mut Ui<'_>),
) {
    ui.column().w_fill().gap(6.0).body(|ui| {
        if !title.is_empty() {
            ui.text(title)
                .text_size(FS_META)
                .font_semibold()
                .text_color(p.text3)
                .ml(2.0);
        }
        place_container(
            ui.column()
                .w_fill()
                .bg(p.l1)
                .border(1.0, p.outline)
                .rounded(R_SHEET_CARD)
                .px(13.0)
                .py(11.0)
                .gap(10.0),
            body,
        );
    });
}

/// Drawer inner `L1` card for full-bleed `setting_row` / `setting_switch_row`
/// lists (`12px` radius, `2px` inset so row `px(12) py(10)` padding does not
/// double-stack with `sheet_card`'s `px(13) py(11)`).
#[inline]
pub fn sheet_list_card(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    title: &str,
    body: impl FnOnce(&mut Ui<'_>),
) {
    let mut slot = Some(body);
    sheet_list_card_inner(ui, p, title, &mut |ui| {
        if let Some(f) = slot.take() {
            f(ui);
        }
    });
}

#[inline(never)]
fn sheet_list_card_inner(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    title: &str,
    body: &mut dyn FnMut(&mut Ui<'_>),
) {
    ui.column().w_fill().gap(6.0).body(|ui| {
        if !title.is_empty() {
            ui.text(title)
                .text_size(FS_META)
                .font_semibold()
                .text_color(p.text3)
                .ml(2.0);
        }
        place_container(
            ui.column()
                .w_fill()
                .bg(p.l1)
                .border(1.0, p.outline)
                .rounded(R_SHEET_CARD)
                .p(2.0),
            body,
        );
    });
}

/// Estimates monospace/UI display column width (ASCII = 1, wide/CJK = 2)
/// so truncated dynamic labels attach hover tooltips without firing on tiny
/// 2–4 character status words.
pub fn text_display_cols(s: &str) -> usize {
    s.chars().map(|ch| if ch.is_ascii() { 1 } else { 2 }).sum()
}

/// Standard `404px` drawer header: truncated semibold title (with hover tooltip
/// when long), close icon button, and bottom separator.
/// Returns `true` when the close button is clicked.
#[inline]
pub fn drawer_header(ui: &mut Ui<'_>, p: &CandyPalette, title: &str) -> bool {
    drawer_header_with(ui, p, title, |_| {})
}

/// Standard `404px` drawer header with a leading icon/graphic placed before the
/// title. Returns `true` when closed.
#[inline]
pub fn drawer_header_leading(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    title: &str,
    leading: impl FnOnce(&mut Ui<'_>),
) -> bool {
    let mut lead_slot = Some(leading);
    drawer_header_inner(
        ui,
        p,
        title,
        Some(&mut |ui| {
            if let Some(f) = lead_slot.take() {
                f(ui);
            }
        }),
        &mut |_| {},
    )
}

/// Standard `404px` drawer header with optional trailing controls placed before
/// the close icon button (e.g. pin toggle). Returns `true` when closed.
#[inline]
pub fn drawer_header_with(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    title: &str,
    trailing: impl FnOnce(&mut Ui<'_>),
) -> bool {
    let mut slot = Some(trailing);
    drawer_header_inner(ui, p, title, None, &mut |ui| {
        if let Some(f) = slot.take() {
            f(ui);
        }
    })
}

#[inline(never)]
fn drawer_header_inner(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    title: &str,
    leading: Option<&mut dyn FnMut(&mut Ui<'_>)>,
    trailing: &mut dyn FnMut(&mut Ui<'_>),
) -> bool {
    let mut closed = false;
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(8.0)
        .pb(10.0)
        .body(|ui| {
            ui.row().w(Sizing::FILL).items_center().gap(7.0).body(|ui| {
                if let Some(lead) = leading {
                    lead(ui);
                }
                let mut el = ui
                    .text(title)
                    .w(Sizing::FILL)
                    .text_size(FS_MODAL)
                    .font_semibold()
                    .text_color(p.text1)
                    .truncate();
                if text_display_cols(title) >= 14 {
                    el = el.tooltip(title);
                }
                drop(el);
            });
            ui.row().items_center().gap(4.0).body(|ui| {
                trailing(ui);
                if ghost_icon_btn(
                    ui,
                    p,
                    IconName::Close,
                    &crate::t_pub(MsgKey::BtnClose),
                    false,
                    false,
                ) {
                    closed = true;
                }
            });
        });
    ui.separator();
    closed
}

/// Tight zero-gap wrapper for KV rows inside a `sheet_card` so per-row `py(6.0)`
/// and separators do not stack with `sheet_card`'s outer `gap(10.0)`.
#[inline]
pub fn drawer_kv_group(ui: &mut Ui<'_>, body: impl FnOnce(&mut Ui<'_>)) {
    let mut slot = Some(body);
    drawer_kv_group_inner(ui, &mut |ui| {
        if let Some(f) = slot.take() {
            f(ui);
        }
    });
}

#[inline(never)]
fn drawer_kv_group_inner(ui: &mut Ui<'_>, body: &mut dyn FnMut(&mut Ui<'_>)) {
    place_container(ui.column().w_fill().gap(0.0), body);
}

/// Unified drawer key-value row:
/// - Left key (`FS_CTRL`, `text3`) stays strictly single-line (`Sizing::Fit` +
///   non-wrapping) so it never breaks into fragments like `任务路\n径`.
/// - Right value (`FS_CTRL`, `text1`, `tabular_nums`) takes remaining width,
///   right-aligns, truncates with `...`, and shows full text on hover tooltip.
pub fn drawer_kv_row(ui: &mut Ui<'_>, p: &CandyPalette, k: &str, v: &str) {
    ui.row()
        .w_fill()
        .items_center()
        .gap(12.0)
        .py(6.0)
        .body(|ui| {
            ui.text(k).text_size(FS_CTRL).text_color(p.text3).truncate();
            let mut val = ui
                .text(v)
                .w(Sizing::FILL)
                .text_align(Align::End)
                .text_size(FS_CTRL)
                .tabular_nums(true)
                .text_color(p.text1)
                .truncate();
            if text_display_cols(v) >= 12 {
                val = val.tooltip(v);
            }
            drop(val);
        });
}

/// Unified drawer key-value row whose value is a status pill tag.
pub fn drawer_kv_pill_row(ui: &mut Ui<'_>, p: &CandyPalette, k: &str, v: &str, tone: TagTone) {
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(12.0)
        .py(6.0)
        .body(|ui| {
            ui.text(k).text_size(FS_CTRL).text_color(p.text3).truncate();
            pill_tag(ui, p, v, tone);
        });
}

/// Unified docked validation error alert above a form drawer's footer separator.
pub fn drawer_error_dock(ui: &mut Ui<'_>, err: &str) {
    ui.column().w_fill().pt(4.0).pb(10.0).body(|ui| {
        ui.alert(err).danger();
    });
}

/// Native `cpui::Separator` inside an `L1` card.
pub fn row_divider(ui: &mut Ui<'_>, _p: &CandyPalette) {
    ui.row().w_fill().px(10.0).body(|ui| {
        ui.separator();
    });
}

/// Standard setting row inside an `L1` card.
/// Tooltips belong directly on the interactive right-hand control(s) rather
/// than the static left label so hover and keyboard-focus tips always anchor
/// tightly to the control being operated, with zero double tooltips.
///
/// Only the static left text column fades smoothly on `disabled`, while the
/// right-hand control(s) rely on `cpui`'s single native `.disabled(true)` dim
/// — preventing double-dimming (`0.44 * 0.44 = 19%`)!
#[inline]
pub fn setting_row(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    title: &str,
    subtitle: Option<&str>,
    disabled: bool,
    right: impl FnOnce(&mut Ui<'_>),
) {
    let mut slot = Some(right);
    setting_row_inner(ui, p, title, subtitle, disabled, 10.0, None, &mut |ui| {
        if let Some(f) = slot.take() {
            f(ui);
        }
    });
}

/// Standard setting row with a leading icon/graphic placed before the title column.
#[inline]
#[allow(dead_code)]
pub fn setting_row_leading(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    title: &str,
    subtitle: Option<&str>,
    disabled: bool,
    leading: impl FnOnce(&mut Ui<'_>),
    right: impl FnOnce(&mut Ui<'_>),
) {
    let mut lead_slot = Some(leading);
    let mut right_slot = Some(right);
    setting_row_inner(
        ui,
        p,
        title,
        subtitle,
        disabled,
        10.0,
        Some(&mut |ui| {
            if let Some(f) = lead_slot.take() {
                f(ui);
            }
        }),
        &mut |ui| {
            if let Some(f) = right_slot.take() {
                f(ui);
            }
        },
    );
}

/// Native `cpui::Switch`-backed setting row using `Switch::min_h(28.0)` for a
/// taller click target while keeping pixel-identical row height and visual
/// padding (`py(6.0)` without subtitle => `6 + 28 + 6 = 40px`, matching
/// `py(10.0) + 20px`; `py(10.0)` with subtitle where text height >= 35px).
pub fn setting_switch_row(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    title: &str,
    subtitle: Option<&str>,
    disabled: bool,
    value: &mut bool,
    tip: Option<&str>,
) -> bool {
    let py = if subtitle.is_some_and(|s| !s.is_empty()) {
        10.0
    } else {
        6.0
    };
    let mut changed = false;
    setting_row_inner(ui, p, title, subtitle, disabled, py, None, &mut |ui| {
        let mut sw = ui.switch(value, "").min_h(28.0);
        if let Some(t) = tip
            && !t.is_empty()
        {
            sw = sw.tooltip(t);
        }
        changed = sw.changed();
    });
    changed
}

/// Native `cpui::Switch`-backed setting row with a leading icon/graphic.
#[allow(clippy::too_many_arguments)]
pub fn setting_switch_row_leading(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    title: &str,
    subtitle: Option<&str>,
    disabled: bool,
    value: &mut bool,
    tip: Option<&str>,
    leading: impl FnOnce(&mut Ui<'_>),
) -> bool {
    let py = if subtitle.is_some_and(|s| !s.is_empty()) {
        10.0
    } else {
        6.0
    };
    let mut lead_slot = Some(leading);
    let mut changed = false;
    setting_row_inner(
        ui,
        p,
        title,
        subtitle,
        disabled,
        py,
        Some(&mut |ui| {
            if let Some(f) = lead_slot.take() {
                f(ui);
            }
        }),
        &mut |ui| {
            let mut sw = ui.switch(value, "").min_h(28.0);
            if let Some(t) = tip
                && !t.is_empty()
            {
                sw = sw.tooltip(t);
            }
            changed = sw.changed();
        },
    );
    changed
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn setting_row_inner(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    title: &str,
    subtitle: Option<&str>,
    disabled: bool,
    py: f32,
    leading: Option<&mut dyn FnMut(&mut Ui<'_>)>,
    right: &mut dyn FnMut(&mut Ui<'_>),
) {
    let reduced = ui.theme().motion == 0.0;
    let text_op = ui.animate_with(
        ("row_op", title),
        if disabled { 0.54 } else { 1.0 },
        decel(0.15, reduced),
    );
    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(12.0)
        .px(12.0)
        .py(py)
        .body(|ui| {
            ui.row()
                .w(Sizing::FILL)
                .items_center()
                .gap(9.0)
                .opacity(text_op)
                .body(|ui| {
                    if let Some(lead) = leading {
                        lead(ui);
                    }
                    ui.column().w(Sizing::FILL).gap(2.0).body(|ui| {
                        ui.text(title)
                            .text_size(FS_BODY)
                            .font_medium()
                            .text_color(p.text1);
                        if let Some(sub) = subtitle
                            && !sub.is_empty()
                        {
                            ui.text(sub)
                                .text_size(FS_SUB)
                                .text_color(p.text2)
                                .truncate();
                        }
                    });
                });
            let mut slot = ui.row().items_center();
            if disabled {
                slot = slot.disabled(true);
            }
            place_container(slot, right);
        });
}

/// Subtle `1px × 18px` vertical divider separating split-row navigation or
/// icon actions from an independent toggle switch.
pub fn vertical_row_divider(ui: &mut Ui<'_>, p: &CandyPalette) {
    ui.container(cpui::Style::default().w(1.0).h(18.0).bg(p.divider));
}

/// Compact tabular-numeral semantic pill designed for elevated `L3` surfaces
/// (update modal version badge, countdown remaining-time pill) with a crisp
/// 1px semantic border so it never blends into `#252A34` dark `L3`.
pub fn l3_semantic_pill(ui: &mut Ui<'_>, text: &str, bg: Color, border: Color, fg: Color) {
    ui.row()
        .px(9.0)
        .py(2.0)
        .rounded(99.0)
        .bg(bg)
        .border(1.0, border)
        .items_center()
        .body(|ui| {
            ui.text(text)
                .text_size(FS_SUB)
                .font_semibold()
                .tabular_nums(true)
                .text_color(fg);
        });
}

/// Native `cpui::Badge` mapped to CandyKit semantic tones.
/// `Neutral` uses a subtle translucent ink tint (`text1 @ 7.5% light / 10% dark`)
/// matching `cpui`'s colored badge tinting so pills stay clearly separated even
/// when their parent row transitions to `row_hover` or `row_active`.
pub fn pill_tag(ui: &mut Ui<'_>, p: &CandyPalette, text: &str, tone: TagTone) {
    match tone {
        TagTone::Neutral => {
            let mut th = ui.theme();
            th.muted = p.text1.alpha(if p.dark { 0.10 } else { 0.075 });
            th.foreground = p.text2;
            ui.with_theme_body(th, |ui| {
                ui.badge(text);
            });
        }
        TagTone::Primary => {
            ui.badge(text).primary();
        }
        TagTone::Success => {
            ui.badge(text).success();
        }
        TagTone::Warning => {
            ui.badge(text).warning();
        }
        TagTone::Error => {
            ui.badge(text).danger();
        }
    }
}

/// Native `cpui::Button`-backed toggle chip for preset chips, lock keys, and
/// weekdays. Uses `Outline` when inactive and `Secondary` scoped to Mineral
/// Cobalt `primary_container` when active so BOTH active and inactive states
/// keep full native Rest / Hover / Active (press-down) / Focus feedback
/// (whereas `cpui`'s `Toggle` still drops hover & press feedback once active).
#[allow(clippy::too_many_arguments)]
pub fn chip_button(
    ui: &mut Ui<'_>,
    _key: impl Hash,
    p: &CandyPalette,
    label: &str,
    active: bool,
    tip: Option<&str>,
    disabled: bool,
    _reduced_motion: bool,
) -> bool {
    if active {
        let mut th = ui.theme();
        th.secondary = p.primary_container;
        th.secondary_foreground = p.on_primary_container;
        let mut clicked = false;
        ui.with_theme_body(th, |ui| {
            let mut el = ui.button(label).small().disabled(disabled);
            if let Some(tip) = tip
                && !tip.is_empty()
            {
                el = el.tooltip(tip).focusable_when_disabled(true);
            }
            clicked = el.clicked();
        });
        clicked
    } else {
        let mut th = ui.theme();
        th.secondary = p.l2;
        th.secondary_foreground = p.text2;
        let mut clicked = false;
        ui.with_theme_body(th, |ui| {
            let mut el = ui.button(label).small().disabled(disabled);
            if let Some(tip) = tip
                && !tip.is_empty()
            {
                el = el.tooltip(tip).focusable_when_disabled(true);
            }
            clicked = el.clicked();
        });
        clicked
    }
}

/// Native `cpui::Button`-backed chip for weekday selection (`一..日`).
pub fn day_chip(
    ui: &mut Ui<'_>,
    key: impl Hash,
    p: &CandyPalette,
    label: &str,
    active: bool,
    reduced_motion: bool,
) -> bool {
    chip_button(ui, key, p, label, active, None, false, reduced_motion)
}

/// Smoothly expanding/collapsing `cpui::Alert` paused banner (`160ms` in /
/// `120ms` out), borrowing Winc's staged content reveal so clipped text never
/// flashes mid-expand or mid-collapse.
pub fn animated_paused_banner(
    ui: &mut Ui<'_>,
    key: impl Hash,
    _p: &CandyPalette,
    show: bool,
    text: &str,
    reduced_motion: bool,
) {
    let dur = if show { 0.16 } else { 0.12 };
    let t = ui.animate_with(
        ("paused_banner", key),
        if show { 1.0 } else { 0.0 },
        decel(dur, reduced_motion),
    );
    if t <= 0.01 {
        return;
    }
    let x = ((t - 0.55) / 0.45).clamp(0.0, 1.0);
    let reveal = x * x * (3.0 - 2.0 * x);
    let mut wrap = ui.column().w_fill().mb(10.0 * t).opacity(reveal);
    if t < 0.999 {
        wrap = wrap.h(36.0 * t).overflow_hidden();
    }
    wrap.body(|ui| {
        ui.alert(text);
    });
}

/// `32×32` icon badge using native `ui.icon(...)` with smooth `150ms` lit blend.
/// Uses `32×32` with a `16px` icon so the `8px` inset stays an exact whole
/// physical pixel at every Windows DPI scale (100/125/150/175/200%).
pub fn animated_icon_badge(
    ui: &mut Ui<'_>,
    key: impl Hash,
    p: &CandyPalette,
    icon: IconName,
    lit: bool,
    reduced_motion: bool,
) {
    let t = ui.animate_with(
        ("badge_lit", key),
        if lit { 1.0 } else { 0.0 },
        decel(0.15, reduced_motion),
    );
    // Unlit state uses `l0` + `1px outline` so the icon well stays clearly
    // separated from `row_hover` (`#EAF0F8` light / `#222731` dark) instead
    // of blending into it like borderless `l2`.
    let (bg, border, fg) = (
        p.l0.mix(p.primary, t),
        p.outline.mix(p.primary, t),
        p.text2.mix(p.on_primary, t),
    );
    ui.row()
        .w(32.0)
        .h(32.0)
        .rounded(R_CTRL)
        .bg(bg)
        .border(1.0, border)
        .items_center()
        .justify_center()
        .body(|ui| {
            ui.icon(icon).size(16.0).text_color(fg);
        });
}

/// Standard right-side `cpui::Sheet` shell (`canvas_theme` + `Side::Right` + `size` +
/// `inner_theme` + `ui.column().fill()`). Returns whether the sheet body was drawn.
#[inline]
pub fn right_drawer(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    id: &str,
    width: f32,
    body: impl FnOnce(&mut Ui<'_>),
) -> bool {
    let mut slot = Some(body);
    right_drawer_inner(ui, p, id, width, &mut |ui| {
        if let Some(f) = slot.take() {
            f(ui);
        }
    })
}

#[inline(never)]
fn right_drawer_inner(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    id: &str,
    width: f32,
    body: &mut dyn FnMut(&mut Ui<'_>),
) -> bool {
    let canvas_th = sheet_canvas_theme(ui, p);
    let inner_th = sheet_inner_theme(ui, p);
    let mut drawn = false;
    ui.with_theme_body(canvas_th, |ui| {
        drawn = ui.sheet(id).side(Side::Right).size(width).body(|ui| {
            ui.with_theme_body(inner_th, |ui| {
                ui.column().fill().body(|ui| body(ui));
            });
        });
    });
    drawn
}

/// Renders single-line truncated text that automatically attaches a hover
/// tooltip when its visual column width meets or exceeds `min_cols`.
pub fn truncated_text(
    ui: &mut Ui<'_>,
    text: &str,
    size: f32,
    color: Color,
    medium: bool,
    mono: bool,
    min_cols: usize,
) {
    let mut el = ui.text(text).text_size(size).text_color(color).truncate();
    if medium {
        el = el.font_medium();
    }
    if mono {
        el = el.mono();
    }
    if text_display_cols(text) >= min_cols {
        el = el.tooltip(text);
    }
    drop(el);
}

/// Standard `L1` empty-filter card with an icon and optional "Clear Filters" button.
/// Returns `true` if the user clicked the clear button.
pub fn empty_filter_card(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    icon: IconName,
    message: &str,
    show_clear: bool,
    clear_label: &str,
) -> bool {
    let mut cleared = false;
    l1_card(ui, p, |ui| {
        ui.empty(message).icon(icon).body(|ui| {
            if show_clear && ui.button(clear_label).small().clicked() {
                cleared = true;
            }
        });
    });
    cleared
}

/// Current local wall-clock time as minutes since midnight (`0..1440`).
pub fn local_now_minutes() -> i32 {
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    i32::from(now.wHour) * 60 + i32::from(now.wMinute)
}
