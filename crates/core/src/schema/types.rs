//! Strongly-typed configuration enums replacing raw stringly-typed settings.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "en")]
    En,
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "zh-TW")]
    ZhTw,
    #[serde(rename = "ja")]
    Ja,
    #[serde(rename = "ko")]
    Ko,
}

impl Language {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::En => "en",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::Ja => "ja",
            Self::Ko => "ko",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "en" => Self::En,
            "zh-CN" => Self::ZhCn,
            "zh-TW" => Self::ZhTw,
            "ja" => Self::Ja,
            "ko" => Self::Ko,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemAction {
    #[default]
    Sleep,
    Hibernate,
    Shutdown,
    Lock,
    Restart,
    ScreenOff,
    Logoff,
}

impl SystemAction {
    pub const ALL: [Self; 7] = [
        Self::Sleep,
        Self::Hibernate,
        Self::ScreenOff,
        Self::Lock,
        Self::Shutdown,
        Self::Restart,
        Self::Logoff,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sleep => "sleep",
            Self::Hibernate => "hibernate",
            Self::Shutdown => "shutdown",
            Self::Lock => "lock",
            Self::Restart => "restart",
            Self::ScreenOff => "screen_off",
            Self::Logoff => "logoff",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "hibernate" => Self::Hibernate,
            "shutdown" => Self::Shutdown,
            "lock" => Self::Lock,
            "restart" => Self::Restart,
            "screen_off" => Self::ScreenOff,
            "logoff" => Self::Logoff,
            _ => Self::Sleep,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    Fixed,
    #[default]
    Sunrise,
}

impl ThemeMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Sunrise => "sunrise",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "fixed" => Self::Fixed,
            _ => Self::Sunrise,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyHudFilter {
    #[default]
    Hotkey,
    All,
}

impl KeyHudFilter {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hotkey => "hotkey",
            Self::All => "all",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "all" => Self::All,
            _ => Self::Hotkey,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudStyle {
    #[default]
    Capsule,
    Elevated,
    Flat,
    Mechanical,
}

impl HudStyle {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Capsule => "capsule",
            Self::Elevated => "elevated",
            Self::Flat => "flat",
            Self::Mechanical => "mechanical",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "elevated" => Self::Elevated,
            "flat" => Self::Flat,
            "mechanical" => Self::Mechanical,
            _ => Self::Capsule,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudAnimation {
    #[default]
    Slide,
    Pop,
    Fade,
}

impl HudAnimation {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Slide => "slide",
            Self::Pop => "pop",
            Self::Fade => "fade",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "pop" => Self::Pop,
            "fade" => Self::Fade,
            _ => Self::Slide,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudSize {
    Sm,
    #[default]
    Md,
    Lg,
}

impl HudSize {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "sm" => Self::Sm,
            "lg" => Self::Lg,
            _ => Self::Md,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudAnchor {
    Tl,
    Tc,
    Tr,
    Ml,
    Mc,
    Mr,
    Bl,
    #[default]
    Bc,
    Br,
}

impl HudAnchor {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tl => "tl",
            Self::Tc => "tc",
            Self::Tr => "tr",
            Self::Ml => "ml",
            Self::Mc => "mc",
            Self::Mr => "mr",
            Self::Bl => "bl",
            Self::Bc => "bc",
            Self::Br => "br",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "tl" => Self::Tl,
            "tc" => Self::Tc,
            "tr" => Self::Tr,
            "ml" => Self::Ml,
            "mc" => Self::Mc,
            "mr" => Self::Mr,
            "bl" => Self::Bl,
            "br" => Self::Br,
            _ => Self::Bc,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudMonitor {
    #[default]
    Active,
    Cursor,
    Primary,
}

impl HudMonitor {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Cursor => "cursor",
            Self::Primary => "primary",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "cursor" => Self::Cursor,
            "primary" => Self::Primary,
            _ => Self::Active,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindMouseTrigger {
    #[default]
    Ctrl,
    Shake,
    Both,
}

impl FindMouseTrigger {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ctrl => "ctrl",
            Self::Shake => "shake",
            Self::Both => "both",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "shake" => Self::Shake,
            "both" => Self::Both,
            _ => Self::Ctrl,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyQuote {
    #[default]
    Auto,
    Always,
    None,
}

impl CopyQuote {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Always => "always",
            Self::None => "none",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "always" => Self::Always,
            "none" => Self::None,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopySeparator {
    #[default]
    Newline,
    Space,
}

impl CopySeparator {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Newline => "newline",
            Self::Space => "space",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "space" => Self::Space,
            _ => Self::Newline,
        }
    }
}

macro_rules! impl_display_as_str {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl std::fmt::Display for $ty {
                fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str(self.as_str())
                }
            }
        )+
    };
}

impl_display_as_str!(
    Language,
    SystemAction,
    ThemeMode,
    KeyHudFilter,
    HudStyle,
    HudAnimation,
    HudSize,
    HudAnchor,
    HudMonitor,
    FindMouseTrigger,
    CopyQuote,
    CopySeparator,
);
