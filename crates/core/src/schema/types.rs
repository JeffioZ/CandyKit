//! Strongly-typed configuration enums replacing raw stringly-typed settings.

use candypack::CandyPack;

/// Defines a `Copy + Default + CandyPack` snake_case string-backed enum with
/// `as_str`, `from_str_lossy`, and `Display` implemented from one table.
macro_rules! define_str_enum {
    (
        pub enum $name:ident {
            $(
                $(#[$vmeta:meta])*
                $variant:ident => $wire:literal,
            )+
        }
    ) => {
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, CandyPack)]
        #[pack(rename_all = "snake_case")]
        pub enum $name {
            $(
                $(#[$vmeta])*
                $variant,
            )+
        }

        impl $name {
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire,)+
                }
            }

            pub fn from_str_lossy(s: &str) -> Self {
                match s {
                    $($wire => Self::$variant,)+
                    _ => Self::default(),
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, CandyPack)]
pub enum Language {
    #[default]
    #[pack(rename = "auto")]
    Auto,
    #[pack(rename = "en")]
    En,
    #[pack(rename = "zh-CN")]
    ZhCn,
    #[pack(rename = "zh-TW")]
    ZhTw,
    #[pack(rename = "ja")]
    Ja,
    #[pack(rename = "ko")]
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

impl std::fmt::Display for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

define_str_enum! {
    pub enum SystemAction {
        #[default]
        Sleep => "sleep",
        Hibernate => "hibernate",
        Shutdown => "shutdown",
        Lock => "lock",
        Restart => "restart",
        ScreenOff => "screen_off",
        Logoff => "logoff",
    }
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
}

define_str_enum! {
    pub enum ThemeMode {
        Fixed => "fixed",
        #[default]
        Sunrise => "sunrise",
    }
}

define_str_enum! {
    pub enum KeyHudFilter {
        #[default]
        Hotkey => "hotkey",
        All => "all",
    }
}

define_str_enum! {
    pub enum HudStyle {
        #[default]
        Capsule => "capsule",
        Elevated => "elevated",
        Flat => "flat",
        Mechanical => "mechanical",
    }
}

define_str_enum! {
    pub enum HudAnimation {
        #[default]
        Slide => "slide",
        Pop => "pop",
        Fade => "fade",
    }
}

define_str_enum! {
    pub enum HudSize {
        Sm => "sm",
        #[default]
        Md => "md",
        Lg => "lg",
    }
}

define_str_enum! {
    pub enum HudAnchor {
        Tl => "tl",
        Tc => "tc",
        Tr => "tr",
        Ml => "ml",
        Mc => "mc",
        Mr => "mr",
        Bl => "bl",
        #[default]
        Bc => "bc",
        Br => "br",
    }
}

define_str_enum! {
    pub enum HudMonitor {
        #[default]
        Active => "active",
        Cursor => "cursor",
        Primary => "primary",
    }
}

define_str_enum! {
    pub enum FindMouseTrigger {
        #[default]
        Ctrl => "ctrl",
        Shake => "shake",
        Both => "both",
    }
}

define_str_enum! {
    pub enum CopyQuote {
        #[default]
        Auto => "auto",
        Always => "always",
        None => "none",
    }
}

define_str_enum! {
    pub enum CopySeparator {
        #[default]
        Newline => "newline",
        Space => "space",
    }
}
