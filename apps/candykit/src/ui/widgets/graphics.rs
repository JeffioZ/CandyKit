use super::*;
use candykit_core::agent_usage::AgentProviderId;
use candykit_core::i18n::MsgKey;

/// Draws a unified monochrome vector brand mark for an AI quota provider.
///
/// Designed on a normalized `24 × 24` grid so all 7 marks share consistent
/// optical weight, stay razor-sharp at any DPI, and automatically adapt to
/// light/dark surfaces via `color`.
pub fn draw_provider_logo(ui: &mut Ui<'_>, id: AgentProviderId, size: f32, color: Color) {
    ui.canvas(size, size).paint(move |p| {
        let (w, h) = p.size();
        let s = w.min(h) / 24.0;
        let ox = (w - 24.0 * s) * 0.5;
        let oy = (h - 24.0 * s) * 0.5;
        let pt = |x: f32, y: f32| (ox + x * s, oy + y * s);

        match id {
            AgentProviderId::Antigravity => {
                // Sleek vaulted "A" delta arch rising to a crisp apex
                let mut arch = Path::new();
                let (x0, y0) = pt(4.2, 20.0);
                let (xa, ya) = pt(12.0, 3.2);
                let (x1, y1) = pt(19.8, 20.0);
                let (xi1, yi1) = pt(16.2, 20.0);
                let (xc, yc) = pt(12.0, 10.6);
                let (xi0, yi0) = pt(7.8, 20.0);
                let (clx, cly) = pt(8.6, 8.8);
                let (crx, cry) = pt(15.4, 8.8);
                let (ilx, ily) = pt(10.0, 14.5);
                let (irx, iry) = pt(14.0, 14.5);
                arch.move_to(x0, y0)
                    .quad_to(clx, cly, xa, ya)
                    .quad_to(crx, cry, x1, y1)
                    .line_to(xi1, yi1)
                    .quad_to(irx, iry, xc, yc)
                    .quad_to(ilx, ily, xi0, yi0)
                    .close();
                p.fill_path(&arch, FillRule::NonZero, color);
            }
            AgentProviderId::ClaudeCode => {
                // Iconic 10-ray Anthropic starburst
                let (cx, cy) = pt(12.0, 12.0);
                let spoke = StrokeStyle::new((1.85 * s).max(1.1))
                    .cap(LineCap::Round)
                    .join(LineJoin::Round);
                let mut rays = Path::new();
                for i in 0..10 {
                    let angle = (i as f32) * (std::f32::consts::TAU / 10.0) - 0.18;
                    let r_out = if i % 2 == 0 { 9.2 * s } else { 7.4 * s };
                    let r_in = 2.4 * s;
                    rays.move_to(cx + angle.cos() * r_in, cy + angle.sin() * r_in)
                        .line_to(cx + angle.cos() * r_out, cy + angle.sin() * r_out);
                }
                p.stroke_path(&rays, spoke, color);
                let r_core = 2.3 * s;
                p.rounded(
                    Rect::new(cx - r_core, cy - r_core, r_core * 2.0, r_core * 2.0),
                    r_core,
                    color,
                );
            }
            AgentProviderId::CodexCli => {
                // OpenAI 6-petal interwoven hexagonal knot
                let (cx, cy) = pt(12.0, 12.0);
                let stroke = StrokeStyle::new((1.55 * s).max(1.0))
                    .cap(LineCap::Round)
                    .join(LineJoin::Round);
                let r_in = 3.3 * s;
                let r_mid = 8.4 * s;
                let r_ctrl = 10.2 * s;
                let mut knot = Path::new();
                for i in 0..6 {
                    let a0 =
                        (i as f32) * (std::f32::consts::TAU / 6.0) - std::f32::consts::FRAC_PI_2;
                    let a1 = a0 + std::f32::consts::TAU / 6.0;
                    let a2 = a1 + std::f32::consts::TAU / 6.0;
                    let sx = cx + a0.cos() * r_in;
                    let sy = cy + a0.sin() * r_in;
                    let mx = cx + (a0 + 0.52).cos() * r_mid;
                    let my = cy + (a0 + 0.52).sin() * r_mid;
                    let c1x = cx + (a0 + 0.14).cos() * r_ctrl;
                    let c1y = cy + (a0 + 0.14).sin() * r_ctrl;
                    let c2x = cx + (a1 + 0.36).cos() * r_ctrl;
                    let c2y = cy + (a1 + 0.36).sin() * r_ctrl;
                    let ex = cx + a2.cos() * r_in;
                    let ey = cy + a2.sin() * r_in;
                    knot.move_to(sx, sy)
                        .quad_to(c1x, c1y, mx, my)
                        .quad_to(c2x, c2y, ex, ey);
                }
                p.stroke_path(&knot, stroke, color);
            }
            AgentProviderId::GitHubCopilot => {
                // Copilot visor helmet + dual eye slots
                let stroke = StrokeStyle::new((1.65 * s).max(1.0))
                    .cap(LineCap::Round)
                    .join(LineJoin::Round);
                let (vx, vy) = pt(4.0, 7.6);
                let mut visor = Path::new();
                visor.rounded_rect(Rect::new(vx, vy, 16.0 * s, 10.8 * s), 5.0 * s);
                p.stroke_path(&visor, stroke, color);

                // Top dome bridge
                let mut dome = Path::new();
                let (dx0, dy0) = pt(6.5, 7.6);
                let (dcx, dcy) = pt(12.0, 3.2);
                let (dx1, dy1) = pt(17.5, 7.6);
                dome.move_to(dx0, dy0).quad_to(dcx, dcy, dx1, dy1);
                p.stroke_path(&dome, stroke, color);

                // Side ear nubs
                let (elx, ely) = pt(2.2, 11.0);
                let (erx, ery) = pt(20.2, 11.0);
                p.rounded(Rect::new(elx, ely, 1.8 * s, 4.2 * s), 0.9 * s, color);
                p.rounded(Rect::new(erx, ery, 1.8 * s, 4.2 * s), 0.9 * s, color);

                // Dual vertical visor eyes
                let (e1x, e1y) = pt(8.1, 10.8);
                let (e2x, e2y) = pt(13.9, 10.8);
                p.rounded(Rect::new(e1x, e1y, 2.0 * s, 4.4 * s), 1.0 * s, color);
                p.rounded(Rect::new(e2x, e2y, 2.0 * s, 4.4 * s), 1.0 * s, color);
            }
            AgentProviderId::OpenRouter => {
                // Forking route arrows splitting left -> upper-right & lower-right
                let stroke = StrokeStyle::new((1.85 * s).max(1.1))
                    .cap(LineCap::Round)
                    .join(LineJoin::Round);
                let mut routes = Path::new();
                let (sx, sy) = pt(3.5, 12.0);
                let (fx, fy) = pt(9.0, 12.0);
                let (ucx, ucy) = pt(12.2, 6.8);
                let (ux, uy) = pt(19.5, 6.8);
                let (dcx, dcy) = pt(12.2, 17.2);
                let (dx, dy) = pt(19.5, 17.2);
                routes
                    .move_to(sx, sy)
                    .line_to(fx, fy)
                    .quad_to(ucx, ucy, ux, uy)
                    .move_to(fx, fy)
                    .quad_to(dcx, dcy, dx, dy);
                // Upper arrowhead
                let (ua1x, ua1y) = pt(16.8, 4.2);
                let (ua2x, ua2y) = pt(16.8, 9.4);
                routes
                    .move_to(ua1x, ua1y)
                    .line_to(ux, uy)
                    .line_to(ua2x, ua2y);
                // Lower arrowhead
                let (da1x, da1y) = pt(16.8, 14.6);
                let (da2x, da2y) = pt(16.8, 19.8);
                routes
                    .move_to(da1x, da1y)
                    .line_to(dx, dy)
                    .line_to(da2x, da2y);
                p.stroke_path(&routes, stroke, color);
            }
            AgentProviderId::DeepSeek => {
                // Minimalist DeepSeek whale silhouette with arched back & tail fluke
                let mut whale = Path::new();
                let (tx0, ty0) = pt(3.2, 10.6);
                let (tc1x, tc1y) = pt(5.0, 12.2);
                let (tmidx, tmidy) = pt(6.6, 13.6);
                let (bx0, by0) = pt(9.0, 7.2);
                let (bcx, bcy) = pt(15.2, 5.2);
                let (nx, ny) = pt(20.4, 11.4);
                let (ncx, ncy) = pt(21.2, 16.6);
                let (blx, bly) = pt(14.8, 17.8);
                let (blcx, blcy) = pt(9.4, 18.2);
                let (twx, twy) = pt(5.8, 15.6);
                let (tfx, tfy) = pt(3.0, 16.4);
                let (tfcx, tfcy) = pt(4.4, 13.8);
                whale
                    .move_to(tx0, ty0)
                    .quad_to(tc1x, tc1y, tmidx, tmidy)
                    .quad_to(bx0, by0, bcx, bcy)
                    .quad_to(19.6 * s + ox, 6.4 * s + oy, nx, ny)
                    .quad_to(ncx, ncy, blx, bly)
                    .quad_to(blcx, blcy, twx, twy)
                    .quad_to(4.2 * s + ox, 16.6 * s + oy, tfx, tfy)
                    .quad_to(tfcx, tfcy, tx0, ty0)
                    .close();
                // Cutout eye via EvenOdd fill rule
                let (ex, ey) = pt(16.0, 11.0);
                whale.rounded_rect(Rect::new(ex, ey, 2.0 * s, 2.0 * s), 1.0 * s);
                p.fill_path(&whale, FillRule::EvenOdd, color);
            }
            AgentProviderId::GeminiCli => {
                // Iconic 4-pointed concave Gemini sparkle
                let mut star = Path::new();
                let (tx, ty) = pt(12.0, 2.5);
                let (rx, ry) = pt(21.5, 12.0);
                let (bx, by) = pt(12.0, 21.5);
                let (lx, ly) = pt(2.5, 12.0);
                let (cx, cy) = pt(12.0, 12.0);
                star.move_to(tx, ty)
                    .quad_to(cx, cy, rx, ry)
                    .quad_to(cx, cy, bx, by)
                    .quad_to(cx, cy, lx, ly)
                    .quad_to(cx, cy, tx, ty)
                    .close();
                p.fill_path(&star, FillRule::NonZero, color);
            }
        }
    });
}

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
