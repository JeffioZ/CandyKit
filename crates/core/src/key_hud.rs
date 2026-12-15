//! Pure data tables and helpers for Screen HUD (Keystroke HUD + unified Lock Key HUD).
//!
//! Kept free of Win32/UI dependencies so upstream Keyviz-aligned label mappings,
//! style presets, and hotkey parsing stay easy to sync and unit-test.

pub const FILTER_HOTKEY: &str = "hotkey";
pub const FILTER_ALL: &str = "all";

pub const STYLE_CAPSULE: &str = "capsule";
pub const STYLE_ELEVATED: &str = "elevated";
pub const STYLE_FLAT: &str = "flat";
pub const STYLE_MECHANICAL: &str = "mechanical";

pub const ANIM_SLIDE: &str = "slide";
pub const ANIM_POP: &str = "pop";
pub const ANIM_FADE: &str = "fade";

pub const SIZE_SM: &str = "sm";
pub const SIZE_MD: &str = "md";
pub const SIZE_LG: &str = "lg";

pub const ANCHOR_TL: &str = "tl";
pub const ANCHOR_TC: &str = "tc";
pub const ANCHOR_TR: &str = "tr";
pub const ANCHOR_ML: &str = "ml";
pub const ANCHOR_MC: &str = "mc";
pub const ANCHOR_MR: &str = "mr";
pub const ANCHOR_BL: &str = "bl";
pub const ANCHOR_BC: &str = "bc";
pub const ANCHOR_BR: &str = "br";

pub const MONITOR_ACTIVE: &str = "active";
pub const MONITOR_CURSOR: &str = "cursor";
pub const MONITOR_PRIMARY: &str = "primary";

pub const MAX_HISTORY_MIN: i32 = 1;
pub const MAX_HISTORY_MAX: i32 = 4;
pub const DURATION_MS_MIN: i32 = 800;
pub const DURATION_MS_MAX: i32 = 4000;

/// Suggested global toggle hotkey presets (default is empty = unbound so
/// CandyKit never hijacks VS Code / browser shortcuts on fresh install).
pub const HOTKEY_PRESETS: [&str; 4] = ["", "Ctrl+Alt+K", "Win+Shift+K", "Alt+Shift+K"];

pub fn valid_filter(s: &str) -> bool {
    matches!(s, FILTER_HOTKEY | FILTER_ALL)
}

pub fn valid_style(s: &str) -> bool {
    matches!(
        s,
        STYLE_CAPSULE | STYLE_ELEVATED | STYLE_FLAT | STYLE_MECHANICAL
    )
}

pub fn valid_anim(s: &str) -> bool {
    matches!(s, ANIM_SLIDE | ANIM_POP | ANIM_FADE)
}

pub fn valid_size(s: &str) -> bool {
    matches!(s, SIZE_SM | SIZE_MD | SIZE_LG)
}

pub fn valid_anchor(s: &str) -> bool {
    matches!(
        s,
        ANCHOR_TL
            | ANCHOR_TC
            | ANCHOR_TR
            | ANCHOR_ML
            | ANCHOR_MC
            | ANCHOR_MR
            | ANCHOR_BL
            | ANCHOR_BC
            | ANCHOR_BR
    )
}

pub fn valid_monitor(s: &str) -> bool {
    matches!(s, MONITOR_ACTIVE | MONITOR_CURSOR | MONITOR_PRIMARY)
}

/// Returns `(row, col)` in `0..=2` for a 9-grid anchor token.
pub fn anchor_grid(anchor: &str) -> (u8, u8) {
    match anchor {
        ANCHOR_TL => (0, 0),
        ANCHOR_TC => (0, 1),
        ANCHOR_TR => (0, 2),
        ANCHOR_ML => (1, 0),
        ANCHOR_MC => (1, 1),
        ANCHOR_MR => (1, 2),
        ANCHOR_BL => (2, 0),
        ANCHOR_BR => (2, 2),
        _ => (2, 1),
    }
}

/// Modifier bitmask matching Win32 `RegisterHotKey` `MOD_*` flags.
pub const MOD_BIT_ALT: u32 = 0x0001;
pub const MOD_BIT_CONTROL: u32 = 0x0002;
pub const MOD_BIT_SHIFT: u32 = 0x0004;
pub const MOD_BIT_WIN: u32 = 0x0008;

/// Parses a compact hotkey spec like `"Ctrl+Alt+K"` or `"Win+Shift+F9"` into
/// `(win32_mod_bits, vk)`. Empty string returns `None` (unbound).
pub fn parse_hotkey_spec(spec: &str) -> Option<(u32, u16)> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut mods = 0u32;
    let mut key_vk: Option<u16> = None;
    for part in trimmed.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= MOD_BIT_CONTROL,
            "alt" => mods |= MOD_BIT_ALT,
            "shift" => mods |= MOD_BIT_SHIFT,
            "win" | "super" => mods |= MOD_BIT_WIN,
            other => {
                if key_vk.is_some() {
                    return None;
                }
                key_vk = parse_key_name_vk(other);
                key_vk?;
            }
        }
    }
    // Require at least one modifier so a bare letter never becomes a global hotkey.
    if mods == 0 {
        return None;
    }
    key_vk.map(|vk| (mods, vk))
}

fn parse_key_name_vk(name: &str) -> Option<u16> {
    if name.len() == 1 {
        let b = name.as_bytes()[0].to_ascii_uppercase();
        if b.is_ascii_uppercase() || b.is_ascii_digit() {
            return Some(u16::from(b));
        }
    }
    if let Some(rest) = name.strip_prefix('f')
        && let Ok(n) = rest.parse::<u16>()
        && (1..=12).contains(&n)
    {
        return Some(0x70 + n - 1);
    }
    None
}

/// Returns true for Win32 virtual-key codes representing modifier keys.
pub fn is_modifier_vk(vk: u16) -> bool {
    matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

/// Returns true for Caps Lock, Num Lock, or Scroll Lock.
pub fn is_lock_vk(vk: u16) -> bool {
    matches!(vk, 0x14 | 0x90 | 0x91)
}

/// Returns true for standalone navigation/action/function keys that remain
/// useful to display even in `"hotkey"` (shortcut-only) filter mode.
pub fn is_standalone_hotkey_vk(vk: u16) -> bool {
    matches!(
        vk,
        0x08 // Backspace
            | 0x09 // Tab
            | 0x0D // Enter
            | 0x1B // Esc
            | 0x2C // PrintScreen
            | 0x2D // Insert
            | 0x2E // Delete
            | 0x70..=0x87 // F1..F24
    )
}

/// Maps a Win32 virtual-key code to a human-readable keycap label.
/// Returns `None` for modifier keys (handled separately) or unmapped codes.
pub fn vk_to_label(vk: u16, icon_symbols: bool) -> Option<String> {
    if is_modifier_vk(vk) {
        return None;
    }
    let s = match vk {
        0x08 => {
            if icon_symbols {
                "← Backspace"
            } else {
                "Backspace"
            }
        }
        0x09 => {
            if icon_symbols {
                "→ Tab"
            } else {
                "Tab"
            }
        }
        0x0D => {
            if icon_symbols {
                "↵ Enter"
            } else {
                "Enter"
            }
        }
        0x13 => "Pause",
        0x14 => "Caps Lock",
        0x1B => "Esc",
        0x20 => "Space",
        0x21 => "PgUp",
        0x22 => "PgDn",
        0x23 => "End",
        0x24 => "Home",
        0x25 => {
            if icon_symbols {
                "←"
            } else {
                "Left"
            }
        }
        0x26 => {
            if icon_symbols {
                "↑"
            } else {
                "Up"
            }
        }
        0x27 => {
            if icon_symbols {
                "→"
            } else {
                "Right"
            }
        }
        0x28 => {
            if icon_symbols {
                "↓"
            } else {
                "Down"
            }
        }
        0x2C => "PrtSc",
        0x2D => "Ins",
        0x2E => "Del",
        0x30..=0x39 => return Some(((vk as u8) as char).to_string()),
        0x41..=0x5A => return Some(((vk as u8) as char).to_string()),
        0x60..=0x69 => return Some(format!("Num {}", vk - 0x60)),
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num -",
        0x6E => "Num .",
        0x6F => "Num /",
        0x70..=0x87 => return Some(format!("F{}", vk - 0x70 + 1)),
        0x90 => "Num Lock",
        0x91 => "Scroll Lock",
        0xAD => "Mute",
        0xAE => "Vol-",
        0xAF => "Vol+",
        0xB0 => "Next",
        0xB1 => "Prev",
        0xB3 => "Play",
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        _ => return None,
    };
    Some(s.to_string())
}

/// Formats modifier label with optional icon symbol.
pub fn modifier_label(mod_bit: u32, icon_symbols: bool) -> &'static str {
    match mod_bit {
        MOD_BIT_CONTROL => "Ctrl",
        MOD_BIT_WIN => "Win",
        MOD_BIT_ALT => "Alt",
        MOD_BIT_SHIFT => {
            if icon_symbols {
                "↑ Shift"
            } else {
                "Shift"
            }
        }
        _ => "",
    }
}
