use super::*;

pub fn parse_cpui_time(s: &str) -> Option<Time> {
    let (h, m) = s.trim().split_once(':')?;
    let hh: u8 = h.parse().ok()?;
    let mm: u8 = m.parse().ok()?;
    Time::new(hh, mm)
}

/// Formats `cpui::Time` as `"HH:MM"`.
pub fn format_cpui_time(t: Time) -> String {
    format!("{:02}:{:02}", t.hour(), t.minute())
}

/// Native `cpui::TimeInput` (forced 24-hour via `candy_locale`) bound to `"HH:MM"`.
/// Uses native `Sizing::Fit` so `HH:MM` sits centered with equal left/right padding.
pub fn time_hhmm_input(
    ui: &mut Ui<'_>,
    value: &mut String,
    fallback: &str,
    tip: Option<&str>,
) -> bool {
    let mut t = parse_cpui_time(value).or_else(|| parse_cpui_time(fallback));
    let mut el = ui.time_input(&mut t).small();
    if let Some(tip) = tip {
        el = el.tooltip(tip);
    }
    let changed = el.changed();
    if changed && let Some(new_t) = t {
        *value = format_cpui_time(new_t);
        return true;
    }
    false
}

/// Digit-only bounded integer input built from native `cpui::TextInput` +
/// `−`/`+` native buttons. Blocks non-digit characters immediately while
/// typing, caps max digit length to `max`, allows intermediate partial typing
/// (e.g. typing `4` on the way to `45` when `min = 10`), and clamps/restores
/// cleanly on blur.
pub fn int_input(
    ui: &mut Ui<'_>,
    key: impl Hash + Copy,
    value: &mut i32,
    min: i32,
    max: i32,
    tip: Option<&str>,
) -> bool {
    int_input_gated(ui, key, value, min, max, tip, false)
}

/// Integer stepper that avoids double-disabled opacity (`0.44 * 0.44`) when
/// rendered inside an already-disabled `setting_row` slot.
pub fn int_input_gated(
    ui: &mut Ui<'_>,
    key: impl Hash + Copy,
    value: &mut i32,
    min: i32,
    max: i32,
    tip: Option<&str>,
    parent_disabled: bool,
) -> bool {
    let (lo, hi) = (min.min(max), min.max(max));
    let max_digits = hi.unsigned_abs().to_string().len().max(1);
    // Compact numeric width across all numeric fields: `56 + 4 + 28 + 4 + 28 = 120px`,
    // comfortably fitting 5 digits (`10080`) without stretching form rows.
    let width = 56.0;
    let state_key = ("int_input", key);
    let (mut buf, mut last_synced, mut was_focused) =
        ui.local(state_key, || (value.to_string(), *value, false));

    if !was_focused && (*value != last_synced || buf.parse::<i32>().ok() != Some(*value)) {
        buf = value.to_string();
        last_synced = *value;
    }

    let mut changed = false;
    let locale = ui.locale();
    let dec_lbl = locale.decrease;
    let inc_lbl = locale.increase;

    ui.row().items_center().gap(4.0).body(|ui| {
        let mut el = ui
            .text_input(&mut buf)
            .small()
            .w(width)
            .max_length(max_digits);
        if let Some(t) = tip
            && !t.is_empty()
        {
            el = el.tooltip(t);
        }
        let resp = el.response();
        let focused = resp.focused();

        if !parent_disabled && resp.changed() {
            buf.retain(|c| c.is_ascii_digit());
            if let Ok(n) = buf.parse::<i32>() {
                if n > hi {
                    buf = hi.to_string();
                    if *value != hi {
                        *value = hi;
                        last_synced = hi;
                        changed = true;
                    }
                } else if n >= lo && *value != n {
                    *value = n;
                    last_synced = n;
                    changed = true;
                }
            }
        }

        if !parent_disabled && focused {
            if ui.key_pressed(Key::Up) {
                let next = value.saturating_add(1).clamp(lo, hi);
                if next != *value {
                    *value = next;
                    changed = true;
                }
                buf = value.to_string();
                last_synced = *value;
            } else if ui.key_pressed(Key::Down) {
                let next = value.saturating_sub(1).clamp(lo, hi);
                if next != *value {
                    *value = next;
                    changed = true;
                }
                buf = value.to_string();
                last_synced = *value;
            }
        }

        if was_focused && !focused {
            if !parent_disabled && let Ok(n) = buf.parse::<i32>() {
                let clamped = n.clamp(lo, hi);
                if clamped != *value {
                    *value = clamped;
                    changed = true;
                }
            }
            buf = value.to_string();
            last_synced = *value;
        }
        was_focused = focused;

        let mut stepper_th = ui.theme();
        stepper_th.font_size_sm = 14.0;
        ui.with_theme_body(stepper_th, |ui| {
            let dec_btn = ui
                .button(dec_lbl)
                .outline()
                .small()
                .icon(IconName::Minus)
                .icon_only()
                .tooltip(dec_lbl)
                .disabled(!parent_disabled && *value <= lo)
                .response();
            if stepper_repeat(ui, ("int_dec", key), &dec_btn) && !parent_disabled {
                let next = value.saturating_sub(1).clamp(lo, hi);
                if next != *value {
                    *value = next;
                    changed = true;
                }
                buf = value.to_string();
                last_synced = *value;
            }
            let inc_btn = ui
                .button(inc_lbl)
                .outline()
                .small()
                .icon(IconName::Plus)
                .icon_only()
                .tooltip(inc_lbl)
                .disabled(!parent_disabled && *value >= hi)
                .response();
            if stepper_repeat(ui, ("int_inc", key), &inc_btn) && !parent_disabled {
                let next = value.saturating_add(1).clamp(lo, hi);
                if next != *value {
                    *value = next;
                    changed = true;
                }
                buf = value.to_string();
                last_synced = *value;
            }
        });
    });

    ui.local_mut(
        state_key,
        || (String::new(), 0i32, false),
        |slot| {
            *slot = (buf, last_synced, was_focused);
        },
    );
    changed
}

/// Hold-to-repeat helper matching `cpui::NumberInput`'s cadence (step on press,
/// repeat after 400ms every 80ms while pointer stays over the button, and still
/// accept keyboard activation clicks).
fn stepper_repeat(ui: &mut Ui<'_>, key: impl Hash + Copy, resp: &Response) -> bool {
    const REPEAT_AFTER: std::time::Duration = std::time::Duration::from_millis(400);
    const REPEAT_EVERY: std::time::Duration = std::time::Duration::from_millis(80);

    let now = std::time::Instant::now();
    let next: Option<std::time::Instant> = ui.local(key, || None);
    let (steps, next) = match (resp.pressed(), next) {
        (true, None) => (true, Some(now + REPEAT_AFTER)),
        (true, Some(at)) if resp.hovered() && now >= at => {
            let next_at = if at + REPEAT_EVERY > now {
                at + REPEAT_EVERY
            } else {
                now + REPEAT_EVERY
            };
            (true, Some(next_at))
        }
        (true, Some(_)) => (false, next),
        (false, _) => (resp.clicked() && next.is_none(), None),
    };
    if let Some(at) = next.filter(|_| resp.hovered()) {
        ui.request_repaint_after(at.saturating_duration_since(now));
    }
    ui.local_mut(key, || None, |slot| *slot = next);
    steps
}

/// Parses `"YYYY-MM-DD"` into `Option<cpui::Date>`.
pub fn parse_cpui_date(s: &str) -> Option<Date> {
    let mut parts = s.trim().split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u8 = parts.next()?.parse().ok()?;
    let d: u8 = parts.next()?.parse().ok()?;
    Date::new(y, m, d)
}

/// Formats `cpui::Date` as `"YYYY-MM-DD"`.
pub fn format_cpui_date(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
}

/// Single non-generic `cpui::Select<usize, &str>` wrapper so every dropdown
/// across pages shares one monomorphization (avoids per-value-type code bloat
/// and eliminates per-frame key `String` allocations).
#[inline(never)]
pub fn select_index(
    ui: &mut Ui<'_>,
    current: usize,
    labels: &[&str],
    width: Sizing,
    disabled: bool,
    tip: Option<&str>,
) -> Option<usize> {
    let mut idx = current.min(labels.len().saturating_sub(1));
    let opts: Vec<(usize, &str)> = labels.iter().copied().enumerate().collect();
    let mut el = ui.select(&mut idx, &opts).small().w(width);
    if disabled {
        el = el.disabled(true);
    }
    if let Some(t) = tip
        && !t.is_empty()
    {
        el = el.tooltip(t);
    }
    (el.changed() && idx != current).then_some(idx)
}

/// Native `cpui::DropdownMenu`-backed select supporting grouped separators and
/// action entries (used where `cpui::Select`'s flat list cannot express groups).
pub enum MenuChoice<V> {
    Option {
        value: V,
        label: String,
    },
    Sep,
    Action {
        value: V,
        label: String,
        danger: bool,
    },
}

#[allow(clippy::too_many_arguments)]
pub fn menu_select<V: PartialEq + Clone>(
    ui: &mut Ui<'_>,
    _p: &CandyPalette,
    current_label: &str,
    current_value: &V,
    choices: &[MenuChoice<V>],
    width: Sizing,
    disabled: bool,
    tip: Option<&str>,
) -> Option<V> {
    let th = ui.theme();
    let mut row = ui
        .row()
        .w(width)
        .h(th.control_height_sm)
        .px(10.0)
        .gap(8.0)
        .rounded(th.radius)
        .bg(th.surface)
        .border(1.0, th.border_strong)
        .items_center()
        .justify_between();
    if disabled {
        row = row.disabled(true).opacity(th.disabled_opacity);
    } else {
        row = row
            .hover(move |s| s.bg(th.muted))
            .active(move |s| s.bg(th.muted.mix(th.foreground, 0.06)));
    }
    let trigger = row.body_with_response(|ui| {
        ui.text(current_label)
            .text_size(FS_CTRL)
            .text_color(th.foreground)
            .w(Sizing::FILL)
            .truncate();
        ui.icon(IconName::ChevronDown)
            .size(12.0)
            .text_color(th.muted_foreground);
    });
    if let Some(t) = tip
        && !t.is_empty()
    {
        ui.tooltip_with(&trigger, t);
    }
    let mut picked: Option<V> = None;
    if !disabled {
        ui.dropdown_menu(&trigger)
            .side(Side::Bottom)
            .align(Align::End)
            .body(|ui| {
                for choice in choices {
                    match choice {
                        MenuChoice::Sep => ui.menu_separator(),
                        MenuChoice::Option { value, label } => {
                            let is_sel = value == current_value;
                            if ui.menu_item(label).checked(is_sel).clicked() {
                                picked = Some(value.clone());
                            }
                        }
                        MenuChoice::Action {
                            value,
                            label,
                            danger,
                        } => {
                            let mut item = ui.menu_item(label);
                            if *danger {
                                item = item.danger();
                            }
                            if item.clicked() {
                                picked = Some(value.clone());
                            }
                        }
                    }
                }
            });
    }
    picked
}

/// Scoped `cpui::Theme` for right-side `Sheet` drawer outer shell (`L0` canvas
/// contrasting inner `L1` cards + crisp subtle border). Clears outer sheet
/// shadow to avoid `cpui 0.4.x`'s `overflow_hidden` shadow-in-corner-tile
/// square artifact; `sheet_inner_theme` restores `p.shadow_l3` for inner popups.
pub fn sheet_canvas_theme(ui: &Ui<'_>, p: &CandyPalette) -> cpui::Theme {
    let mut t = ui.theme();
    t.surface = p.l0;
    t.shadow = Color::hex(0x000000).alpha(0.0);
    t.border = if p.dark {
        Color::hex(0xFFFFFF).alpha(0.08)
    } else {
        p.outline
    };
    t
}

/// Scoped `cpui::Theme` for `Segmented` controls so both light and dark modes
/// maintain clear separation between the recessed track (`#E2E8F1` light /
/// `#1B1F28` dark, legible on both `L0` and `L1` surfaces) and the elevated
/// active thumb (`#FFFFFF` light / `#30384A` dark) without muddy shadow.
fn segmented_theme(ui: &Ui<'_>, p: &CandyPalette) -> cpui::Theme {
    let mut t = ui.theme();
    if crate::theme::contrast::active() {
        return t;
    }
    if p.dark {
        t.muted = Color::hex(0x1B1F28);
        t.surface = Color::hex(0x30384A);
        t.shadow = Color::hex(0x000000).alpha(0.24);
    } else {
        t.muted = Color::hex(0xE2E8F1);
        t.surface = p.l3;
        t.shadow = Color::hex(0x0B0F19).alpha(0.08);
    }
    t
}

/// Single non-generic `cpui::Segmented<usize>` wrapper so all segmented
/// controls across pages share one monomorphization of `Segmented::children`,
/// `SegmentedUi::item`, and `SegmentedItem::show` plus the shared theme scope.
#[inline(never)]
pub fn segmented_index(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    selected: &mut usize,
    labels: &[&str],
) -> bool {
    let seg_th = segmented_theme(ui, p);
    let mut changed = false;
    ui.with_theme_body(seg_th, |ui| {
        changed = ui.segmented(selected).small().children(|g| {
            for (i, label) in labels.iter().enumerate() {
                g.item(i, *label);
            }
        });
    });
    changed
}

/// Thin typed adapter over [`segmented_index`] mapping any `Copy + PartialEq`
/// value to its positional index so `cpui::Segmented` is only monomorphized once.
#[inline]
pub fn segmented_choice<V: Copy + PartialEq>(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    value: &mut V,
    options: &[(V, &str)],
) -> bool {
    let mut idx = options
        .iter()
        .position(|(v, _)| *v == *value)
        .unwrap_or(usize::MAX);
    debug_assert!(
        options.len() <= 8,
        "segmented_choice supports up to 8 items"
    );
    let mut labels = [""; 8];
    let len = options.len().min(labels.len());
    for (dst, (_, lbl)) in labels[..len].iter_mut().zip(options[..len].iter()) {
        *dst = *lbl;
    }
    if segmented_index(ui, p, &mut idx, &labels[..len])
        && let Some((next, _)) = options.get(idx)
    {
        *value = *next;
        return true;
    }
    false
}

/// Restores the base interactive `surface` (`#1D212A` dark / `L3` light so
/// `surface < muted < secondary` keeps crisp Outline/Select hover progression),
/// `Outline` `border`, and `shadow_l3` inside a right-side `Sheet` body.
pub fn sheet_inner_theme(ui: &Ui<'_>, p: &CandyPalette) -> cpui::Theme {
    let mut t = ui.theme();
    t.surface = if p.dark && !crate::theme::contrast::active() {
        Color::hex(0x1D212A)
    } else {
        p.l3
    };
    t.border = p.outline;
    t.shadow = p.shadow_l3;
    t
}

/// Quiet native `cpui::Button::ghost()` compact icon button (`28×28` with a
/// `16px` icon via `font_size_sm = 14.0` so insets land on whole physical
/// pixels at 100/150/200% DPI).
/// - Normal: calm `text2` at rest (matching the topbar pin button), stepping
///   through `muted` -> `secondary` on hover/press.
/// - Danger (e.g. list delete): high-contrast semantic rose foreground with
///   matching rose `muted` (hover) and `secondary` (active) so pressing never
///   flashes back to neutral gray.
pub fn ghost_icon_btn(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    icon: IconName,
    tip: &str,
    danger: bool,
    disabled: bool,
) -> bool {
    let hc = crate::theme::contrast::active();
    let mut th = ui.theme();
    th.font_size_sm = 14.0;
    if danger && !disabled {
        if hc {
            th.foreground = p.error;
            th.muted = p.primary;
            th.secondary = p.primary;
        } else {
            let (danger_fg, danger_hover_bg, danger_active_bg) =
                crate::ui::tokens::danger_surface_colors(p);
            th.foreground = danger_fg;
            th.muted = danger_hover_bg;
            th.secondary = danger_active_bg;
        }
    } else if !disabled {
        th.foreground = if hc { p.text1 } else { p.text2 };
    }
    let mut clicked = false;
    ui.with_theme_body(th, |ui| {
        clicked = ui
            .button(tip)
            .ghost()
            .small()
            .w(28.0)
            .icon(icon)
            .icon_only()
            .tooltip(tip)
            .disabled(disabled)
            .focusable_when_disabled(true)
            .clicked();
    });
    clicked
}

/// Shared 28×28 pin toggle icon button (used in main window topbar and Monitor detail header).
/// Unpinned: Ghost with `text2`. Pinned: Secondary with soft cobalt wash + crisp `primary` `PinOff`.
pub fn pin_toggle_icon_btn(ui: &mut Ui<'_>, p: &CandyPalette, pinned: bool, tip: &str) -> bool {
    let hc = crate::theme::contrast::active();
    let mut pin_th = ui.theme();
    pin_th.font_size_sm = 14.0;
    if pinned {
        if hc {
            pin_th.secondary = p.primary;
            pin_th.secondary_foreground = p.on_primary;
        } else {
            pin_th.secondary = p.l0.mix(p.primary, if p.dark { 0.18 } else { 0.12 });
            pin_th.secondary_foreground = p.primary;
        }
    } else {
        pin_th.foreground = if hc { p.text1 } else { p.text2 };
        pin_th.muted = p.l2;
    }
    let mut clicked = false;
    ui.with_theme_body(pin_th, |ui| {
        let mut btn = ui.button(tip).small();
        btn = if pinned {
            btn.icon(IconName::PinOff)
        } else {
            btn.ghost().icon(IconName::Pin)
        };
        clicked = btn.icon_only().tooltip(tip).clicked();
    });
    clicked
}

/// Native Windows-11-style topbar window close button (`28×28`, `16px` `×`):
/// calm `text2` at rest beside the pin button, transitioning cleanly to solid
/// crimson (`#C42B37` / `#D13438`) + pure white `×` on hover and deeper crimson
/// (`#A3212C` / `#B52A2E`) on press — never muddy pink-on-black or flashing gray.
pub fn window_close_btn(ui: &mut Ui<'_>, p: &CandyPalette, tip: &str) -> bool {
    let hc = crate::theme::contrast::active();
    let (rest_fg, hover_bg, active_bg, active_fg) = if hc {
        (p.text1, p.primary, p.primary, p.on_primary)
    } else if p.dark {
        (
            p.text2,
            Color::hex(0xD13438),
            Color::hex(0xB52A2E),
            Color::hex(0xFFFFFF),
        )
    } else {
        (
            p.text2,
            Color::hex(0xC42B37),
            Color::hex(0xA3212C),
            Color::hex(0xFFFFFF),
        )
    };
    let mut was_hot = false;
    ui.local_mut("win_close_hot", || false, |h| was_hot = *h);

    let mut th = ui.theme();
    th.font_size_sm = 14.0;
    th.foreground = if was_hot { active_fg } else { rest_fg };
    th.muted = hover_bg;
    th.secondary = active_bg;

    let mut clicked = false;
    let mut is_hot = false;
    ui.with_theme_body(th, |ui| {
        let resp = ui
            .button(tip)
            .ghost()
            .small()
            .icon(IconName::Close)
            .icon_only()
            .tooltip(tip)
            .response();
        is_hot = resp.hovered();
        clicked = resp.clicked();
    });
    ui.local_mut("win_close_hot", || false, |h| *h = is_hot);
    clicked
}

/// Outlined native `cpui::Button::outline()` compact `28×28` icon button with
/// a `16px` icon (`font_size_sm = 14.0`) for crisp pixel-centered alignment.
pub fn outline_icon_btn(ui: &mut Ui<'_>, icon: IconName, tip: &str, disabled: bool) -> bool {
    let mut th = ui.theme();
    th.font_size_sm = 14.0;
    let mut clicked = false;
    ui.with_theme_body(th, |ui| {
        clicked = ui
            .button(tip)
            .outline()
            .small()
            .w(28.0)
            .icon(icon)
            .icon_only()
            .tooltip(tip)
            .disabled(disabled)
            .focusable_when_disabled(true)
            .clicked();
    });
    clicked
}

/// Native `cpui::Button::ghost().small()` tinted in Mineral Cobalt brand accent
/// so link-like actions stay clearly clickable at rest while keeping full
/// Rest / Hover / Active background states (unlike `ButtonVariant::Link`).
pub fn ghost_accent_btn(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    label: &str,
    icon_end: Option<IconName>,
) -> bool {
    let mut th = ui.theme();
    th.foreground = p.primary_variant;
    let mut clicked = false;
    ui.with_theme_body(th, |ui| {
        let mut btn = ui.button(label).ghost().small();
        if let Some(icon) = icon_end {
            btn = btn.icon_end(icon);
        }
        clicked = btn.clicked();
    });
    clicked
}

/// Visual slot options for [`render_app_icon`], allowing callers to reuse one
/// icon renderer across list rows (`26×26`), detail headers (`34×34`), and
/// filled vs. outlined fallback wells.
pub struct AppIconStyle {
    pub box_px: f32,
    pub glyph_px: f32,
    pub fallback: IconName,
    pub fallback_bg: cpui::Color,
    pub fallback_fg: cpui::Color,
    pub fallback_border: Option<cpui::Color>,
    pub fallback_radius: f32,
    pub fallback_icon_px: f32,
}

impl AppIconStyle {
    /// Standard `28×28` row icon with a filled rounded fallback slot (`16px`
    /// glyph/fallback so insets land on whole physical pixels at 100/150/200% DPI).
    pub fn filled(fallback: IconName, bg: cpui::Color, fg: cpui::Color) -> Self {
        Self {
            box_px: 28.0,
            glyph_px: 16.0,
            fallback,
            fallback_bg: bg,
            fallback_fg: fg,
            fallback_border: None,
            fallback_radius: 7.0,
            fallback_icon_px: 16.0,
        }
    }

    /// Outlined icon well (used by Context Menu lists, Custom Rules, and detail headers).
    pub fn outlined(p: &CandyPalette, fallback: IconName, box_px: f32, glyph_px: f32) -> Self {
        Self {
            box_px,
            glyph_px,
            fallback,
            fallback_bg: if p.dark { p.l2 } else { p.l1 },
            fallback_fg: p.text3,
            fallback_border: Some(p.outline),
            fallback_radius: 6.0,
            fallback_icon_px: if box_px >= 32.0 { 18.0 } else { 16.0 },
        }
    }
}

/// Renders an extracted app icon following DESIGN.md §4 (borderless `box_px` for
/// colorful icons, contrasting plate for monochrome glyphs, fallback icon slot).
pub fn render_app_icon(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    icon: Option<&cpui::Bitmap>,
    light_glyph: bool,
    dark_glyph: bool,
    style: AppIconStyle,
) {
    if let Some(bmp) = icon {
        let need_dark_badge = !p.dark && light_glyph;
        let need_light_badge = p.dark && dark_glyph;
        if need_dark_badge || need_light_badge {
            let bg = if need_dark_badge {
                cpui::Color::hex(0x232B3A)
            } else {
                cpui::Color::hex(0xE6ECF5)
            };
            ui.row()
                .w(style.box_px)
                .h(style.box_px)
                .items_center()
                .justify_center()
                .bg(bg)
                .rounded(6.0)
                .body(|ui| {
                    ui.image(bmp).size(style.glyph_px, style.glyph_px);
                });
        } else {
            ui.row()
                .w(style.box_px)
                .h(style.box_px)
                .items_center()
                .justify_center()
                .body(|ui| {
                    ui.image(bmp).size(style.box_px, style.box_px);
                });
        }
    } else {
        let mut slot = ui
            .row()
            .w(style.box_px)
            .h(style.box_px)
            .rounded(style.fallback_radius)
            .bg(style.fallback_bg)
            .items_center()
            .justify_center();
        if let Some(border) = style.fallback_border {
            slot = slot.border(1.0, border);
        }
        slot.body(|ui| {
            ui.icon(style.fallback)
                .size(style.fallback_icon_px)
                .text_color(style.fallback_fg);
        });
    }
}

/// Unified centered loading placeholder (`cpui::Spinner` + label) shared across
/// all async scan views (Startup & Services, Context Menu, Process Picker).
pub fn loading_state(ui: &mut Ui<'_>, p: &CandyPalette, label: &str) {
    ui.column()
        .w_fill()
        .py(36.0)
        .items_center()
        .gap(10.0)
        .body(|ui| {
            ui.spinner().size(20.0);
            ui.text(label).text_size(FS_CTRL).text_color(p.text2);
        });
}

/// Column budget for `render_mono_path_box` inside a `sheet_card` within a 404px
/// drawer (measured inner capacity is ~45 ASCII cols at `FS_SUB = 11.5px`; 44 leaves
/// 1 col margin across DPI scales so `cpui` never triggers a secondary soft-wrap).
pub const MONO_PATH_COLS_CARD: usize = 44;

/// Column budget for `render_mono_path_box` placed directly inside a 404px drawer
/// without a `sheet_card` wrapper (~49 ASCII cols capacity -> 48 cols).
pub const MONO_PATH_COLS_SHEET: usize = 48;

fn char_mono_cols(ch: char) -> usize {
    if ch.is_ascii() { 1 } else { 2 }
}

fn hard_wrap_mono(raw: &str, max_cols: usize) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    let mut line_cols = 0usize;
    for ch in raw.chars() {
        if ch == '\r' {
            continue;
        }
        if ch == '\n' {
            out.push('\n');
            line_cols = 0;
            continue;
        }
        let cw = char_mono_cols(ch);
        if line_cols > 0 && line_cols + cw > max_cols {
            out.push('\n');
            line_cols = 0;
        }
        out.push(ch);
        line_cols += cw;
    }
    out
}

/// Renders a multi-line monospace path/command box as a single selectable
/// `ui.text(...)` node.
///
/// Hard-wraps to `max_cols` (strictly within the drawer's measured inner pixel
/// capacity) so:
/// - `cpui`'s UAX #14 wrapper never splits `"C:\..."` after `:` onto a lonely line
///   or performs a secondary soft-wrap on `-` / spaces;
/// - every wrapped line fills the box width evenly with symmetrical padding;
/// - mouse drag-selection works seamlessly across lines inside a single text node.
///
/// NOTE: Do NOT add `.overflow_hidden()` on a height-less column in `cpui 0.4.x`:
/// `overflow_hidden` stops the column from growing along its main axis and shrinks
/// it down to its vertical padding.
pub fn render_mono_path_box(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    text: &str,
    max_cols: usize,
    radius: f32,
) {
    let wrapped = hard_wrap_mono(text, max_cols);
    ui.column()
        .w_fill()
        .bg(p.l2)
        .border(1.0, p.outline)
        .rounded(radius)
        .px(10.0)
        .py(8.0)
        .body(|ui| {
            ui.text(&wrapped)
                .w_fill()
                .mono()
                .text_size(FS_SUB)
                .text_color(p.text2)
                .selectable();
        });
}
