use super::key_hud::{active_key_hud_card_height_on, hide_key_hud};
use super::*;

pub(super) const LN_TIMER: usize = 2;
pub(super) const SHADOW_INSET: i32 = 22;
pub(super) const PILL_H: i32 = 38;
pub(super) const HOLD_MS: u128 = 1450;
/// ~92.5% opaque hold phase: keeps an airy floating-OSD translucency while
/// preserving crisp legibility for key names and status badges.
pub(super) const HOLD_OPACITY: u8 = 236;

pub const VK_CAPITAL: i32 = 0x14;
pub const VK_NUMLOCK: i32 = 0x90;
pub const VK_SCROLL: i32 = 0x91;

pub(super) static LN_WINDOW: AtomicIsize = AtomicIsize::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HudAnimKind {
    Slide,
    Pop,
    Fade,
}

impl HudAnimKind {
    pub(super) fn from_str(s: &str) -> Self {
        match s {
            candykit_core::key_hud::ANIM_POP => Self::Pop,
            candykit_core::key_hud::ANIM_FADE => Self::Fade,
            _ => Self::Slide,
        }
    }
}

pub(super) struct Surface {
    pub(super) dc: HDC,
    pub(super) bitmap: HBITMAP,
    pub(super) old: HGDIOBJ,
    pub(super) bits: *const u8,
    pub(super) w: i32,
    pub(super) h: i32,
    pub(super) inset: i32,
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

unsafe impl Send for Surface {}

pub(super) struct NoticeState {
    pub(super) surface: Option<Surface>,
    pub(super) monitor: isize,
    pub(super) shown: Option<std::time::Instant>,
    pub(super) alpha: u8,
    pub(super) initial_alpha: u8,
    pub(super) anim: HudAnimKind,
    pub(super) slide_px: i32,
    pub(super) skip_enter_motion: bool,
    pub(super) animated: bool,
    pub(super) position: (i32, i32),
    pub(super) last_rendered: Option<((i32, i32), u8, i32)>,
}

pub(super) fn hud_monitor_dpi(monitor: windows::Win32::Graphics::Gdi::HMONITOR) -> u32 {
    let mut dpi_x = 0u32;
    let mut dpi_y = 0u32;
    if unsafe {
        windows::Win32::UI::HiDpi::GetDpiForMonitor(
            monitor,
            windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI,
            &mut dpi_x,
            &mut dpi_y,
        )
    }
    .is_ok()
        && dpi_x >= 96
    {
        dpi_x
    } else {
        96
    }
}

/// Hides both Lock-Key HUD and Keystroke HUD (e.g. on session lock).
pub fn hide_all_huds() {
    hide_notice();
    hide_key_hud();
}

static NOTICE: Mutex<Option<NoticeState>> = Mutex::new(None);

pub(super) fn notice() -> std::sync::MutexGuard<'static, Option<NoticeState>> {
    crate::runtime::lock(&NOTICE)
}

pub fn lock_create() {
    unsafe {
        let instance = GetModuleHandleW(None).expect("module handle");
        let class_name = windows::core::w!("CandyKitLockNotify");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(lock_wnd_proc),
            hInstance: instance.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        let atom = RegisterClassW(&wc);
        if atom == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            panic!("RegisterClassW lock notify failed");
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
            windows::core::w!("CandyKit"),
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
        .expect("lock notify window");
        LN_WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
    }
}

pub(super) fn system_ui_face() -> String {
    unsafe {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        if SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            Some(&mut metrics as *mut _ as *mut core::ffi::c_void),
            Default::default(),
        )
        .is_ok()
        {
            let raw = &metrics.lfMessageFont.lfFaceName;
            let len = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
            let name = String::from_utf16_lossy(&raw[..len]);
            if !name.trim().is_empty() {
                return name;
            }
        }
    }
    "Segoe UI".to_string()
}

/// Signed distance to an axis-aligned rounded rectangle centered at `(cx, cy)`
/// with half-extents `(hw, hh)` and corner radius `r`. Negative inside.
#[inline]
pub(super) fn rounded_rect_sdf(
    px: f64,
    py: f64,
    cx: f64,
    cy: f64,
    hw: f64,
    hh: f64,
    r: f64,
) -> f64 {
    let r = r.clamp(0.0, hw.min(hh));
    let dx = (px - cx).abs() - hw + r;
    let dy = (py - cy).abs() - hh + r;
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r
}

#[inline]
pub(super) fn unpack_bgr(colorref: u32) -> (f64, f64, f64) {
    (
        ((colorref >> 16) & 0xFF) as f64,
        ((colorref >> 8) & 0xFF) as f64,
        (colorref & 0xFF) as f64,
    )
}

/// Alpha-blends a tightly cropped glyph coverage mask onto an opaque BGRA buffer,
/// applying `cpui-render`'s exact dark/light text coverage gamma curve
/// (`1 - (1 - cov)^exp`, 1.25 dark / 1.10 light) so stroke weight matches the
/// main `cpui` window 1:1.
#[allow(clippy::too_many_arguments)]
pub(super) fn blend_text_mask(
    slice: &mut [u8],
    sw: i32,
    sh: i32,
    mask: &crate::paint::TextMask,
    dst_x: i32,
    dst_y: i32,
    colorref: u32,
    dark: bool,
) {
    let (tb, tg, tr) = unpack_bgr(colorref);
    let exponent = if dark { 1.25 } else { 1.1 };
    for my in 0..mask.h {
        let y = dst_y + my;
        if y < 0 || y >= sh {
            continue;
        }
        let m_row = (my * mask.w) as usize;
        let d_row = (y * sw * 4) as usize;
        for mx in 0..mask.w {
            let a = mask.alpha[m_row + mx as usize];
            if a == 0 {
                continue;
            }
            let x = dst_x + mx;
            if x < 0 || x >= sw {
                continue;
            }
            let raw = a as f64 / 255.0;
            let cov = 1.0 - (1.0 - raw).powf(exponent);
            let inv = 1.0 - cov;
            let idx = d_row + (x as usize) * 4;
            slice[idx] = (slice[idx] as f64 * inv + tb * cov).round() as u8;
            slice[idx + 1] = (slice[idx + 1] as f64 * inv + tg * cov).round() as u8;
            slice[idx + 2] = (slice[idx + 2] as f64 * inv + tr * cov).round() as u8;
        }
    }
}

/// Renders CandyKit v3.0 L3 floating HUD card (`● Caps Lock  (已开启)`) using
/// analytical subpixel SDF geometry + tightly cropped GDI+ antialiased glyph
/// masks so Latin and CJK text optically dead-center with the status dot and
/// full-capsule badge (matching `hud_page.rs` preview 1:1).
fn render_surface(
    dpi: u32,
    dark: bool,
    on: bool,
    name: &str,
    badge_on: &str,
    badge_off: &str,
) -> Option<Surface> {
    let eff_dpi = (dpi * crate::dpi::text_percent() + 50) / 100;
    let size_mult = hud_size_scale(&crate::cfg_map(|c| c.hud_size.clone()));
    let scale_f = (eff_dpi as f64 / 96.0) * size_mult;
    let scale = |v: i32| -> i32 { (v as f64 * scale_f).round() as i32 };
    let hud_style = crate::cfg_map(|c| c.hud_style.clone());
    let p = crate::theme::palette();

    let active_badge = if on { badge_on } else { badge_off };
    let other_badge = if on { badge_off } else { badge_on };
    let badge_is_ascii = badge_on.is_ascii() && badge_off.is_ascii();
    let name_face = "Segoe UI Semibold";
    let badge_face = system_ui_face();
    // Aligned to DESIGN.md's 6-step scale: FS_CARD (13.5px) for key title,
    // FS_META (11.0px) for CJK status badges (optical match to Latin FS_SUB 11.5px).
    let name_size = (13.5 * scale_f) as f32;
    let badge_size = (if badge_is_ascii { 11.5 } else { 11.0 } * scale_f) as f32;

    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let name_mask = crate::paint::rasterize_aa_text(dc, name_face, name_size, 600, name);
        // Reference cap-only mask (`"CL"`) gives the exact cap-top..baseline
        // span in the same scratch coordinates so descenders (like `'p'` in
        // `"Caps Lock"`) never push the title upward off the card centerline.
        let name_cap_ref = crate::paint::rasterize_aa_text(dc, name_face, name_size, 600, "CL");
        let badge_mask =
            crate::paint::rasterize_aa_text(dc, &badge_face, badge_size, 400, active_badge);
        // Measure both On and Off labels and lock the badge box to their max
        // ink bounds so toggling state never jitters the pill width across
        // languages, fonts, or DPI grid-fitting.
        let other_badge_mask =
            crate::paint::rasterize_aa_text(dc, &badge_face, badge_size, 400, other_badge);
        // Symmetric optical-body reference (`"国"` for CJK, `"CL"` for Latin) so
        // top-accent dots (`启` / `关`) don't push the badge text downward off the
        // pill centerline, especially noticeable at 200% DPI.
        let badge_ref = crate::paint::rasterize_aa_text(
            dc,
            &badge_face,
            badge_size,
            400,
            if badge_is_ascii { "CL" } else { "国" },
        );
        let name_w = name_mask.as_ref().map_or(scale(48), |m| m.w);
        let (badge_min_x, badge_min_y, badge_tw, badge_th) = match (&badge_mask, &other_badge_mask)
        {
            (Some(a), Some(b)) => {
                let min_x = a.origin_x.min(b.origin_x);
                let max_x = (a.origin_x + a.w).max(b.origin_x + b.w);
                let min_y = a.origin_y.min(b.origin_y);
                let max_y = (a.origin_y + a.h).max(b.origin_y + b.h);
                (min_x, min_y, max_x - min_x, max_y - min_y)
            }
            (Some(a), None) => (a.origin_x, a.origin_y, a.w, a.h),
            (None, Some(b)) => (b.origin_x, b.origin_y, b.w, b.h),
            (None, None) => (0, 0, scale(24), scale(12)),
        };

        let pad = scale(SHADOW_INSET);
        let dot_d = scale(8);
        let gap_dot = scale(8);
        let gap_badge = scale(12);
        let badge_px = scale(8);
        let badge_w = badge_tw + badge_px * 2;
        let badge_h = (badge_th + scale(8)).max(scale(22));
        let height = scale(PILL_H).max(badge_h + scale(14));
        // True concentric capsule ends: dot centered on left semicircle center
        // (`left_pad + dot_d/2 == height/2`) and uniform top/bottom/right margin
        // around the right inner pill (`badge_r + right_pad == height/2`).
        let left_pad = ((height - dot_d) / 2).max(scale(14));
        let right_pad = ((height - badge_h) / 2).max(scale(8));
        let width = left_pad + dot_d + gap_dot + name_w + gap_badge + badge_w + right_pad;
        let (sw, sh) = (width + 2 * pad, height + 2 * pad);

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
        let pixels = bits as *mut u8;
        let count = (sw * sh * 4) as usize;
        let slice = std::slice::from_raw_parts_mut(pixels, count);

        // Unified semantic colors (Emerald when ON, elevated neutral badge when
        // OFF matching `cpui::Badge`, system highlight pair in High Contrast).
        let hc = crate::theme::contrast::active();
        let (dot_color, badge_bg, badge_fg) = if on {
            if hc {
                (p.accent, p.accent, p.danger_text)
            } else if dark {
                (
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_DOT_ON_DARK_RGB),
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_BADGE_ON_BG_DARK_RGB),
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_BADGE_ON_FG_DARK_RGB),
                )
            } else {
                (
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_DOT_ON_LIGHT_RGB),
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_BADGE_ON_BG_LIGHT_RGB),
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_BADGE_ON_FG_LIGHT_RGB),
                )
            }
        } else if hc {
            (p.muted, p.hover_surface, p.text2)
        } else if dark {
            (
                p.muted,
                crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_BADGE_OFF_BG_DARK_RGB),
                crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_BADGE_OFF_FG_DARK_RGB),
            )
        } else {
            (p.muted, p.hover_surface, p.text2)
        };

        let dot_cx = (pad + left_pad) as f64 + dot_d as f64 * 0.5;
        let dot_cy = pad as f64 + height as f64 * 0.5;
        let dot_r = 3.8 * scale_f;

        let name_x = pad + left_pad + dot_d + gap_dot;
        let badge_x = name_x + name_w + gap_badge;
        let badge_cx = badge_x as f64 + badge_w as f64 * 0.5;
        let badge_cy = dot_cy;
        let badge_hw = badge_w as f64 * 0.5;
        let badge_hh = badge_h as f64 * 0.5;
        let badge_r = match hud_style.as_str() {
            candykit_core::key_hud::STYLE_CAPSULE => badge_hh,
            candykit_core::key_hud::STYLE_ELEVATED => (5.0 * scale_f).min(badge_hh),
            _ => (4.0 * scale_f).min(badge_hh),
        };

        // Pass 1: Fill opaque base + analytical subpixel SDF dot & badge
        let (fb, fg, fr) = unpack_bgr(p.elevated);
        let (db, dg, dr) = unpack_bgr(dot_color);
        let (ab, ag, ar) = unpack_bgr(badge_bg);
        let is_mech = hud_style == candykit_core::key_hud::STYLE_MECHANICAL;
        let is_elev = hud_style == candykit_core::key_hud::STYLE_ELEVATED;
        let is_flat = hud_style == candykit_core::key_hud::STYLE_FLAT;
        let (mb, mg, mr) = if hc {
            (fb, fg, fr)
        } else if dark {
            unpack_bgr(0x002B_201B) // #1B202B cool slate mechanical housing
        } else {
            unpack_bgr(0x00EB_DDD3) // #D3DDEB cool cobalt-tinted housing
        };
        let (eb, eg, er) = if hc {
            (fb, fg, fr)
        } else if dark {
            unpack_bgr(0x001C_1512) // #12151C 3D keycap bottom skirt
        } else {
            unpack_bgr(0x00E6_D8CE) // #CED8E6 3D keycap bottom skirt
        };
        let (card_cx, card_cy) = (sw as f64 * 0.5, sh as f64 * 0.5);
        let (card_hw_i, card_hh_i) = (width as f64 * 0.5, height as f64 * 0.5);
        let elev_lip_y = card_cy + card_hh_i - 3.6 * scale_f;
        for y in 0..sh {
            let py = y as f64 + 0.5;
            for x in 0..sw {
                let px = x as f64 + 0.5;
                let (mut b, mut g, mut r) = if is_mech {
                    let dish_d = rounded_rect_sdf(
                        px,
                        py,
                        card_cx,
                        card_cy - 1.5 * scale_f,
                        card_hw_i - 4.0 * scale_f,
                        card_hh_i - 4.5 * scale_f,
                        5.5 * scale_f,
                    );
                    let cov = (0.5 - dish_d).clamp(0.0, 1.0);
                    (
                        mb * (1.0 - cov) + fb * cov,
                        mg * (1.0 - cov) + fg * cov,
                        mr * (1.0 - cov) + fr * cov,
                    )
                } else if is_elev && py > elev_lip_y {
                    let lip = ((py - elev_lip_y) / (1.0 * scale_f)).clamp(0.0, 1.0);
                    (
                        fb * (1.0 - lip) + eb * lip,
                        fg * (1.0 - lip) + eg * lip,
                        fr * (1.0 - lip) + er * lip,
                    )
                } else {
                    (fb, fg, fr)
                };

                let dd = (px - dot_cx).hypot(py - dot_cy) - dot_r;
                if dd < 1.0 {
                    let cov = (0.5 - dd).clamp(0.0, 1.0);
                    b = b * (1.0 - cov) + db * cov;
                    g = g * (1.0 - cov) + dg * cov;
                    r = r * (1.0 - cov) + dr * cov;
                }

                let bd = rounded_rect_sdf(px, py, badge_cx, badge_cy, badge_hw, badge_hh, badge_r);
                if bd < 1.0 {
                    let cov = (0.5 - bd).clamp(0.0, 1.0);
                    b = b * (1.0 - cov) + ab * cov;
                    g = g * (1.0 - cov) + ag * cov;
                    r = r * (1.0 - cov) + ar * cov;
                }

                let idx = ((y * sw + x) * 4) as usize;
                slice[idx] = b.round() as u8;
                slice[idx + 1] = g.round() as u8;
                slice[idx + 2] = r.round() as u8;
                slice[idx + 3] = 255;
            }
        }

        // Pass 2: Composite tightly cropped antialiased glyph masks at exact optical centers
        if let Some(mask) = &name_mask {
            let cap_center_in_mask = if let Some(cap) = &name_cap_ref {
                (cap.origin_y - mask.origin_y) as f64 + cap.h as f64 * 0.5
            } else {
                mask.h as f64 * 0.5
            };
            let ny = (pad as f64 + height as f64 * 0.5 - cap_center_in_mask).floor() as i32;
            blend_text_mask(slice, sw, sh, mask, name_x, ny, p.text, dark);
        }
        if let Some(mask) = &badge_mask {
            let same_len = badge_on.chars().count() == badge_off.chars().count();
            let bx = if same_len {
                (badge_cx - badge_tw as f64 * 0.5).round() as i32 + (mask.origin_x - badge_min_x)
            } else {
                (badge_cx - mask.w as f64 * 0.5).round() as i32
            };
            let badge_center_in_mask = if let Some(ref_mask) = &badge_ref {
                (ref_mask.origin_y - mask.origin_y) as f64 + ref_mask.h as f64 * 0.5
            } else {
                (badge_min_y - mask.origin_y) as f64 + badge_th as f64 * 0.5
            };
            let by = (badge_cy - badge_center_in_mask).floor() as i32;
            blend_text_mask(slice, sw, sh, mask, bx, by, badge_fg, dark);
        }

        // Pass 3: Compose unified HUD SDF (4 skins) + rim + shadow (premultiplied).
        let (cx, cy) = (sw as f64 * 0.5, sh as f64 * 0.5);
        let (card_hw, card_hh) = (width as f64 * 0.5, height as f64 * 0.5);
        let radius = match hud_style.as_str() {
            candykit_core::key_hud::STYLE_ELEVATED => (7.5 * scale_f).min(card_hh),
            candykit_core::key_hud::STYLE_FLAT => (6.0 * scale_f).min(card_hh),
            candykit_core::key_hud::STYLE_MECHANICAL => (9.0 * scale_f).min(card_hh),
            _ => card_hh,
        };
        let border_w = if hc || hud_style == candykit_core::key_hud::STYLE_FLAT {
            1.5 * scale_f
        } else {
            1.0 * scale_f
        };
        let rim_color = if hc {
            p.border
        } else if is_flat {
            crate::ui::tokens::rgb_to_bgr(if dark { 0x424B5F } else { 0xB2BFD4 })
        } else if dark {
            crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_RIM_DARK_RGB)
        } else {
            p.border
        };
        let (bb, bg_, br_) = unpack_bgr(rim_color);
        let (sb, sg, sr) = unpack_bgr(0x0019_0F0B); // #0B0F19 cool navy shadow

        let no_shadow = hc || hud_style == candykit_core::key_hud::STYLE_FLAT;
        let (ambient_str, contact_str) = if no_shadow {
            (0.0, 0.0)
        } else if dark {
            (0.24, 0.14)
        } else {
            (0.095, 0.065)
        };
        let ambient_sigma = 5.6 * scale_f;
        let ambient_dy = if hud_style == candykit_core::key_hud::STYLE_ELEVATED {
            4.2 * scale_f
        } else {
            2.8 * scale_f
        };
        let contact_sigma = 1.8 * scale_f;
        let contact_dy = if hud_style == candykit_core::key_hud::STYLE_ELEVATED {
            2.5 * scale_f
        } else {
            1.0 * scale_f
        };
        let ambient_inv_2s2 = 1.0 / (2.0 * ambient_sigma * ambient_sigma);
        let contact_inv_2s2 = 1.0 / (2.0 * contact_sigma * contact_sigma);
        let ambient_cutoff = 3.5 * ambient_sigma;
        let contact_cutoff = 3.5 * contact_sigma;

        for y in 0..sh {
            let py = y as f64 + 0.5;
            for x in 0..sw {
                let px = x as f64 + 0.5;
                let d = rounded_rect_sdf(px, py, cx, cy, card_hw, card_hh, radius);
                let coverage = (0.5 - d).clamp(0.0, 1.0);
                let inner = (0.5 - d - border_w).clamp(0.0, 1.0);
                let rim = coverage - inner;

                let shadow = if coverage >= 1.0 || hc {
                    0.0
                } else {
                    let sd1 =
                        rounded_rect_sdf(px, py, cx, cy + ambient_dy, card_hw, card_hh, radius)
                            .max(0.0);
                    let s1 = if sd1 < ambient_cutoff {
                        ambient_str * (-sd1 * sd1 * ambient_inv_2s2).exp()
                    } else {
                        0.0
                    };
                    let s2 = if sd1 < contact_cutoff + (ambient_dy - contact_dy).abs() {
                        let sd2 =
                            rounded_rect_sdf(px, py, cx, cy + contact_dy, card_hw, card_hh, radius)
                                .max(0.0);
                        if sd2 < contact_cutoff {
                            contact_str * (-sd2 * sd2 * contact_inv_2s2).exp()
                        } else {
                            0.0
                        }
                    } else {
                        0.0
                    };
                    (s1 + s2).min(0.36)
                };

                let shadow_w = shadow * (1.0 - coverage);
                let alpha = (coverage + shadow_w).clamp(0.0, 1.0);
                let alpha_u8 = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
                let index = ((y * sw + x) * 4) as usize;
                if alpha_u8 == 0 {
                    slice[index] = 0;
                    slice[index + 1] = 0;
                    slice[index + 2] = 0;
                    slice[index + 3] = 0;
                    continue;
                }
                for (c, border_channel, shadow_channel) in
                    [(0usize, bb, sb), (1, bg_, sg), (2, br_, sr)]
                {
                    let v = slice[index + c] as f64 * inner
                        + border_channel * rim
                        + shadow_channel * shadow_w;
                    slice[index + c] = (v.round().clamp(0.0, 255.0) as u8).min(alpha_u8);
                }
                slice[index + 3] = alpha_u8;
            }
        }
        Some(Surface {
            dc,
            bitmap,
            old,
            bits: bits as *const u8,
            w: sw,
            h: sh,
            inset: pad,
        })
    }
}

impl Surface {
    unsafe fn present(&self, hwnd: HWND, position: (i32, i32), alpha: u8) -> bool {
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&POINT {
                    x: position.0,
                    y: position.1,
                }),
                Some(&SIZE {
                    cx: self.w,
                    cy: self.h,
                }),
                Some(self.dc),
                Some(&POINT { x: 0, y: 0 }),
                COLORREF(0),
                Some(&BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                }),
                windows::Win32::UI::WindowsAndMessaging::ULW_ALPHA,
            )
            .is_ok()
        }
    }

    /// Presents the surface scaled around its visual center (used by `ANIM_POP`).
    /// Falls back directly to zero-copy `present()` when `scale ≈ 1.0`.
    pub(super) unsafe fn present_scaled(
        &self,
        hwnd: HWND,
        position: (i32, i32),
        alpha: u8,
        scale: f64,
    ) -> bool {
        if (scale - 1.0).abs() < 0.002 || self.bits.is_null() || self.w <= 0 || self.h <= 0 {
            return unsafe { self.present(hwnd, position, alpha) };
        }
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return self.present(hwnd, position, alpha);
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: 40,
                    biWidth: self.w,
                    biHeight: -self.h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: 0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut dst_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut dst_ptr, None, 0)
            else {
                let _ = DeleteDC(dc);
                return self.present(hwnd, position, alpha);
            };
            if bmp.is_invalid() || dst_ptr.is_null() {
                if !bmp.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(bmp.0));
                }
                let _ = DeleteDC(dc);
                return self.present(hwnd, position, alpha);
            }
            let old = SelectObject(dc, HGDIOBJ(bmp.0));
            let (w, h) = (self.w as usize, self.h as usize);
            let src = std::slice::from_raw_parts(self.bits, w * h * 4);
            let dst = std::slice::from_raw_parts_mut(dst_ptr as *mut u8, w * h * 4);
            dst.fill(0);

            let cx = w as f64 * 0.5;
            let cy = h as f64 * 0.5;
            let inv_s = 1.0 / scale;
            let max_x = (w - 1) as isize;
            let max_y = (h - 1) as isize;
            for y in 0..h {
                let sy = (y as f64 + 0.5 - cy) * inv_s + cy - 0.5;
                let y0 = sy.floor() as isize;
                let y1 = y0 + 1;
                if y1 < 0 || y0 > max_y {
                    continue;
                }
                let fy = sy - y0 as f64;
                let cy0 = y0.clamp(0, max_y) as usize;
                let cy1 = y1.clamp(0, max_y) as usize;
                for x in 0..w {
                    let sx = (x as f64 + 0.5 - cx) * inv_s + cx - 0.5;
                    let x0 = sx.floor() as isize;
                    let x1 = x0 + 1;
                    if x1 < 0 || x0 > max_x {
                        continue;
                    }
                    let fx = sx - x0 as f64;
                    let cx0 = x0.clamp(0, max_x) as usize;
                    let cx1 = x1.clamp(0, max_x) as usize;
                    let i00 = (cy0 * w + cx0) * 4;
                    let i10 = (cy0 * w + cx1) * 4;
                    let i01 = (cy1 * w + cx0) * 4;
                    let i11 = (cy1 * w + cx1) * 4;
                    let w00 = (1.0 - fx) * (1.0 - fy);
                    let w10 = fx * (1.0 - fy);
                    let w01 = (1.0 - fx) * fy;
                    let w11 = fx * fy;
                    let di = (y * w + x) * 4;
                    let a_val = (src[i00 + 3] as f64 * w00
                        + src[i10 + 3] as f64 * w10
                        + src[i01 + 3] as f64 * w01
                        + src[i11 + 3] as f64 * w11)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    if a_val == 0 {
                        continue;
                    }
                    for c in 0..3 {
                        let v = (src[i00 + c] as f64 * w00
                            + src[i10 + c] as f64 * w10
                            + src[i01 + c] as f64 * w01
                            + src[i11 + c] as f64 * w11)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                        dst[di + c] = v.min(a_val);
                    }
                    dst[di + 3] = a_val;
                }
            }

            let ok = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&POINT {
                    x: position.0,
                    y: position.1,
                }),
                Some(&SIZE {
                    cx: self.w,
                    cy: self.h,
                }),
                Some(dc),
                Some(&POINT { x: 0, y: 0 }),
                COLORREF(0),
                Some(&BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                }),
                windows::Win32::UI::WindowsAndMessaging::ULW_ALPHA,
            )
            .is_ok();
            SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(dc);
            ok
        }
    }
}

fn lock_key_name(vk: i32) -> &'static str {
    match vk {
        VK_CAPITAL => "Caps Lock",
        VK_NUMLOCK => "Num Lock",
        _ => "Scroll Lock",
    }
}

pub(crate) fn client_area_animations() -> bool {
    unsafe {
        let mut value: i32 = 0;
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut value as *mut i32 as *mut core::ffi::c_void),
            Default::default(),
        );
        value != 0
    }
}

pub(super) fn hud_frame_transform(
    anim: HudAnimKind,
    elapsed_ms: u128,
    hold_ms: u128,
    initial_alpha: u8,
    slide_px: i32,
    skip_enter_motion: bool,
    animated: bool,
) -> (i32, f64, u8) {
    let enter_ms: u128 = if anim == HudAnimKind::Pop { 160 } else { 150 };
    let exit_ms: u128 = if anim == HudAnimKind::Pop { 140 } else { 160 };
    let hold_end = enter_ms + hold_ms;
    if elapsed_ms >= hold_end + exit_ms {
        return (0, 1.0, 0);
    }
    if !animated {
        return (0, 1.0, HOLD_OPACITY);
    }
    if elapsed_ms < enter_ms {
        let t = (elapsed_ms as f64) / (enter_ms as f64);
        let ease = 1.0 - (1.0 - t).powi(3);
        let alpha =
            initial_alpha + (HOLD_OPACITY.saturating_sub(initial_alpha) as f64 * ease) as u8;
        match anim {
            HudAnimKind::Slide => {
                let dy = if skip_enter_motion {
                    0
                } else {
                    (slide_px as f64 * (1.0 - ease)).round() as i32
                };
                (dy, 1.0, alpha)
            }
            HudAnimKind::Pop => {
                let scale = if skip_enter_motion {
                    1.0
                } else {
                    let c1 = 1.55;
                    let c3 = c1 + 1.0;
                    let back = 1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2);
                    (0.82 + 0.18 * back).clamp(0.80, 1.04)
                };
                (0, scale, alpha)
            }
            HudAnimKind::Fade => (0, 1.0, alpha),
        }
    } else if elapsed_ms > hold_end {
        let t = ((elapsed_ms - hold_end) as f64 / (exit_ms as f64)).clamp(0.0, 1.0);
        let alpha = (HOLD_OPACITY as f64 * (1.0 - t * t)) as u8;
        match anim {
            HudAnimKind::Slide => {
                let dy = (slide_px as f64 * 0.5 * t * t).round() as i32;
                (dy, 1.0, alpha)
            }
            HudAnimKind::Pop => (0, 1.0 - 0.12 * t * t, alpha),
            HudAnimKind::Fade => (0, 1.0, alpha),
        }
    } else {
        (0, 1.0, HOLD_OPACITY)
    }
}

pub(super) fn hud_next_delay_ms(
    anim: HudAnimKind,
    elapsed_ms: u128,
    hold_ms: u128,
    animated: bool,
) -> u32 {
    let enter_ms: u128 = if anim == HudAnimKind::Pop { 160 } else { 150 };
    let exit_ms: u128 = if anim == HudAnimKind::Pop { 140 } else { 160 };
    let hold_end = enter_ms + hold_ms;
    if !animated {
        return (hold_end + exit_ms).saturating_sub(elapsed_ms).max(1) as u32;
    }
    if (enter_ms..hold_end).contains(&elapsed_ms) {
        return (hold_end - elapsed_ms).max(1) as u32;
    }
    15
}

pub(super) fn hud_total_ms(anim: HudAnimKind, hold_ms: u128) -> u128 {
    let enter_ms: u128 = if anim == HudAnimKind::Pop { 160 } else { 150 };
    let exit_ms: u128 = if anim == HudAnimKind::Pop { 140 } else { 160 };
    enter_ms + hold_ms + exit_ms
}

fn hide_notice() {
    unsafe {
        let hwnd = HWND(LN_WINDOW.load(Ordering::SeqCst) as *mut _);
        let _ = KillTimer(Some(hwnd), LN_TIMER);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    if let Some(state) = notice().as_mut() {
        state.surface = None;
        state.shown = None;
        state.alpha = 0;
        state.skip_enter_motion = false;
        state.last_rendered = None;
    }
}

pub(super) fn animate_notice(hwnd: HWND) {
    let (elapsed, animated, anim, slide_px, skip_enter_motion, initial_alpha) = {
        let guard = notice();
        let Some(state) = guard.as_ref() else {
            return;
        };
        (
            state
                .shown
                .map(|t| t.elapsed().as_millis())
                .unwrap_or(u128::MAX),
            state.animated,
            state.anim,
            state.slide_px,
            state.skip_enter_motion,
            state.initial_alpha,
        )
    };
    if elapsed >= hud_total_ms(anim, HOLD_MS) {
        hide_notice();
        return;
    }
    let (dy, scale, alpha) = hud_frame_transform(
        anim,
        elapsed,
        HOLD_MS,
        initial_alpha,
        slide_px,
        skip_enter_motion,
        animated,
    );
    let (mut position, prev_rendered) = {
        let mut guard = notice();
        let Some(state) = guard.as_mut() else {
            return;
        };
        state.alpha = alpha;
        (state.position, state.last_rendered)
    };
    position.1 += dy;
    let scale_key = (scale * 1000.0).round() as i32;
    if prev_rendered != Some((position, alpha, scale_key)) {
        let ok = notice()
            .as_ref()
            .and_then(|s| s.surface.as_ref())
            .map(|surface| unsafe { surface.present_scaled(hwnd, position, alpha, scale) })
            .unwrap_or(false);
        if !ok {
            hide_notice();
            return;
        }
        if let Some(state) = notice().as_mut() {
            state.last_rendered = Some((position, alpha, scale_key));
        }
    }
    unsafe {
        if SetTimer(
            Some(hwnd),
            LN_TIMER,
            hud_next_delay_ms(anim, elapsed, HOLD_MS, animated),
            None,
        ) == 0
        {
            hide_notice();
        }
    }
}

pub fn show(vk: i32, on: bool) {
    let hwnd = HWND(LN_WINDOW.load(Ordering::SeqCst) as *mut _);
    if hwnd.is_invalid() {
        return;
    }
    let any_warning_visible = is_action_active() || crate::warning::is_active();
    if any_warning_visible {
        hide_notice();
        return;
    }
    let name = lock_key_name(vk);
    let badge_on = crate::t_pub("lock_keys_on");
    let badge_off = crate::t_pub("lock_keys_off");
    let (hud_anchor, hud_monitor, hud_anim) = crate::cfg_map(|c| {
        (
            c.hud_anchor.clone(),
            c.hud_monitor.clone(),
            c.hud_animation.clone(),
        )
    });
    let Some((monitor, info)) = resolve_hud_monitor(&hud_monitor) else {
        return;
    };
    let dpi = hud_monitor_dpi(monitor);
    let eff_dpi = (dpi * crate::dpi::text_percent() + 50) / 100;
    let scale = |v: i32| ((v as i64 * eff_dpi as i64 + 48) / 96) as i32;
    let Some(surface) = render_surface(
        dpi,
        crate::theme::is_dark(),
        on,
        name,
        &badge_on,
        &badge_off,
    ) else {
        hide_notice();
        return;
    };
    let (sw, sh, inset) = (surface.w, surface.h, surface.inset);
    let ln_card_h = (sh - 2 * inset).max(0);
    let mut position = place_hud_rect(&info.rcWork, sw, sh, inset, &hud_anchor, scale);
    // Anti-overlap: if Keystroke HUD is currently visible on the SAME monitor
    // and anchor, offset Lock Key HUD cleanly by 8px.
    if let Some(kh_h) = active_key_hud_card_height_on(monitor.0 as isize) {
        let (row, _) = candykit_core::key_hud::anchor_grid(&hud_anchor);
        let gap = scale(8);
        match row {
            0 => position.1 += kh_h + gap,
            1 => position.1 -= (kh_h + ln_card_h) / 2 + gap,
            _ => position.1 -= kh_h + gap,
        }
        let max_y = (info.rcWork.bottom - sh - scale(4)).max(info.rcWork.top);
        position.1 = position.1.clamp(info.rcWork.top, max_y);
    }
    let animated = client_area_animations();
    let anim_kind = HudAnimKind::from_str(&hud_anim);
    let (anchor_row, _) = candykit_core::key_hud::anchor_grid(&hud_anchor);
    let slide_dir = if anchor_row == 0 { -1 } else { 1 };
    {
        let mut guard = notice();
        let state = guard.get_or_insert_with(|| NoticeState {
            surface: None,
            monitor: 0,
            shown: None,
            alpha: 0,
            initial_alpha: 0,
            anim: anim_kind,
            slide_px: 0,
            skip_enter_motion: false,
            animated: false,
            position: (0, 0),
            last_rendered: None,
        });
        state.monitor = monitor.0 as isize;
        let was_visible = state.shown.is_some() && state.alpha > 0;
        state.surface = Some(surface);
        state.initial_alpha = state.alpha;
        state.anim = anim_kind;
        state.slide_px = scale(12) * slide_dir;
        state.skip_enter_motion = was_visible;
        state.animated = animated;
        state.position = position;
        state.last_rendered = None;
        state.shown = Some(std::time::Instant::now());
    }
    animate_notice(hwnd);
    if reveal_notice(hwnd).is_err() {
        hide_notice();
    }
}

pub(super) fn reveal_notice(hwnd: HWND) -> windows::core::Result<()> {
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    }
}

unsafe extern "system" fn lock_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    crate::guarded_proc("lock-notify", hwnd, msg, wparam, lparam, move || unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(3),
            WM_TIMER if wparam.0 == LN_TIMER => {
                animate_notice(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                *notice() = None;
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    })
}

static LOCK_BASELINE_SEEDED: AtomicBool = AtomicBool::new(false);

pub fn reseed_lock_keys() {
    LOCK_BASELINE_SEEDED.store(false, Ordering::SeqCst);
}

fn key_toggled(vk: i32) -> i16 {
    unsafe { GetKeyState(vk) & 1 }
}

pub fn reset_lock_baseline() {
    LOCK_BASELINE_SEEDED.store(false, Ordering::SeqCst);
}

/// Polls Caps/Num/Scroll Lock on the message-pumping Win32 UI thread (`GetKeyState`
/// toggle bit requirement). Posts `WM_LOCK_NOTIFY` on transitions.
pub fn poll() {
    static LAST_STATES: Mutex<[(i32, i16); 3]> =
        Mutex::new([(VK_CAPITAL, 0), (VK_NUMLOCK, 0), (VK_SCROLL, 0)]);
    let mut last_states = crate::runtime::lock(&LAST_STATES);
    if !LOCK_BASELINE_SEEDED.swap(true, Ordering::SeqCst) {
        for (vk, last) in last_states.iter_mut() {
            *last = key_toggled(*vk);
        }
        return;
    }
    let (enabled, caps, num, scroll, skip_fs) = crate::cfg_map(|c| {
        (
            c.lock_keys_enabled,
            c.lock_keys_caps_enabled,
            c.lock_keys_num_enabled,
            c.lock_keys_scroll_enabled,
            c.lock_keys_skip_fullscreen,
        )
    });
    for (vk, last) in last_states.iter_mut() {
        let now = key_toggled(*vk);
        if now != *last {
            *last = now;
            if !enabled {
                continue;
            }
            let key_on = match *vk {
                VK_CAPITAL => caps,
                VK_NUMLOCK => num,
                _ => scroll,
            };
            if !key_on {
                continue;
            }
            if skip_fs && crate::display::foreground_is_fullscreen() {
                continue;
            }
            #[cfg(feature = "devtools")]
            crate::devtools::trace_input("lock-key state changed");
            unsafe {
                let _ = PostMessageW(
                    Some(crate::hwnd(&crate::HIDDEN)),
                    crate::WM_LOCK_NOTIFY,
                    WPARAM(*vk as usize),
                    LPARAM(isize::from(now != 0)),
                );
            }
        }
    }
}

// ---- Shared HUD Placement & Keystroke HUD Layered Window -------------------

pub(super) fn hud_size_scale(size: &str) -> f64 {
    match size {
        candykit_core::key_hud::SIZE_SM => 0.86,
        candykit_core::key_hud::SIZE_LG => 1.16,
        _ => 1.0,
    }
}

pub(super) fn resolve_hud_monitor(
    mode: &str,
) -> Option<(windows::Win32::Graphics::Gdi::HMONITOR, MONITORINFO)> {
    unsafe {
        let monitor = match mode {
            candykit_core::key_hud::MONITOR_PRIMARY => {
                MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
            }
            candykit_core::key_hud::MONITOR_CURSOR => {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() {
                    MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
                } else {
                    MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
                }
            }
            _ => {
                let foreground = GetForegroundWindow();
                if !foreground.is_invalid() {
                    MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST)
                } else {
                    let mut pt = POINT::default();
                    if GetCursorPos(&mut pt).is_ok() {
                        MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
                    } else {
                        MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
                    }
                }
            }
        };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info)
            .as_bool()
            .then_some((monitor, info))
    }
}

pub(super) fn place_hud_rect<F: Fn(i32) -> i32>(
    work: &windows::Win32::Foundation::RECT,
    sw: i32,
    sh: i32,
    inset: i32,
    anchor: &str,
    scale: F,
) -> (i32, i32) {
    let (row, col) = candykit_core::key_hud::anchor_grid(anchor);
    let margin_x = scale(24);
    let margin_top = scale(24);
    let margin_bottom = scale(48);

    let x = match col {
        0 => work.left + margin_x - inset,
        2 => work.right - margin_x - sw + inset,
        _ => work.left + (work.right - work.left - sw) / 2,
    };
    let y = match row {
        0 => work.top + margin_top - inset,
        1 => work.top + (work.bottom - work.top - sh) / 2,
        _ => work.bottom - margin_bottom - sh + inset,
    };
    let max_x = (work.right - sw).max(work.left);
    let max_y = (work.bottom - sh - scale(4)).max(work.top);
    (x.clamp(work.left, max_x), y.clamp(work.top, max_y))
}
