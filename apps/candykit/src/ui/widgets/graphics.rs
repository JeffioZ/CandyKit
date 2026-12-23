use super::*;
use candykit_core::i18n::MsgKey;

pub fn draw_brand_logo(ui: &mut Ui<'_>, size: f32, dark_t: f32) {
    let t = dark_t.clamp(0.0, 1.0);
    ui.canvas(size, size).paint(move |p| {
        let (w, h) = p.size();
        let s: f32 = w.min(h) / 108.0;
        let small = size <= 24.0;

        let inset = if small { 2.0 } else { 3.0 } * s;
        let plate_rect = Rect::new(
            inset,
            inset,
            108.0 * s - inset * 2.0,
            108.0 * s - inset * 2.0,
        );
        let plate_r = 26.0 * s;

        // V3-B diagonal glaze: Sapphire (light) <-> Charcoal Night (dark)
        let bg_top = Color::hex(0x4585FF).mix(Color::hex(0x222836), t);
        let bg_mid = Color::hex(0x295EE0).mix(Color::hex(0x151922), t);
        let bg_bot = Color::hex(0x1C44BA).mix(Color::hex(0x0D1017), t);
        let bg_stops = [
            ColorStop::new(bg_top, 0.0),
            ColorStop::new(bg_mid, 0.53),
            ColorStop::new(bg_bot, 1.0),
        ];
        p.fill_gradient(plate_rect, plate_r, GradientShape::Linear(142.0), &bg_stops);

        // Subtle rim on dark plate so Charcoal Night separates cleanly on dark surfaces
        if t > 0.01 {
            let mut rim_path = Path::new();
            rim_path.rounded_rect(plate_rect, plate_r);
            let rim_color = Color::hex(0xFFFFFF).alpha(0.11 * t);
            let rim_w = (1.8f32 * s).max(1.0);
            p.stroke_path(&rim_path, StrokeStyle::new(rim_w), rim_color);
        }

        let sw = if small { 9.8 } else { 8.2 } * s;
        let (x0, x1, r) = if small {
            (24.0 * s, 84.0 * s, 13.0 * s)
        } else {
            (29.0 * s, 79.0 * s, 12.0 * s)
        };
        let (cx, cs, cr) = if small {
            (42.5 * s, 23.0 * s, 5.5 * s)
        } else {
            (43.5 * s, 21.0 * s, 6.0 * s)
        };
        let (dx, dy, dr) = if small {
            (78.5 * s, 29.5 * s, 6.8 * s)
        } else {
            (74.5 * s, 33.5 * s, 5.4 * s)
        };

        let build_frame = |off_y: f32| {
            let mut frame = Path::new();
            frame
                .move_to(x1, 49.0 * s + off_y)
                .line_to(x1, x1 - r + off_y)
                .quad_to(x1, x1 + off_y, x1 - r, x1 + off_y)
                .line_to(x0 + r, x1 + off_y)
                .quad_to(x0, x1 + off_y, x0, x1 - r + off_y)
                .line_to(x0, x0 + r + off_y)
                .quad_to(x0, x0 + off_y, x0 + r, x0 + off_y)
                .line_to(59.0 * s, x0 + off_y);
            frame
        };

        // S1 clean downward drop shadow on >= 25px (omitted at <= 24px for razor-sharp small icons)
        if !small {
            let sh_base = Color::hex(0x102A7A).mix(Color::hex(0x02050D), t);
            for (off_y, extra_sw, op_l, op_d) in [
                (2.6 * s, 1.4 * s, 0.10, 0.16),
                (1.3 * s, 0.4 * s, 0.12, 0.20),
            ] {
                let sh_col = sh_base.alpha(op_l + (op_d - op_l) * t);
                let sh_frame = build_frame(off_y);
                p.stroke_path(
                    &sh_frame,
                    StrokeStyle::new(sw + extra_sw)
                        .cap(LineCap::Round)
                        .join(LineJoin::Round),
                    sh_col,
                );
                let mut sh_core = Path::new();
                sh_core.rounded_rect(Rect::new(cx, cx + off_y, cs, cs), cr);
                p.fill_path(&sh_core, FillRule::NonZero, sh_col);
                let mut sh_dot = Path::new();
                sh_dot.rounded_rect(Rect::new(dx - dr, dy - dr + off_y, dr * 2.0, dr * 2.0), dr);
                p.fill_path(&sh_dot, FillRule::NonZero, sh_col);
            }
        }

        // Frost-white open rounded-square frame
        let frame = build_frame(0.0);
        p.stroke_path(
            &frame,
            StrokeStyle::new(sw)
                .cap(LineCap::Round)
                .join(LineJoin::Round),
            Color::hex(0xF6FAFF),
        );

        // Ice-glass rounded-square core
        let core_stops = [
            ColorStop::new(Color::hex(0xFFFFFF), 0.0),
            ColorStop::new(Color::hex(0xE4F3FF), 0.55),
            ColorStop::new(Color::hex(0xA4CFFF), 1.0),
        ];
        p.fill_gradient(
            Rect::new(cx, cx, cs, cs),
            cr,
            GradientShape::Linear(140.0),
            &core_stops,
        );

        // Ice-blue top-right dot
        let dot_stops = [
            ColorStop::new(Color::hex(0xF7FCFF), 0.0),
            ColorStop::new(Color::hex(0xB8E0FF), 1.0),
        ];
        p.fill_gradient(
            Rect::new(dx - dr, dy - dr, dr * 2.0, dr * 2.0),
            dr,
            GradientShape::Linear(140.0),
            &dot_stops,
        );
    });
}

/// Builds monotonic 24-hour solar gradient stops with a continuous sunlit
/// daytime plateau and crisp twilight transitions centered directly on
/// `rise_frac` and `set_frac` (handles both standard and inverted schedules
/// without complementary blue-to-yellow RGB mud).
fn solar_gradient_stops(pal: CandyPalette, rise_frac: f32, set_frac: f32) -> [ColorStop; 9] {
    let day_edge = pal.solar_day.mix(pal.solar_dawn, 0.22);
    let (lo, hi, outer, inner_edge, inner_peak) = if rise_frac <= set_frac {
        (
            rise_frac,
            set_frac,
            pal.solar_night,
            day_edge,
            pal.solar_day,
        )
    } else {
        (
            set_frac,
            rise_frac,
            day_edge,
            pal.solar_night,
            pal.solar_night,
        )
    };
    let lo = lo.clamp(0.01, 0.95);
    let hi = hi.clamp((lo + 0.04).min(0.99), 0.99);
    let span = hi - lo;
    // Wide enough (~14 entries of cpui-render's 256-bin gradient LUT) to avoid
    // visible vertical stair-stepping while keeping transitions anchored on lo/hi.
    let trans = (span * 0.22).min(0.055);
    let mid = (lo + hi) * 0.5;
    let out_l = (lo - trans).clamp(0.0, lo);
    let in_l = (lo + trans * 1.35).min(mid);
    let in_r = (hi - trans * 1.35).max(mid);
    let out_r = (hi + trans).clamp(hi, 1.0);
    [
        ColorStop::new(outer, 0.0),
        ColorStop::new(outer, out_l),
        ColorStop::new(pal.solar_dawn, lo),
        ColorStop::new(inner_edge, in_l),
        ColorStop::new(inner_peak, mid),
        ColorStop::new(inner_edge, in_r),
        ColorStop::new(pal.solar_dawn, hi),
        ColorStop::new(outer, out_r),
        ColorStop::new(outer, 1.0),
    ]
}

/// Draws the 24-hour read-only solar timeline with precision ticks and a
/// smoothly gliding vertical needle (`320ms Decelerate`, Spec §4.2).
#[allow(clippy::too_many_arguments)]
pub fn draw_solar_timeline(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    sunrise_min: i32,
    sunset_min: i32,
    now_min: i32,
    sunrise_lbl: String,
    sunset_lbl: String,
    tip: &str,
    reduced_motion: bool,
) {
    let pal = *p;
    let rise_target = (sunrise_min.clamp(0, 1440) as f32) / 1440.0;
    let set_target = (sunset_min.clamp(0, 1440) as f32) / 1440.0;
    let now_target = (now_min.clamp(0, 1440) as f32) / 1440.0;

    let motion = decel(0.32, reduced_motion);
    let rise_frac = ui.animate_with("solar_rise_frac", rise_target, motion);
    let set_frac = ui.animate_with("solar_set_frac", set_target, motion);
    let now_frac = ui.animate_with("solar_now_frac", now_target, motion);
    let now_hhmm = format!(
        "{:02}:{:02}",
        (now_min / 60).clamp(0, 23),
        (now_min % 60).clamp(0, 59)
    );
    let now_text = crate::t_args(MsgKey::ThemeSolarNow, &[&now_hhmm]);

    let resp = ui.canvas(Sizing::FILL, 64.0).paint(move |painter| {
        let (w, _h) = painter.size();
        let bar_y = 26.0;
        let bar_h = 8.0;
        let bar_rect = Rect::new(0.0, bar_y, w, bar_h);

        let stops = solar_gradient_stops(pal, rise_frac, set_frac);
        painter.fill_gradient(bar_rect, 4.0, GradientShape::Linear(90.0), &stops);

        let nx = (now_frac * w).clamp(4.0, (w - 4.0).max(4.0));
        painter.rounded(Rect::new(nx - 3.25, bar_y - 5.0, 6.5, 18.0), 3.25, pal.l1);
        painter.rounded(
            Rect::new(nx - 1.25, bar_y - 4.0, 2.5, 16.0),
            1.25,
            pal.primary,
        );

        let tag_font = Font::ui(10.5).weight(FontWeight::SEMIBOLD).tabular_nums();
        let tw = painter.measure(tag_font, &now_text) + 14.0;
        let tx = (nx - tw * 0.5).clamp(0.0, (w - tw).max(0.0));
        painter.rounded(Rect::new(tx, 0.0, tw, 18.0), 9.0, pal.primary);
        painter.text(tag_font, (tx + 7.0, 1.5), &now_text, pal.on_primary);

        let tick_y = bar_y + bar_h + 6.0;
        for i in 0..=12 {
            let x = (i as f32 / 12.0) * (w - 2.0) + 1.0;
            let major = i % 3 == 0;
            let th = if major { 7.0 } else { 4.0 };
            let color = if major { pal.text3 } else { pal.outline };
            painter.rect(Rect::new(x, tick_y, 1.0, th), color);
        }

        let lbl_font = Font::ui(10.5).tabular_nums();
        let lbl_y = tick_y + 10.0;
        let rise_pos = rise_frac.clamp(0.16, 0.39);
        let set_pos = set_frac.clamp(0.61, 0.84);
        let labels = [
            ("00:00".to_string(), 0.0f32, false),
            (sunrise_lbl.clone(), rise_pos, true),
            ("12:00".to_string(), 0.50, false),
            (sunset_lbl.clone(), set_pos, true),
            ("24:00".to_string(), 1.0, false),
        ];
        for (idx, (text, frac, emphasize)) in labels.iter().enumerate() {
            let lw = painter.measure(lbl_font, text);
            let x = match idx {
                0 => 0.0,
                4 => (w - lw).max(0.0),
                _ => (w * frac - lw * 0.5).clamp(0.0, (w - lw).max(0.0)),
            };
            let color = if *emphasize { pal.text2 } else { pal.text3 };
            painter.text(lbl_font, (x, lbl_y), text, color);
        }
    });
    if !tip.is_empty() {
        ui.tooltip_with(&resp, tip);
    }
}

/// Compact 24-hour solar progress micro-bar (`10px` height) for the Home
/// Day/Night Bento card, sharing the exact Mineral Cobalt solar gradient and
/// smoothly animated vertical needle with `draw_solar_timeline`.
pub fn draw_solar_micro_bar(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    sunrise_min: i32,
    sunset_min: i32,
    now_min: i32,
    reduced_motion: bool,
) {
    let pal = *p;
    let rise_target = (sunrise_min.clamp(0, 1440) as f32) / 1440.0;
    let set_target = (sunset_min.clamp(0, 1440) as f32) / 1440.0;
    let now_target = (now_min.clamp(0, 1440) as f32) / 1440.0;

    let motion = decel(0.32, reduced_motion);
    let rise_frac = ui.animate_with("home_solar_rise", rise_target, motion);
    let set_frac = ui.animate_with("home_solar_set", set_target, motion);
    let now_frac = ui.animate_with("home_solar_now", now_target, motion);

    ui.canvas(Sizing::FILL, 10.0).paint(move |painter| {
        let (w, _h) = painter.size();
        let bar_y = 2.0;
        let bar_h = 6.0;
        let bar_rect = Rect::new(0.0, bar_y, w, bar_h);

        let stops = solar_gradient_stops(pal, rise_frac, set_frac);
        painter.fill_gradient(bar_rect, 3.0, GradientShape::Linear(90.0), &stops);

        let nx = (now_frac * w).clamp(3.0, (w - 3.0).max(3.0));
        painter.rounded(Rect::new(nx - 2.75, 0.0, 5.5, 10.0), 2.75, pal.l1);
        painter.rounded(Rect::new(nx - 1.25, 0.5, 2.5, 9.0), 1.25, pal.primary);
    });
}
