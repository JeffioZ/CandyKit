use super::lock_hud::*;
use super::*;

const KH_TIMER: usize = 3;
static KH_WINDOW: AtomicIsize = AtomicIsize::new(0);

struct KeyHudState {
    surface: Option<Surface>,
    monitor: isize,
    card_height: i32,
    shown: Option<std::time::Instant>,
    hold_ms: u128,
    alpha: u8,
    initial_alpha: u8,
    anim: HudAnimKind,
    slide_px: i32,
    skip_enter_motion: bool,
    animated: bool,
    position: (i32, i32),
    last_rendered: Option<((i32, i32), u8, i32)>,
}

static KEY_HUD: Mutex<Option<KeyHudState>> = Mutex::new(None);

fn key_hud_state() -> std::sync::MutexGuard<'static, Option<KeyHudState>> {
    crate::runtime::lock(&KEY_HUD)
}

pub(super) fn active_key_hud_card_height_on(monitor: isize) -> Option<i32> {
    let guard = key_hud_state();
    let st = guard.as_ref()?;
    if st.surface.is_some() && st.alpha > 0 && st.monitor == monitor {
        Some(st.card_height)
    } else {
        None
    }
}

pub fn key_hud_create() {
    unsafe {
        let instance = GetModuleHandleW(None).expect("module handle");
        let class_name = windows::core::w!("CandyKitKeyHud");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(key_hud_wnd_proc),
            hInstance: instance.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        let atom = RegisterClassW(&wc);
        if atom == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            panic!("RegisterClassW key hud failed");
        }
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(
                WS_EX_LAYERED.0
                    | WS_EX_TRANSPARENT.0
                    | WS_EX_NOACTIVATE.0
                    | WS_EX_TOPMOST.0
                    | WS_EX_TOOLWINDOW.0,
            ),
            class_name,
            windows::core::w!("CandyKitKeyHud"),
            WINDOW_STYLE(WS_POPUP.0),
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .expect("key hud window");
        KH_WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
    }
}

pub fn hide_key_hud() {
    unsafe {
        let hwnd = HWND(KH_WINDOW.load(Ordering::SeqCst) as *mut _);
        if !hwnd.is_invalid() {
            let _ = KillTimer(Some(hwnd), KH_TIMER);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
    if let Some(st) = key_hud_state().as_mut() {
        st.surface = None;
        st.card_height = 0;
        st.shown = None;
        st.alpha = 0;
        st.skip_enter_motion = false;
        st.last_rendered = None;
    }
}

fn animate_key_hud(hwnd: HWND) {
    let (elapsed, hold_ms, animated, anim, slide_px, skip_enter_motion, initial_alpha) = {
        let guard = key_hud_state();
        let Some(st) = guard.as_ref() else {
            return;
        };
        (
            st.shown
                .map(|t| t.elapsed().as_millis())
                .unwrap_or(u128::MAX),
            st.hold_ms,
            st.animated,
            st.anim,
            st.slide_px,
            st.skip_enter_motion,
            st.initial_alpha,
        )
    };
    if elapsed >= hud_total_ms(anim, hold_ms) {
        hide_key_hud();
        return;
    }
    let (dy, scale, alpha) = hud_frame_transform(
        anim,
        elapsed,
        hold_ms,
        initial_alpha,
        slide_px,
        skip_enter_motion,
        animated,
    );
    let (mut position, prev_rendered) = {
        let mut guard = key_hud_state();
        let Some(st) = guard.as_mut() else {
            return;
        };
        st.alpha = alpha;
        (st.position, st.last_rendered)
    };
    position.1 += dy;
    let scale_key = (scale * 1000.0).round() as i32;
    if prev_rendered != Some((position, alpha, scale_key)) {
        let ok = key_hud_state()
            .as_ref()
            .and_then(|s| s.surface.as_ref())
            .map(|surface| unsafe { surface.present_scaled(hwnd, position, alpha, scale) })
            .unwrap_or(false);
        if !ok {
            hide_key_hud();
            return;
        }
        if let Some(st) = key_hud_state().as_mut() {
            st.last_rendered = Some((position, alpha, scale_key));
        }
    }
    unsafe {
        if SetTimer(
            Some(hwnd),
            KH_TIMER,
            hud_next_delay_ms(anim, elapsed, hold_ms, animated),
            None,
        ) == 0
        {
            hide_key_hud();
        }
    }
}

unsafe extern "system" fn key_hud_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    crate::guarded_proc("key-hud", hwnd, msg, wparam, lparam, move || unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(3),
            WM_TIMER if wparam.0 == KH_TIMER => {
                animate_key_hud(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                *key_hud_state() = None;
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    })
}

struct MeasuredKeyRow {
    chips: Vec<(Option<crate::paint::TextMask>, bool, i32)>,
    plus_mask: Option<crate::paint::TextMask>,
    count_mask: Option<crate::paint::TextMask>,
    count_ref: Option<(i32, i32, i32, i32)>,
    count_w: i32,
    row_w: i32,
}

#[allow(clippy::too_many_arguments)]
fn fill_sdf_rect(
    slice: &mut [u8],
    sw: i32,
    sh: i32,
    cx: f64,
    cy: f64,
    hw: f64,
    hh: f64,
    r: f64,
    border_w: f64,
    fill_bgr: u32,
    rim_bgr: u32,
    shadow_strength: f64,
    shadow_dy: f64,
    scale_f: f64,
) {
    let (fb, fg, fr) = unpack_bgr(fill_bgr);
    let (bb, bg_, br_) = unpack_bgr(rim_bgr);
    let (sb, sg, sr) = unpack_bgr(0x0019_0F0B);
    let sigma = 4.6 * scale_f;
    let inv_2s2 = 1.0 / (2.0 * sigma * sigma);
    let pad = (sigma * 3.0 + shadow_dy.abs() + 2.0).ceil() as i32;

    let x0 = ((cx - hw).floor() as i32 - pad).max(0);
    let x1 = ((cx + hw).ceil() as i32 + pad).min(sw - 1);
    let y0 = ((cy - hh).floor() as i32 - pad).max(0);
    let y1 = ((cy + hh).ceil() as i32 + pad).min(sh - 1);

    for y in y0..=y1 {
        let py = y as f64 + 0.5;
        for x in x0..=x1 {
            let px = x as f64 + 0.5;
            let d = rounded_rect_sdf(px, py, cx, cy, hw, hh, r);
            let cov = (0.5 - d).clamp(0.0, 1.0);
            let inner = (0.5 - d - border_w).clamp(0.0, 1.0);
            let rim = cov - inner;

            let sh_a = if cov >= 1.0 || shadow_strength <= 0.001 {
                0.0
            } else {
                let sd = rounded_rect_sdf(px, py, cx, cy + shadow_dy, hw, hh, r).max(0.0);
                shadow_strength * (-sd * sd * inv_2s2).exp() * (1.0 - cov)
            };

            let src_a = (cov + sh_a).clamp(0.0, 1.0);
            if src_a <= 0.001 {
                continue;
            }
            let src_b = fb * inner + bb * rim + sb * sh_a;
            let src_g = fg * inner + bg_ * rim + sg * sh_a;
            let src_r = fr * inner + br_ * rim + sr * sh_a;

            let idx = ((y * sw + x) * 4) as usize;
            let dst_a = slice[idx + 3] as f64 / 255.0;
            let out_a = src_a + dst_a * (1.0 - src_a);
            if out_a <= 0.001 {
                continue;
            }
            let out_b = src_b + (slice[idx] as f64) * (1.0 - src_a);
            let out_g = src_g + (slice[idx + 1] as f64) * (1.0 - src_a);
            let out_r = src_r + (slice[idx + 2] as f64) * (1.0 - src_a);
            let out_a_u8 = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
            slice[idx] = (out_b.round().clamp(0.0, 255.0) as u8).min(out_a_u8);
            slice[idx + 1] = (out_g.round().clamp(0.0, 255.0) as u8).min(out_a_u8);
            slice[idx + 2] = (out_r.round().clamp(0.0, 255.0) as u8).min(out_a_u8);
            slice[idx + 3] = out_a_u8;
        }
    }
}

fn render_key_hud_surface(
    dpi: u32,
    dark: bool,
    entries: &[crate::key_hud::KeyEntry],
    cfg: &candykit_core::schema::AppConfig,
) -> Option<(Surface, i32)> {
    if entries.is_empty() {
        return None;
    }
    let eff_dpi = (dpi * crate::dpi::text_percent() + 50) / 100;
    let size_mult = hud_size_scale(cfg.hud.size.as_str());
    let scale_f = (eff_dpi as f64 / 96.0) * size_mult;
    let scale = |v: i32| -> i32 { (v as f64 * scale_f).round() as i32 };
    let p = crate::theme::palette();
    let hc = crate::theme::contrast::active();
    let style = cfg.hud.style.as_str();
    let is_capsule = style == candykit_core::key_hud::STYLE_CAPSULE;
    let is_mech = style == candykit_core::key_hud::STYLE_MECHANICAL;
    let is_elev = style == candykit_core::key_hud::STYLE_ELEVATED;
    let is_flat = style == candykit_core::key_hud::STYLE_FLAT;

    let face = system_ui_face();
    let key_fs = (12.0 * scale_f) as f32;
    let plus_fs = (11.0 * scale_f) as f32;
    let count_fs = (10.5 * scale_f) as f32;

    let chip_h = scale(if is_capsule { 24 } else { 28 });
    let chip_px = scale(9);
    let row_pad_x = if is_capsule { scale(10) } else { 0 };
    let row_pad_y = if is_capsule { scale(6) } else { 0 };
    let row_h = chip_h + row_pad_y * 2;
    let gap_chip = scale(5);
    let gap_row = scale(8);
    let pad = scale(18);

    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }

        let mut rows = Vec::with_capacity(entries.len());
        let mut max_row_w = scale(64);
        for entry in entries {
            let plus_mask = crate::paint::rasterize_aa_text(dc, &face, plus_fs, 500, "+");
            let plus_w = plus_mask.as_ref().map_or(scale(8), |m| m.w);
            let mut chips = Vec::with_capacity(entry.chips.len());
            let is_single_capsule = is_capsule && entry.chips.len() == 1 && entry.count <= 1;
            let mut w = if is_single_capsule {
                scale(24)
            } else {
                row_pad_x * 2
            };
            for (idx, chip) in entry.chips.iter().enumerate() {
                if idx > 0 {
                    w += gap_chip + plus_w + gap_chip;
                }
                let mask = crate::paint::rasterize_aa_text(dc, &face, key_fs, 600, &chip.label);
                let tw = mask.as_ref().map_or(scale(14), |m| m.w);
                let cw = if is_single_capsule {
                    tw.max(scale(14))
                } else {
                    (tw + chip_px * 2).max(scale(26))
                };
                w += cw;
                chips.push((mask, chip.is_mod, cw));
            }
            if is_single_capsule {
                w = w.max(scale(38));
            }
            let (count_mask, count_ref, count_w) = if entry.count > 1 {
                let text = format!("×{}", entry.count);
                let m = crate::paint::rasterize_aa_text(dc, &face, count_fs, 600, &text);
                // Lock badge width & text layout origin per digit count (using widest
                // "8" template) so repeated presses like ×2..×9 keep identical badge
                // width, card position, and rock-steady glyph baseline/x-offset.
                let digits = entry.count.to_string().len();
                let ref_text = format!("×{}", "8".repeat(digits));
                let ref_m = crate::paint::rasterize_aa_text(dc, &face, count_fs, 600, &ref_text);
                let ref_w = ref_m.as_ref().map_or(scale(18), |rm| rm.w);
                let cw = m.as_ref().map_or(scale(18), |mm| mm.w).max(ref_w) + scale(12);
                let cref = ref_m.map(|rm| (rm.w, rm.h, rm.origin_x, rm.origin_y));
                w += gap_chip + cw;
                (m, cref, cw)
            } else {
                (None, None, 0)
            };
            max_row_w = max_row_w.max(w);
            rows.push(MeasuredKeyRow {
                chips,
                plus_mask,
                count_mask,
                count_ref,
                count_w,
                row_w: w,
            });
        }

        let content_h = (rows.len() as i32) * row_h + ((rows.len() as i32) - 1).max(0) * gap_row;
        let (sw, sh) = (max_row_w + pad * 2, content_h + pad * 2);

        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: 40,
                biWidth: sw,
                biHeight: -sh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) => b,
            Err(_) => {
                let _ = DeleteDC(dc);
                return None;
            }
        };
        if bitmap.is_invalid() || bits.is_null() {
            if !bitmap.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
            }
            let _ = DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, HGDIOBJ(bitmap.0));
        let slice = std::slice::from_raw_parts_mut(bits as *mut u8, (sw * sh * 4) as usize);
        slice.fill(0);

        let rim_color = if hc {
            p.border
        } else if is_flat {
            crate::ui::tokens::rgb_to_bgr(if dark { 0x424B5F } else { 0xB2BFD4 })
        } else if dark {
            crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_RIM_DARK_RGB)
        } else {
            p.border
        };
        let capsule_key_bg = if hc {
            p.hover_surface
        } else if dark {
            crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_CAPSULE_KEY_DARK_RGB)
        } else {
            p.hover_surface
        };
        let (mod_bg, mod_fg, mod_rim) = if cfg.hud.key_cast.mod_accent {
            if hc {
                (p.accent, p.danger_text, p.accent)
            } else if is_elev {
                let prim = crate::ui::tokens::rgb_to_bgr(if dark { 0x6FA0FF } else { 0x2658D6 });
                let on_p = crate::ui::tokens::rgb_to_bgr(if dark { 0x0B152E } else { 0xFFFFFF });
                (prim, on_p, prim)
            } else if dark {
                let bg = crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_BG_DARK_RGB);
                let fg = crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_FG_DARK_RGB);
                let rim = if is_flat {
                    crate::ui::tokens::rgb_to_bgr(0x6FA0FF)
                } else {
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_RIM_DARK_RGB)
                };
                (bg, fg, rim)
            } else {
                let bg = crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_BG_LIGHT_RGB);
                let fg = crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_FG_LIGHT_RGB);
                let rim = if is_flat {
                    crate::ui::tokens::rgb_to_bgr(0x2658D6)
                } else {
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_RIM_LIGHT_RGB)
                };
                (bg, fg, rim)
            }
        } else {
            (
                if is_capsule {
                    capsule_key_bg
                } else {
                    p.elevated
                },
                p.text,
                rim_color,
            )
        };
        let key_bg = if is_capsule {
            capsule_key_bg
        } else {
            p.elevated
        };
        let shadow_str = if hc || is_flat {
            0.0
        } else if dark {
            0.24
        } else {
            0.12
        };
        let shadow_dy = if is_elev {
            3.6 * scale_f
        } else {
            2.4 * scale_f
        };
        let border_w = if hc || is_flat {
            1.5 * scale_f
        } else {
            1.0 * scale_f
        };

        let (_, anchor_col) = candykit_core::key_hud::anchor_grid(cfg.hud.anchor.as_str());

        for (r_idx, row) in rows.iter().enumerate() {
            let row_y = pad + (r_idx as i32) * (row_h + gap_row);
            let row_x = match anchor_col {
                0 => pad,
                2 => sw - pad - row.row_w,
                _ => (sw - row.row_w) / 2,
            };
            let row_cy = row_y as f64 + row_h as f64 * 0.5;

            let is_single_capsule = is_capsule && row.chips.len() == 1 && row.count_mask.is_none();

            if is_capsule {
                let single_is_mod = is_single_capsule && row.chips[0].1;
                let (pill_bg, pill_rim) = if single_is_mod && cfg.hud.key_cast.mod_accent {
                    (mod_bg, mod_rim)
                } else {
                    (p.elevated, rim_color)
                };
                fill_sdf_rect(
                    slice,
                    sw,
                    sh,
                    row_x as f64 + row.row_w as f64 * 0.5,
                    row_cy,
                    row.row_w as f64 * 0.5,
                    row_h as f64 * 0.5,
                    row_h as f64 * 0.5,
                    border_w,
                    pill_bg,
                    pill_rim,
                    shadow_str,
                    shadow_dy,
                    scale_f,
                );
            }

            if is_single_capsule {
                let (mask, is_mod, _) = &row.chips[0];
                let fg = if *is_mod && cfg.hud.key_cast.mod_accent {
                    mod_fg
                } else {
                    p.text
                };
                if let Some(m) = mask {
                    let tx = row_x + (row.row_w - m.w) / 2;
                    let ty = (row_cy - m.h as f64 * 0.5).round() as i32;
                    blend_text_mask(slice, sw, sh, m, tx, ty, fg, dark);
                }
                continue;
            }

            let mut cur_x = row_x + row_pad_x;
            for (idx, (mask, is_mod, cw)) in row.chips.iter().enumerate() {
                if idx > 0 {
                    cur_x += gap_chip;
                    if let Some(pm) = &row.plus_mask {
                        let py = (row_cy - pm.h as f64 * 0.5).round() as i32;
                        blend_text_mask(slice, sw, sh, pm, cur_x, py, p.text2, dark);
                        cur_x += pm.w;
                    } else {
                        cur_x += scale(8);
                    }
                    cur_x += gap_chip;
                }

                let chip_cx = cur_x as f64 + (*cw as f64) * 0.5;
                let (c_bg, c_fg, c_rim) = if *is_mod {
                    (mod_bg, mod_fg, mod_rim)
                } else {
                    (key_bg, p.text, rim_color)
                };
                let chip_r = if is_mech {
                    8.0 * scale_f
                } else if is_capsule || is_elev {
                    7.0 * scale_f
                } else {
                    6.0 * scale_f
                };

                if is_mech {
                    let base_bgr = if hc {
                        p.elevated
                    } else if *is_mod && cfg.hud.key_cast.mod_accent {
                        crate::ui::tokens::rgb_to_bgr(if dark {
                            crate::ui::tokens::HUD_MOD_MECH_HOUSING_DARK_RGB
                        } else {
                            0xB5CCF7
                        })
                    } else {
                        crate::ui::tokens::rgb_to_bgr(if dark { 0x1B202B } else { 0xD3DDEB })
                    };
                    fill_sdf_rect(
                        slice,
                        sw,
                        sh,
                        chip_cx,
                        row_cy,
                        *cw as f64 * 0.5,
                        chip_h as f64 * 0.5,
                        chip_r,
                        border_w,
                        base_bgr,
                        c_rim,
                        shadow_str,
                        shadow_dy,
                        scale_f,
                    );
                    fill_sdf_rect(
                        slice,
                        sw,
                        sh,
                        chip_cx,
                        row_cy - 1.5 * scale_f,
                        (*cw as f64 * 0.5 - 3.0 * scale_f).max(2.0),
                        (chip_h as f64 * 0.5 - 3.5 * scale_f).max(2.0),
                        5.0 * scale_f,
                        0.0,
                        c_bg,
                        c_bg,
                        0.0,
                        0.0,
                        scale_f,
                    );
                } else if is_elev {
                    let skirt_bgr = if hc {
                        c_rim
                    } else if *is_mod && cfg.hud.key_cast.mod_accent {
                        crate::ui::tokens::rgb_to_bgr(if dark { 0x3E6CE0 } else { 0x183D9E })
                    } else {
                        crate::ui::tokens::rgb_to_bgr(if dark { 0x12151C } else { 0xCED8E6 })
                    };
                    fill_sdf_rect(
                        slice,
                        sw,
                        sh,
                        chip_cx,
                        row_cy + 1.5 * scale_f,
                        *cw as f64 * 0.5,
                        chip_h as f64 * 0.5,
                        chip_r,
                        border_w,
                        skirt_bgr,
                        c_rim,
                        shadow_str,
                        shadow_dy,
                        scale_f,
                    );
                    fill_sdf_rect(
                        slice,
                        sw,
                        sh,
                        chip_cx,
                        row_cy - 1.5 * scale_f,
                        *cw as f64 * 0.5,
                        (chip_h as f64 * 0.5 - 1.5 * scale_f).max(2.0),
                        chip_r,
                        border_w,
                        c_bg,
                        c_rim,
                        0.0,
                        0.0,
                        scale_f,
                    );
                } else {
                    fill_sdf_rect(
                        slice,
                        sw,
                        sh,
                        chip_cx,
                        row_cy,
                        *cw as f64 * 0.5,
                        chip_h as f64 * 0.5,
                        chip_r,
                        if is_capsule { 0.0 } else { border_w },
                        c_bg,
                        c_rim,
                        if is_capsule { 0.0 } else { shadow_str },
                        shadow_dy,
                        scale_f,
                    );
                }

                if let Some(m) = mask {
                    let tx = (chip_cx - m.w as f64 * 0.5).round() as i32;
                    let ty = (row_cy - m.h as f64 * 0.5 - if is_mech { 1.0 * scale_f } else { 0.0 })
                        .round() as i32;
                    blend_text_mask(slice, sw, sh, m, tx, ty, c_fg, dark);
                }
                cur_x += *cw;
            }

            if let Some(cm) = &row.count_mask {
                cur_x += gap_chip;
                let bw = row.count_w;
                let bh = scale(20);
                let bcx = cur_x as f64 + bw as f64 * 0.5;
                let (bg, rim, fg) = if hc {
                    (p.accent, p.accent, p.danger_text)
                } else if dark {
                    (
                        crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_BG_DARK_RGB),
                        crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_RIM_DARK_RGB),
                        crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_FG_DARK_RGB),
                    )
                } else {
                    (
                        crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_BG_LIGHT_RGB),
                        crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_RIM_LIGHT_RGB),
                        crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_FG_LIGHT_RGB),
                    )
                };
                fill_sdf_rect(
                    slice,
                    sw,
                    sh,
                    bcx,
                    row_cy,
                    bw as f64 * 0.5,
                    bh as f64 * 0.5,
                    bh as f64 * 0.5,
                    1.0 * scale_f,
                    bg,
                    rim,
                    0.0,
                    0.0,
                    scale_f,
                );
                let (tx, ty) = if let Some((rw, rh, rox, roy)) = row.count_ref {
                    let ref_tx = (bcx - rw as f64 * 0.5).round() as i32;
                    let ref_ty = (row_cy - rh as f64 * 0.5).round() as i32;
                    (ref_tx + (cm.origin_x - rox), ref_ty + (cm.origin_y - roy))
                } else {
                    (
                        (bcx - cm.w as f64 * 0.5).round() as i32,
                        (row_cy - cm.h as f64 * 0.5).round() as i32,
                    )
                };
                blend_text_mask(slice, sw, sh, cm, tx, ty, fg, dark);
            }
        }

        Some((
            Surface {
                dc,
                bitmap,
                old,
                bits: bits as *const u8,
                w: sw,
                h: sh,
                inset: pad,
            },
            content_h,
        ))
    }
}

pub fn show_key_hud(entries: &[crate::key_hud::KeyEntry]) {
    let hwnd = HWND(KH_WINDOW.load(Ordering::SeqCst) as *mut _);
    if hwnd.is_invalid() || entries.is_empty() {
        return;
    }
    if is_action_active() || crate::warning::is_active() {
        hide_key_hud();
        return;
    }
    let cfg = crate::cfg_map(Clone::clone);
    let Some((monitor, info)) = resolve_hud_monitor(cfg.hud.monitor.as_str()) else {
        return;
    };
    let dpi = hud_monitor_dpi(monitor);
    let eff_dpi = (dpi * crate::dpi::text_percent() + 50) / 100;
    let scale = |v: i32| ((v as i64 * eff_dpi as i64 + 48) / 96) as i32;

    let Some((surface, card_h)) =
        render_key_hud_surface(dpi, crate::theme::is_dark(), entries, &cfg)
    else {
        hide_key_hud();
        return;
    };
    let (sw, sh, inset) = (surface.w, surface.h, surface.inset);
    let position = place_hud_rect(&info.rcWork, sw, sh, inset, cfg.hud.anchor.as_str(), scale);
    let animated = client_area_animations();
    let anim_kind = HudAnimKind::from_str(cfg.hud.animation.as_str());
    let (anchor_row, _) = candykit_core::key_hud::anchor_grid(cfg.hud.anchor.as_str());
    let slide_dir = if anchor_row == 0 { -1 } else { 1 };
    let hold_ms = cfg.hud.key_cast.duration_ms.clamp(
        candykit_core::key_hud::DURATION_MS_MIN,
        candykit_core::key_hud::DURATION_MS_MAX,
    ) as u128;
    {
        let mut guard = key_hud_state();
        let st = guard.get_or_insert_with(|| KeyHudState {
            surface: None,
            monitor: 0,
            card_height: 0,
            shown: None,
            hold_ms,
            alpha: 0,
            initial_alpha: 0,
            anim: anim_kind,
            slide_px: 0,
            skip_enter_motion: false,
            animated: false,
            position: (0, 0),
            last_rendered: None,
        });
        let was_visible = st.shown.is_some() && st.alpha > 0;
        st.surface = Some(surface);
        st.monitor = monitor.0 as isize;
        st.card_height = card_h;
        st.hold_ms = hold_ms;
        st.initial_alpha = st.alpha;
        st.anim = anim_kind;
        st.slide_px = scale(12) * slide_dir;
        st.skip_enter_motion = was_visible;
        st.animated = animated;
        st.position = position;
        st.last_rendered = None;
        st.shown = Some(std::time::Instant::now());
    }
    animate_key_hud(hwnd);
    if reveal_notice(hwnd).is_err() {
        hide_key_hud();
        return;
    }
    // Anti-overlap: if Lock Key HUD is currently visible on the SAME monitor
    // and anchor, nudge it cleanly 8px above (or below if top-anchored).
    let ln_hwnd = HWND(LN_WINDOW.load(Ordering::SeqCst) as *mut _);
    if !ln_hwnd.is_invalid() {
        let mut nudged = false;
        {
            let mut guard = notice();
            if let Some(st) = guard.as_mut()
                && st.shown.is_some()
                && st.monitor == monitor.0 as isize
                && let Some(surf) = st.surface.as_ref()
            {
                let mut ln_pos = place_hud_rect(
                    &info.rcWork,
                    surf.w,
                    surf.h,
                    surf.inset,
                    cfg.hud.anchor.as_str(),
                    scale,
                );
                let ln_card_h = (surf.h - 2 * surf.inset).max(0);
                let (row, _) = candykit_core::key_hud::anchor_grid(cfg.hud.anchor.as_str());
                let gap = scale(8);
                match row {
                    0 => ln_pos.1 += card_h + gap,
                    1 => ln_pos.1 -= (card_h + ln_card_h) / 2 + gap,
                    _ => ln_pos.1 -= card_h + gap,
                }
                let max_y = (info.rcWork.bottom - surf.h - scale(4)).max(info.rcWork.top);
                ln_pos.1 = ln_pos.1.clamp(info.rcWork.top, max_y);
                if st.position != ln_pos {
                    st.position = ln_pos;
                    st.last_rendered = None;
                    nudged = true;
                }
            }
        }
        if nudged {
            animate_notice(ln_hwnd);
        }
    }
}
