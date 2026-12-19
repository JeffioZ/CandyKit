//! Data-driven feature & future-plugin registry.
//!
//! Replaces hardcoded page enums and cross-module coupling with a uniform
//! `ModuleId` + `FeatureMeta` registry and a controlled `HostApi` surface.

use std::borrow::Cow;
use std::path::PathBuf;

use candykit_core::i18n::{self, Lang, MsgKey};
use candykit_core::schema::AppConfig;
use cpui::IconName;

use crate::ui::state::ToastKind;

/// Stable module identifier (`"home"`, `"power"`, `"ctx"`, or dynamic plugin IDs).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModuleId(pub Cow<'static, str>);

impl ModuleId {
    pub const HOME: Self = Self(Cow::Borrowed("home"));
    pub const POWER: Self = Self(Cow::Borrowed("power"));
    pub const AUTO: Self = Self(Cow::Borrowed("auto"));
    pub const THEME: Self = Self(Cow::Borrowed("theme"));
    pub const HUD: Self = Self(Cow::Borrowed("hud"));
    pub const STARTUP: Self = Self(Cow::Borrowed("startup"));
    pub const CTX: Self = Self(Cow::Borrowed("ctx"));
    pub const MONITOR: Self = Self(Cow::Borrowed("monitor"));
    pub const SETTINGS: Self = Self(Cow::Borrowed("settings"));

    #[allow(dead_code)] // Reserved for future dynamic plugins
    pub fn dynamic(id: impl Into<String>) -> Self {
        Self(Cow::Owned(id.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FeatureCategory {
    Overview,
    PowerAndAuto,
    Appearance,
    SystemTools,
    #[allow(dead_code)] // Reserved for future plugin category
    Plugins,
    Preferences,
}

impl FeatureCategory {
    pub const fn label_key(self) -> Option<MsgKey> {
        match self {
            Self::Overview | Self::Preferences => None,
            Self::PowerAndAuto => Some(MsgKey::NavGroupPowerAuto),
            Self::Appearance => Some(MsgKey::NavGroupAppearance),
            Self::SystemTools => Some(MsgKey::NavGroupSystem),
            Self::Plugins => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleLabel {
    /// Zero-allocation compile-time-verified i18n key for built-in modules.
    Key(MsgKey),
    /// Dynamic display name for external/runtime-loaded plugins.
    #[allow(dead_code)]
    Static(String),
}

impl ModuleLabel {
    pub fn resolve(&self, lang: Lang) -> &str {
        match self {
            Self::Key(key) => i18n::get(lang, *key),
            Self::Static(text) => text.as_str(),
        }
    }
}

/// Declarative descriptor used by the navigation rail, command palette, and
/// plugin manager.
#[derive(Debug, Clone)]
pub struct FeatureMeta {
    pub id: ModuleId,
    pub category: FeatureCategory,
    pub label: ModuleLabel,
    pub icon: IconName,
    pub has_page: bool,
    pub order: u16,
    #[allow(dead_code)] // Reserved for plugin manager UI
    pub is_plugin: bool,
}

/// Controlled host capability surface exposed to built-in modules and future
/// plugin adapters (IPC / WASM / script).
#[allow(dead_code)]
pub trait HostApi: Send + Sync {
    fn config_snapshot(&self) -> AppConfig;
    fn module_data_dir(&self, module_id: &str) -> PathBuf;
    fn notify_toast(&self, kind: ToastKind, message: String);
    fn publish_module_message(&self, target_module: &str, kind: &str, payload: String);
}

/// Central registry of all active built-in modules and dynamically loaded plugins.
#[derive(Default)]
pub struct FeatureRegistry {
    modules: Vec<FeatureMeta>,
}

impl FeatureRegistry {
    pub fn new() -> Self {
        Self {
            modules: Vec::new(),
        }
    }

    /// Creates the default registry populated with CandyKit's 8 built-in modules.
    pub fn with_builtins() -> Self {
        let mut reg = Self::new();
        reg.register(FeatureMeta {
            id: ModuleId::HOME,
            category: FeatureCategory::Overview,
            label: ModuleLabel::Key(MsgKey::NavHome),
            icon: IconName::Modules,
            has_page: true,
            order: 10,
            is_plugin: false,
        });
        reg.register(FeatureMeta {
            id: ModuleId::POWER,
            category: FeatureCategory::PowerAndAuto,
            label: ModuleLabel::Key(MsgKey::PagePower),
            icon: IconName::Zap,
            has_page: true,
            order: 20,
            is_plugin: false,
        });
        reg.register(FeatureMeta {
            id: ModuleId::AUTO,
            category: FeatureCategory::PowerAndAuto,
            label: ModuleLabel::Key(MsgKey::PageAuto),
            icon: IconName::Repeat,
            has_page: true,
            order: 30,
            is_plugin: false,
        });
        reg.register(FeatureMeta {
            id: ModuleId::THEME,
            category: FeatureCategory::Appearance,
            label: ModuleLabel::Key(MsgKey::PageTheme),
            icon: IconName::Contrast,
            has_page: true,
            order: 40,
            is_plugin: false,
        });
        reg.register(FeatureMeta {
            id: ModuleId::HUD,
            category: FeatureCategory::Appearance,
            label: ModuleLabel::Key(MsgKey::PageHud),
            icon: IconName::Keyboard,
            has_page: true,
            order: 50,
            is_plugin: false,
        });
        reg.register(FeatureMeta {
            id: ModuleId::STARTUP,
            category: FeatureCategory::SystemTools,
            label: ModuleLabel::Key(MsgKey::PageStartup),
            icon: IconName::Rocket,
            has_page: true,
            order: 60,
            is_plugin: false,
        });
        reg.register(FeatureMeta {
            id: ModuleId::CTX,
            category: FeatureCategory::SystemTools,
            label: ModuleLabel::Key(MsgKey::PageCtx),
            icon: IconName::Menu,
            has_page: true,
            order: 70,
            is_plugin: false,
        });
        reg.register(FeatureMeta {
            id: ModuleId::MONITOR,
            category: FeatureCategory::SystemTools,
            label: ModuleLabel::Key(MsgKey::PageMonitor),
            icon: IconName::Download,
            has_page: true,
            order: 80,
            is_plugin: false,
        });
        reg.register(FeatureMeta {
            id: ModuleId::SETTINGS,
            category: FeatureCategory::Preferences,
            label: ModuleLabel::Key(MsgKey::PageSettings),
            icon: IconName::Gear,
            has_page: true,
            order: 100,
            is_plugin: false,
        });
        reg
    }

    pub fn register(&mut self, meta: FeatureMeta) {
        if let Some(slot) = self.modules.iter_mut().find(|m| m.id == meta.id) {
            *slot = meta;
        } else {
            self.modules.push(meta);
        }
        self.modules.sort_by_key(|m| (m.order, m.id.clone()));
    }

    pub fn iter(&self) -> impl Iterator<Item = &FeatureMeta> {
        self.modules.iter()
    }

    #[allow(dead_code)] // Reserved for dynamic module lookup
    pub fn find(&self, id: &ModuleId) -> Option<&FeatureMeta> {
        self.modules.iter().find(|m| &m.id == id)
    }
}
