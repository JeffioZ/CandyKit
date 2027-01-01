//! CandyKit v3.0 Mineral Cobalt design tokens mapped onto `cpui::Theme`,
//! with synchronized palette interpolation and Decelerate motion curves.

use cpui::{Color, FontFeature, FontSet, Locale, Motion, Theme};

// ---- Typography Scale (Spec §2.2) ------------------------------------------
pub const FS_PAGE: f32 = 18.0;
pub const FS_MODAL: f32 = 14.5;
pub const FS_CARD: f32 = 13.5;
pub const FS_BODY: f32 = 13.0;
pub const FS_CTRL: f32 = 12.0;
pub const FS_SUB: f32 = 11.5;
pub const FS_META: f32 = 11.0;

// ---- Concentric Radius Tokens (Spec §2.3) ----------------------------------
pub const R_CARD: f32 = 14.0;
pub const R_SHEET_CARD: f32 = 12.0;
pub const R_MENU: f32 = 10.0;
/// Concentric inset row radius inside an `L1` card (`R_CARD 14 - 2 pad - 3 inset = 9`).
pub const R_ROW: f32 = 9.0;
pub const R_CTRL: f32 = 8.0;
pub const R_SM: f32 = 6.0;

// ---- Unified Control Width Tokens (Spec §3.2) ------------------------------
/// Compact standard width for numeric inputs (`56 + 4 + 28 + 4 + 28 = 120px`)
/// and all standard single-value dropdowns so adjacent controls align cleanly.
pub const SIDEBAR_W: f32 = 176.0;
pub const W_CTRL_SM: f32 = 120.0;
/// Wide selector width for long filenames and system cursor scheme names.
pub const W_CTRL_LG: f32 = 180.0;

// ---- Mineral Cobalt Base RGB Constants (Single Source of Truth) ------------
// Shared by `ui::tokens::{LIGHT, DARK}` (`cpui::Color`) and `theme::Palette`
// (`COLORREF` for retained Win32 layered HUDs and DWM background brushes).
pub const LIGHT_L0_RGB: u32 = 0xF4F6F9;
pub const LIGHT_L2_RGB: u32 = 0xEAEFF5;
pub const LIGHT_L3_RGB: u32 = 0xFFFFFF;
pub const LIGHT_PRIMARY_RGB: u32 = 0x2658D6;
pub const LIGHT_TEXT1_RGB: u32 = 0x111622;
pub const LIGHT_TEXT2_RGB: u32 = 0x4E586B;
pub const LIGHT_TEXT3_RGB: u32 = 0x616D82;
pub const LIGHT_OUTLINE_RGB: u32 = 0xDCE2EC;

pub const DARK_L0_RGB: u32 = 0x0F1115;
pub const DARK_L2_RGB: u32 = 0x20242D;
pub const DARK_L3_RGB: u32 = 0x252A34;
pub const DARK_PRIMARY_RGB: u32 = 0x6FA0FF;
pub const DARK_TEXT1_RGB: u32 = 0xEEF1F6;
pub const DARK_TEXT2_RGB: u32 = 0xA4AEBF;
pub const DARK_TEXT3_RGB: u32 = 0x8993A6;
pub const DARK_OUTLINE_RGB: u32 = 0x2D3340;

// ---- Lock-Key HUD Semantic Colors (shared by hud_page.rs & popups/) --------
pub const HUD_RIM_DARK_RGB: u32 = 0x363E4F;
pub const HUD_DOT_ON_LIGHT_RGB: u32 = 0x137A55;
pub const HUD_DOT_ON_DARK_RGB: u32 = 0x5CE0AA;
pub const HUD_BADGE_ON_BG_LIGHT_RGB: u32 = 0xDCF2E8;
pub const HUD_BADGE_ON_BG_DARK_RGB: u32 = 0x244A40;
pub const HUD_BADGE_ON_FG_LIGHT_RGB: u32 = 0x117350;
pub const HUD_BADGE_ON_FG_DARK_RGB: u32 = 0x62E3AE;
pub const HUD_BADGE_OFF_BG_DARK_RGB: u32 = 0x2F3644;
pub const HUD_BADGE_OFF_FG_DARK_RGB: u32 = 0xB2BCCB;

// ---- Elevated L3 Dark Surface Helpers (tray menu, countdown card) ----------
pub const L3_BORDER_DARK_RGB: u32 = 0x3E4657;
pub const L3_PILL_IDLE_DARK_RGB: u32 = 0x2E3442;

// ---- Keystroke HUD Pill & Modifier Colors (shared by hud_page.rs & popups/) --
pub const HUD_CAPSULE_KEY_DARK_RGB: u32 = 0x313846;
pub const HUD_MECH_HOUSING_LIGHT_RGB: u32 = 0xD3DDEB;
pub const HUD_MECH_HOUSING_DARK_RGB: u32 = 0x1B202B;
pub const HUD_MOD_MECH_HOUSING_LIGHT_RGB: u32 = 0xB5CCF7;
pub const HUD_MOD_MECH_HOUSING_DARK_RGB: u32 = 0x1B2B4B;
pub const HUD_ELEV_SKIRT_LIGHT_RGB: u32 = 0xCED8E6;
pub const HUD_ELEV_SKIRT_DARK_RGB: u32 = 0x12151C;
pub const HUD_MOD_ELEV_SKIRT_LIGHT_RGB: u32 = 0x183D9E;
pub const HUD_MOD_ELEV_SKIRT_DARK_RGB: u32 = 0x3E6CE0;
pub const HUD_COUNT_BG_LIGHT_RGB: u32 = 0xE8F0FE;
pub const HUD_COUNT_RIM_LIGHT_RGB: u32 = 0xC4D8FC;
pub const HUD_COUNT_FG_LIGHT_RGB: u32 = 0x193E9E;
pub const HUD_COUNT_BG_DARK_RGB: u32 = 0x273B63;
pub const HUD_COUNT_RIM_DARK_RGB: u32 = 0x3E5D99;
pub const HUD_COUNT_FG_DARK_RGB: u32 = 0xDCE8FF;

// ---- Find My Mouse Preview Stage Colors (hud_page.rs) ----------------------
pub const HUD_FIND_STAGE_BG_RGB: u32 = 0x111318;
pub const HUD_FIND_DISC_BG_RGB: u32 = 0x2A2F3A;
pub const HUD_FIND_DOT_BG_RGB: u32 = 0xFFFFFF;
pub const HUD_FIND_TITLE_FG_RGB: u32 = 0xF1F5F9;
pub const HUD_FIND_SUB_FG_RGB: u32 = 0x94A3B8;

/// Converts `0xRRGGBB` to Win32 `COLORREF` (`0x00BBGGRR`).
pub const fn rgb_to_bgr(rgb: u32) -> u32 {
    ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF)
}

/// Converts Win32 `COLORREF` (`0x00BBGGRR`) to `cpui::Color`.
pub fn color_from_bgr(bgr: u32) -> Color {
    let r = bgr & 0xFF;
    let g = (bgr >> 8) & 0xFF;
    let b = (bgr >> 16) & 0xFF;
    Color::hex((r << 16) | (g << 8) | b)
}

// ---- Full Mineral Cobalt Solid Surface Palette (Spec §2.1) -----------------
#[derive(Clone, Copy)]
pub struct CandyPalette {
    pub dark: bool,
    pub l0: Color,
    pub l1: Color,
    pub l2: Color,
    pub l3: Color,
    pub row_hover: Color,
    pub row_active: Color,
    pub menu_hover: Color,
    pub menu_active: Color,
    pub primary: Color,
    pub on_primary: Color,
    pub primary_variant: Color,
    pub primary_container: Color,
    pub on_primary_container: Color,
    pub text1: Color,
    pub text2: Color,
    pub text3: Color,
    pub outline: Color,
    pub outline_hover: Color,
    pub divider: Color,
    pub dim: Color,
    pub success: Color,
    pub success_bg: Color,
    pub warning: Color,
    pub warning_bg: Color,
    pub error: Color,
    pub error_bg: Color,
    pub solar_night: Color,
    pub solar_dawn: Color,
    pub solar_day: Color,
    pub shadow_card: Color,
    pub shadow_l3: Color,
}

impl CandyPalette {
    /// Component-wise synchronized palette interpolation (`0.0 = Light`, `1.0 = Dark`)
    /// so every surface, stroke, ink, and semantic color cross-dissolves in lockstep.
    pub fn lerp(a: &Self, b: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        if t <= 0.001 {
            return *a;
        }
        if t >= 0.999 {
            return *b;
        }
        Self {
            dark: t >= 0.5,
            l0: a.l0.mix(b.l0, t),
            l1: a.l1.mix(b.l1, t),
            l2: a.l2.mix(b.l2, t),
            l3: a.l3.mix(b.l3, t),
            row_hover: a.row_hover.mix(b.row_hover, t),
            row_active: a.row_active.mix(b.row_active, t),
            menu_hover: a.menu_hover.mix(b.menu_hover, t),
            menu_active: a.menu_active.mix(b.menu_active, t),
            primary: a.primary.mix(b.primary, t),
            on_primary: a.on_primary.mix(b.on_primary, t),
            primary_variant: a.primary_variant.mix(b.primary_variant, t),
            primary_container: a.primary_container.mix(b.primary_container, t),
            on_primary_container: a.on_primary_container.mix(b.on_primary_container, t),
            text1: a.text1.mix(b.text1, t),
            text2: a.text2.mix(b.text2, t),
            text3: a.text3.mix(b.text3, t),
            outline: a.outline.mix(b.outline, t),
            outline_hover: a.outline_hover.mix(b.outline_hover, t),
            divider: a.divider.mix(b.divider, t),
            dim: a.dim.mix(b.dim, t),
            success: a.success.mix(b.success, t),
            success_bg: a.success_bg.mix(b.success_bg, t),
            warning: a.warning.mix(b.warning, t),
            warning_bg: a.warning_bg.mix(b.warning_bg, t),
            error: a.error.mix(b.error, t),
            error_bg: a.error_bg.mix(b.error_bg, t),
            solar_night: a.solar_night.mix(b.solar_night, t),
            solar_dawn: a.solar_dawn.mix(b.solar_dawn, t),
            solar_day: a.solar_day.mix(b.solar_day, t),
            shadow_card: a.shadow_card.mix(b.shadow_card, t),
            shadow_l3: a.shadow_l3.mix(b.shadow_l3, t),
        }
    }
}

pub const LIGHT: CandyPalette = CandyPalette {
    dark: false,
    l0: Color::hex(LIGHT_L0_RGB),
    l1: Color::hex(0xFFFFFF),
    l2: Color::hex(LIGHT_L2_RGB),
    l3: Color::hex(LIGHT_L3_RGB),
    row_hover: Color::hex(0xEAF0F8),
    row_active: Color::hex(0xDCE6F4),
    menu_hover: Color::hex(0xEAEFF5),
    menu_active: Color::hex(0xDCE4F0),
    primary: Color::hex(LIGHT_PRIMARY_RGB),
    on_primary: Color::hex(0xFFFFFF),
    primary_variant: Color::hex(0x1E4EC7),
    primary_container: Color::hex(0xE8F0FE),
    on_primary_container: Color::hex(0x193E9E),
    text1: Color::hex(LIGHT_TEXT1_RGB),
    text2: Color::hex(LIGHT_TEXT2_RGB),
    text3: Color::hex(LIGHT_TEXT3_RGB),
    outline: Color::hex(LIGHT_OUTLINE_RGB),
    outline_hover: Color::hex(0xB2BFD4),
    divider: Color::hex(0xE6EBF2),
    dim: Color::hex(0x0B0F19).alpha(0.28),
    success: Color::hex(0x137A55),
    success_bg: Color::hex(0xE5F5EE),
    warning: Color::hex(0x965405),
    warning_bg: Color::hex(0xFDF3E3),
    error: Color::hex(0xC42B37),
    error_bg: Color::hex(0xFCEBEC),
    solar_night: Color::hex(0xD8E0EE),
    solar_dawn: Color::hex(0xEBDCC9),
    solar_day: Color::hex(0xF8E2B4),
    shadow_card: Color::hex(0x0B0F19).alpha(0.045),
    shadow_l3: Color::hex(0x0B0F19).alpha(0.16),
};

pub const DARK: CandyPalette = CandyPalette {
    dark: true,
    l0: Color::hex(DARK_L0_RGB),
    l1: Color::hex(0x171A20),
    l2: Color::hex(DARK_L2_RGB),
    l3: Color::hex(DARK_L3_RGB),
    row_hover: Color::hex(0x222731),
    row_active: Color::hex(0x282E3A),
    menu_hover: Color::hex(0x313847),
    menu_active: Color::hex(0x3B4354),
    primary: Color::hex(DARK_PRIMARY_RGB),
    on_primary: Color::hex(0x0B152E),
    primary_variant: Color::hex(0x87AAFF),
    primary_container: Color::hex(0x1C2A4A),
    on_primary_container: Color::hex(0xC7DAFF),
    text1: Color::hex(DARK_TEXT1_RGB),
    text2: Color::hex(DARK_TEXT2_RGB),
    text3: Color::hex(DARK_TEXT3_RGB),
    outline: Color::hex(DARK_OUTLINE_RGB),
    outline_hover: Color::hex(0x424B5F),
    divider: Color::hex(0x252B36),
    dim: Color::hex(0x05070B).alpha(0.56),
    success: Color::hex(0x4DD19D),
    success_bg: Color::hex(0x172B26),
    warning: Color::hex(0xF0B44C),
    warning_bg: Color::hex(0x2D2518),
    error: Color::hex(0xF57680),
    error_bg: Color::hex(0x4A252F),
    solar_night: Color::hex(0x252C3B),
    solar_dawn: Color::hex(0x6A5A4D),
    solar_day: Color::hex(0xB59150),
    shadow_card: Color::hex(0x000000).alpha(0.0),
    shadow_l3: Color::hex(0x000000).alpha(0.45),
};

/// Returns a system-color palette when Windows High Contrast mode is active.
/// Returns `None` in standard Light/Dark modes so normal rendering is untouched.
pub fn high_contrast_palette() -> Option<CandyPalette> {
    let hc = crate::theme::contrast::palette()?;
    let bg = color_from_bgr(hc.window_bg);
    let fg = color_from_bgr(hc.text);
    let accent = color_from_bgr(hc.accent);
    let accent_fg = color_from_bgr(hc.danger_text);
    let is_dark =
        ((hc.window_bg & 0xFF) + ((hc.window_bg >> 8) & 0xFF) + ((hc.window_bg >> 16) & 0xFF))
            < 384;
    Some(CandyPalette {
        dark: is_dark,
        l0: bg,
        l1: bg,
        l2: bg,
        l3: bg,
        row_hover: bg,
        row_active: bg,
        menu_hover: bg,
        menu_active: bg,
        primary: accent,
        on_primary: accent_fg,
        primary_variant: accent,
        primary_container: accent,
        on_primary_container: accent_fg,
        text1: fg,
        text2: fg,
        text3: fg,
        outline: fg,
        outline_hover: accent,
        divider: fg,
        dim: Color::hex(0x000000).alpha(0.65),
        success: accent,
        success_bg: bg,
        warning: accent,
        warning_bg: bg,
        error: accent,
        error_bg: bg,
        solar_night: bg,
        solar_dawn: fg,
        solar_day: accent,
        shadow_card: Color::hex(0x000000).alpha(0.0),
        shadow_l3: Color::hex(0x000000).alpha(0.0),
    })
}

pub fn palette(dark: bool) -> CandyPalette {
    if let Some(hc) = high_contrast_palette() {
        return hc;
    }
    if dark { DARK } else { LIGHT }
}

/// High-contrast `(foreground, hover_bg, active_bg)` for semantic danger
/// surfaces (tray menu exit/cancel rows, destructive countdown pills).
/// Keeps every state comfortably above WCAG AA (≥ 5:1 light, ≥ 6.6:1 dark)
/// and avoids muddy red-on-red chromatic vibration in dark mode.
pub fn danger_surface_colors(p: &CandyPalette) -> (Color, Color, Color) {
    if crate::theme::contrast::active() {
        return (p.error, p.error_bg, p.error_bg);
    }
    if p.dark {
        (Color::hex(0xFFB5BB), p.error_bg, Color::hex(0x5C2D39))
    } else {
        (
            Color::hex(0xB5212D),
            p.error_bg,
            p.error_bg.mix(p.error, 0.08),
        )
    }
}

/// CandyKit unified `Decelerate` curve (`cubic-bezier(0.0, 0.0, 0.2, 1.0)`),
/// collapsing cleanly when Windows reduced motion is active.
pub fn decel(seconds: f32, reduced_motion: bool) -> Motion {
    if reduced_motion {
        Motion::new(0.0)
    } else {
        Motion::new(seconds).cubic_bezier(0.0, 0.0, 0.2, 1.0)
    }
}

/// Maps CandyKit v3.0 tokens directly onto `cpui::Theme`.
/// `motion = 0.12` keeps built-in hover/switch crisp (120ms) and reveals
/// (`Segmented`/`Sheet`/`Dialog`/`Collapsible` = `motion * 5/3` = 200ms) snappy.
pub fn build_cpui_theme(dark: bool, reduced_motion: bool) -> Theme {
    let hc = high_contrast_palette();
    let p = hc.unwrap_or(if dark { DARK } else { LIGHT });
    let base = if p.dark {
        Theme::dark()
    } else {
        Theme::light()
    };
    if hc.is_some() {
        return Theme {
            background: p.l0,
            foreground: p.text1,
            surface: p.l0,
            muted: p.l0,
            muted_foreground: p.text1,
            border: p.outline,
            border_strong: p.primary,
            accent: p.primary,
            accent_hover: p.primary,
            accent_active: p.primary,
            accent_foreground: p.on_primary,
            switch_thumb_off: p.text1,
            secondary: p.l0,
            secondary_foreground: p.text1,
            danger: p.primary,
            danger_hover: p.primary,
            danger_active: p.primary,
            danger_foreground: p.on_primary,
            success: p.primary,
            success_foreground: p.on_primary,
            warning: p.primary,
            warning_foreground: p.on_primary,
            ring: p.primary,
            shadow: Color::hex(0x000000).alpha(0.0),
            scrim: p.dim,
            tooltip: p.l0,
            tooltip_foreground: p.text1,
            selection: p.primary,
            font_size: FS_BODY,
            font_size_sm: FS_CTRL,
            font_size_heading: FS_PAGE,
            font_size_title: 20.0,
            radius_sm: R_SM,
            radius: R_CTRL,
            radius_lg: R_MENU,
            control_height_sm: 28.0,
            control_height: 30.0,
            control_height_lg: 36.0,
            row_height: 28.0,
            spacing: 8.0,
            motion: if reduced_motion { 0.0 } else { 0.12 },
            disabled_opacity: 0.55,
            ..base
        };
    }
    Theme {
        background: p.l0,
        foreground: p.text1,
        // Keep `surface < muted < secondary` in dark mode to match cpui's
        // Outline/Ghost/Select hover progression (rest -> brighter hover -> pressed).
        surface: if dark { Color::hex(0x1D212A) } else { p.l3 },
        muted: if dark { Color::hex(0x282E3B) } else { p.l2 },
        muted_foreground: p.text2,
        border: p.outline,
        border_strong: p.outline_hover,
        accent: p.primary,
        accent_hover: if dark {
            Color::hex(0x8CB4FF)
        } else {
            Color::hex(0x1D49BA)
        },
        accent_active: if dark {
            Color::hex(0x578BF2)
        } else {
            Color::hex(0x153A9C)
        },
        accent_foreground: p.on_primary,
        secondary: if dark {
            Color::hex(0x2E3646)
        } else {
            Color::hex(0xE2E8F2)
        },
        secondary_foreground: p.text1,
        danger: p.error,
        danger_hover: if dark {
            Color::hex(0xFF8B94)
        } else {
            Color::hex(0xAE232E)
        },
        danger_active: if dark {
            Color::hex(0xE0606A)
        } else {
            Color::hex(0x961D26)
        },
        danger_foreground: if dark {
            Color::hex(0x26090D)
        } else {
            Color::hex(0xFFFFFF)
        },
        success: p.success,
        success_foreground: if dark {
            Color::hex(0x0B1F17)
        } else {
            Color::hex(0xFFFFFF)
        },
        warning: p.warning,
        warning_foreground: if dark {
            Color::hex(0x1E1608)
        } else {
            Color::hex(0xFFFFFF)
        },
        ring: p.primary.alpha(if dark { 0.42 } else { 0.34 }),
        shadow: p.shadow_l3,
        scrim: p.dim,
        // `cpui` native Tooltip has no border/shadow; use a calm cool-slate
        // floating surface (#2E3646 light / #3B4457 dark) so it immediately
        // reads as a floating tooltip layer without harsh black/white extremes.
        tooltip: if dark {
            Color::hex(0x3B4457)
        } else {
            Color::hex(0x2E3646)
        },
        tooltip_foreground: Color::hex(0xF4F6FA),
        selection: p.primary.alpha(if dark { 0.36 } else { 0.24 }),
        font_size: FS_BODY,
        font_size_sm: FS_CTRL,
        font_size_heading: FS_PAGE,
        font_size_title: 20.0,
        radius_sm: R_SM,
        radius: R_CTRL,
        radius_lg: R_MENU,
        control_height_sm: 28.0,
        control_height: 30.0,
        control_height_lg: 36.0,
        row_height: 28.0,
        spacing: 8.0,
        motion: if reduced_motion { 0.0 } else { 0.12 },
        disabled_opacity: 0.44,
        ..base
    }
}

/// System-native font stack matching Winc (`cpui-render` built-in Windows font
/// tables: `segoeui.ttf` + `msyh.ttc` + `CascadiaMono.ttf` / `consola.ttf`).
/// Sets `cjk_language` for CJK locales so Han glyph variants match the active
/// UI language; English UI leaves `cjk_language` as `None` so Han characters in
/// user paths or process names follow the OS locale.
pub fn candy_fonts(lang: candykit_core::i18n::Lang) -> FontSet {
    let mut fonts = FontSet::default();
    fonts.features.mono = vec![FontFeature::on(*b"zero")];
    fonts.cjk_language = lang.cjk_language().map(Into::into);
    fonts
}

/// Built-in `cpui::Locale` configured for 24-hour `HH:MM` clock across all 5 locales.
pub fn candy_locale(lang: candykit_core::i18n::Lang) -> Locale {
    let mut locale = match lang {
        candykit_core::i18n::Lang::En => Locale::en(),
        candykit_core::i18n::Lang::ZhCn => Locale::zh_cn(),
        candykit_core::i18n::Lang::ZhTw => Locale::zh_tw(),
        candykit_core::i18n::Lang::Ja => Locale::ja(),
        candykit_core::i18n::Lang::Ko => Locale::ko(),
    };
    locale.twelve_hour_clock = false;
    locale
}
