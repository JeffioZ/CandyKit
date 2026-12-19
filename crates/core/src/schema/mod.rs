//! CandyKit v4 strongly-typed sectioned configuration schema.
//!
//! Designed for long-term extensibility:
//! - Every core domain owns an isolated config section (`[app]`, `[power]`,
//!   `[idle]`, `[automation]`, `[theme]`, `[hud]`, `[ctx]`).
//! - Future modules and external plugins can store arbitrary typed settings in
//!   `[extensions.<module_id>]` without touching core schema definitions.

pub mod migrate_v3;
pub mod state;
pub mod store;
pub mod types;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::automation::{self, Rule};
use crate::ctx_menu::CtxRule;
use crate::key_hud;
pub use state::{AppState, load_state, save_state};
pub use store::{LoadedConfig, load_config, save_config, serialize_config};
pub use types::*;

pub const SCHEMA_VERSION: u32 = 1;

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub app: AppSection,
    pub power: PowerSection,
    pub idle: IdleSection,
    pub automation: AutomationSection,
    pub theme: ThemeSection,
    pub hud: HudSection,
    pub ctx: CtxSection,
    /// Open extension table for future built-in modules and external plugins,
    /// keyed by `module_id`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, toml::Value>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            app: AppSection::default(),
            power: PowerSection::default(),
            idle: IdleSection::default(),
            automation: AutomationSection::default(),
            theme: ThemeSection::default(),
            hud: HudSection::default(),
            ctx: CtxSection::default(),
            extensions: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSection {
    pub language: Language,
    pub logging: bool,
    #[serde(default = "default_true")]
    pub update_check: bool,
    pub hotkeys_enabled: bool,
}

impl Default for AppSection {
    fn default() -> Self {
        Self {
            language: Language::Auto,
            logging: false,
            update_check: true,
            hotkeys_enabled: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerSection {
    pub stay_awake: bool,
    pub keep_screen_on: bool,
    pub allow_on_battery: bool,
    pub battery_threshold: i32,
    pub pause_on_lock: bool,
}

impl Default for PowerSection {
    fn default() -> Self {
        Self {
            stay_awake: false,
            keep_screen_on: false,
            allow_on_battery: false,
            battery_threshold: 20,
            pause_on_lock: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IdleSection {
    pub enabled: bool,
    pub timeout_minutes: i32,
    pub action: SystemAction,
    pub warning_seconds: i32,
    pub enhanced_monitor: bool,
    #[serde(default = "default_true")]
    pub pause_fullscreen: bool,
}

impl Default for IdleSection {
    fn default() -> Self {
        Self {
            enabled: false,
            timeout_minutes: 30,
            action: SystemAction::Sleep,
            warning_seconds: 30,
            enhanced_monitor: false,
            pause_fullscreen: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationSection {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
}

impl Default for AutomationSection {
    fn default() -> Self {
        Self {
            enabled: true,
            rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeSection {
    pub enabled: bool,
    pub mode: ThemeMode,
    pub light_time: String,
    pub dark_time: String,
    pub ip_location: bool,
    pub dark_on_battery: bool,
    #[serde(default = "default_true")]
    pub skip_fullscreen: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub light_wallpaper: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dark_wallpaper: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wallpapers: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub light_cursor_scheme: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dark_cursor_scheme: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub restore_wallpaper: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub restore_cursor: String,
}

impl Default for ThemeSection {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: ThemeMode::Sunrise,
            light_time: "07:00".to_string(),
            dark_time: "19:00".to_string(),
            ip_location: false,
            dark_on_battery: false,
            skip_fullscreen: true,
            light_wallpaper: String::new(),
            dark_wallpaper: String::new(),
            wallpapers: Vec::new(),
            light_cursor_scheme: String::new(),
            dark_cursor_scheme: String::new(),
            restore_wallpaper: String::new(),
            restore_cursor: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HudSection {
    pub style: HudStyle,
    pub animation: HudAnimation,
    pub size: HudSize,
    pub anchor: HudAnchor,
    pub monitor: HudMonitor,
    pub lock_keys: LockKeysConfig,
    pub key_cast: KeyCastConfig,
    pub find_mouse: FindMouseConfig,
}

impl Default for HudSection {
    fn default() -> Self {
        Self {
            style: HudStyle::Capsule,
            animation: HudAnimation::Slide,
            size: HudSize::Md,
            anchor: HudAnchor::Bc,
            monitor: HudMonitor::Active,
            lock_keys: LockKeysConfig::default(),
            key_cast: KeyCastConfig::default(),
            find_mouse: FindMouseConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LockKeysConfig {
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub caps: bool,
    #[serde(default = "default_true")]
    pub num: bool,
    #[serde(default = "default_true")]
    pub scroll: bool,
    #[serde(default = "default_true")]
    pub skip_fullscreen: bool,
}

impl Default for LockKeysConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            caps: true,
            num: true,
            scroll: true,
            skip_fullscreen: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyCastConfig {
    pub enabled: bool,
    pub filter: KeyHudFilter,
    #[serde(default = "default_true")]
    pub mod_accent: bool,
    #[serde(default = "default_true")]
    pub icon_symbols: bool,
    #[serde(default = "default_true")]
    pub mouse_combo: bool,
    pub max_history: i32,
    pub duration_ms: i32,
    #[serde(default = "default_true")]
    pub password_safe: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hotkey: String,
}

impl Default for KeyCastConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            filter: KeyHudFilter::Hotkey,
            mod_accent: true,
            icon_symbols: true,
            mouse_combo: true,
            max_history: 2,
            duration_ms: 1600,
            password_safe: true,
            hotkey: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FindMouseConfig {
    pub enabled: bool,
    pub trigger: FindMouseTrigger,
    pub size: HudSize,
    #[serde(default = "default_true")]
    pub skip_fullscreen: bool,
}

impl Default for FindMouseConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            trigger: FindMouseTrigger::Ctrl,
            size: HudSize::Md,
            skip_fullscreen: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CtxSection {
    pub enabled: bool,
    pub win11_classic: bool,
    pub rules_submenu: bool,
    #[serde(default = "default_true")]
    pub grouped: bool,
    pub copy: CopyPathConfig,
    pub enhance: CtxEnhanceConfig,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<CtxRule>,
}

impl Default for CtxSection {
    fn default() -> Self {
        Self {
            enabled: false,
            win11_classic: false,
            rules_submenu: false,
            grouped: true,
            copy: CopyPathConfig::default(),
            enhance: CtxEnhanceConfig::default(),
            rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CopyPathConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub quote: CopyQuote,
    pub separator: CopySeparator,
}

impl Default for CopyPathConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            quote: CopyQuote::Auto,
            separator: CopySeparator::Newline,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CtxEnhanceConfig {
    pub copy_content: bool,
    pub file_hash: bool,
    pub perm_delete: bool,
    pub open_terminal: bool,
    pub open_admin_terminal: bool,
    pub take_ownership: bool,
    pub toggle_hidden: bool,
    pub reg_dll: bool,
    pub unblock: bool,
    pub copy_tree: bool,
    pub tree_dirs_only: bool,
    pub tree_max_depth: i32,
    #[serde(default = "default_true")]
    pub tree_ignore_noise: bool,
}

impl Default for CtxEnhanceConfig {
    fn default() -> Self {
        Self {
            copy_content: false,
            file_hash: false,
            perm_delete: false,
            open_terminal: false,
            open_admin_terminal: false,
            take_ownership: false,
            toggle_hidden: false,
            reg_dll: false,
            unblock: false,
            copy_tree: false,
            tree_dirs_only: false,
            tree_max_depth: 4,
            tree_ignore_noise: true,
        }
    }
}

impl AppConfig {
    /// Clamps numeric bounds and resets invalid time/hotkey strings to safe defaults.
    pub fn sanitized(mut self) -> Self {
        self.schema_version = SCHEMA_VERSION;
        self.power.battery_threshold = self.power.battery_threshold.clamp(0, 100);
        self.idle.timeout_minutes = self
            .idle
            .timeout_minutes
            .clamp(1, automation::MAX_IDLE_MINUTES);
        self.idle.warning_seconds = self
            .idle
            .warning_seconds
            .clamp(automation::MIN_WARNING_SECONDS, 3600);
        if !automation::valid_hhmm(&self.theme.light_time) {
            self.theme.light_time = "07:00".into();
        }
        if !automation::valid_hhmm(&self.theme.dark_time) {
            self.theme.dark_time = "19:00".into();
        }
        self.hud.key_cast.max_history = self
            .hud
            .key_cast
            .max_history
            .clamp(key_hud::MAX_HISTORY_MIN, key_hud::MAX_HISTORY_MAX);
        self.hud.key_cast.duration_ms = self
            .hud
            .key_cast
            .duration_ms
            .clamp(key_hud::DURATION_MS_MIN, key_hud::DURATION_MS_MAX);
        if !self.hud.key_cast.hotkey.is_empty()
            && key_hud::parse_hotkey_spec(&self.hud.key_cast.hotkey).is_none()
        {
            self.hud.key_cast.hotkey.clear();
        }
        if !matches!(self.ctx.enhance.tree_max_depth, 0 | 2 | 3 | 4 | 6) {
            self.ctx.enhance.tree_max_depth = 4;
        }
        self
    }

    /// Reads a strongly-typed extension config block for a future module or plugin.
    pub fn extension<T>(&self, module_id: &str) -> Option<T>
    where
        T: for<'de> Deserialize<'de>,
    {
        self.extensions
            .get(module_id)
            .and_then(|val| val.clone().try_into().ok())
    }

    /// Writes a strongly-typed extension config block for a future module or plugin.
    pub fn set_extension<T: Serialize>(&mut self, module_id: impl Into<String>, value: &T) {
        if let Ok(toml_val) = toml::Value::try_from(value) {
            self.extensions.insert(module_id.into(), toml_val);
        }
    }

    /// Projects the sectioned v4 schema into the flat `config::Config` view used
    /// by existing UI/runtime readers.
    pub fn to_flat(&self) -> crate::config::Config {
        crate::config::Config {
            language: self.app.language.as_str().to_string(),
            logging_enabled: self.app.logging,
            nosleep_enabled: self.power.stay_awake,
            keep_screen_on: self.power.keep_screen_on,
            nosleep_on_battery: self.power.allow_on_battery,
            nosleep_battery_threshold: self.power.battery_threshold,
            nosleep_pause_on_lock: self.power.pause_on_lock,
            idle_enabled: self.idle.enabled,
            idle_timeout_minutes: self.idle.timeout_minutes,
            idle_action: self.idle.action.as_str().to_string(),
            idle_warning_seconds: self.idle.warning_seconds,
            idle_enhanced_monitor: self.idle.enhanced_monitor,
            idle_pause_fullscreen: self.idle.pause_fullscreen,
            automation_enabled: self.automation.enabled,
            hotkeys_enabled: self.app.hotkeys_enabled,
            lock_keys_enabled: self.hud.lock_keys.enabled,
            lock_keys_caps_enabled: self.hud.lock_keys.caps,
            lock_keys_num_enabled: self.hud.lock_keys.num,
            lock_keys_scroll_enabled: self.hud.lock_keys.scroll,
            lock_keys_skip_fullscreen: self.hud.lock_keys.skip_fullscreen,
            key_hud_enabled: self.hud.key_cast.enabled,
            key_hud_filter: self.hud.key_cast.filter.as_str().to_string(),
            key_hud_mod_accent: self.hud.key_cast.mod_accent,
            key_hud_icon_symbols: self.hud.key_cast.icon_symbols,
            key_hud_mouse_combo: self.hud.key_cast.mouse_combo,
            key_hud_max_history: self.hud.key_cast.max_history,
            key_hud_duration_ms: self.hud.key_cast.duration_ms,
            key_hud_password_safe: self.hud.key_cast.password_safe,
            key_hud_hotkey: self.hud.key_cast.hotkey.clone(),
            hud_style: self.hud.style.as_str().to_string(),
            hud_animation: self.hud.animation.as_str().to_string(),
            hud_size: self.hud.size.as_str().to_string(),
            hud_anchor: self.hud.anchor.as_str().to_string(),
            hud_monitor: self.hud.monitor.as_str().to_string(),
            ctx_enh_copy_content: self.ctx.enhance.copy_content,
            ctx_enh_file_hash: self.ctx.enhance.file_hash,
            ctx_enh_perm_delete: self.ctx.enhance.perm_delete,
            ctx_enh_open_terminal: self.ctx.enhance.open_terminal,
            ctx_enh_open_admin_terminal: self.ctx.enhance.open_admin_terminal,
            ctx_enh_take_ownership: self.ctx.enhance.take_ownership,
            ctx_enh_toggle_hidden: self.ctx.enhance.toggle_hidden,
            ctx_enh_reg_dll: self.ctx.enhance.reg_dll,
            ctx_enh_unblock: self.ctx.enhance.unblock,
            ctx_enh_copy_tree: self.ctx.enhance.copy_tree,
            ctx_enh_tree_dirs_only: self.ctx.enhance.tree_dirs_only,
            ctx_enh_tree_max_depth: self.ctx.enhance.tree_max_depth,
            ctx_enh_tree_ignore_noise: self.ctx.enhance.tree_ignore_noise,
            find_mouse_enabled: self.hud.find_mouse.enabled,
            find_mouse_trigger: self.hud.find_mouse.trigger.as_str().to_string(),
            find_mouse_size: self.hud.find_mouse.size.as_str().to_string(),
            find_mouse_skip_fullscreen: self.hud.find_mouse.skip_fullscreen,
            theme_switch_enabled: self.theme.enabled,
            theme_mode: self.theme.mode.as_str().to_string(),
            theme_light_time: self.theme.light_time.clone(),
            theme_dark_time: self.theme.dark_time.clone(),
            theme_ip_location_enabled: self.theme.ip_location,
            theme_dark_on_battery: self.theme.dark_on_battery,
            theme_skip_fullscreen: self.theme.skip_fullscreen,
            theme_light_wallpaper: self.theme.light_wallpaper.clone(),
            theme_dark_wallpaper: self.theme.dark_wallpaper.clone(),
            theme_wallpapers: self.theme.wallpapers.clone(),
            theme_light_cursor_scheme: self.theme.light_cursor_scheme.clone(),
            theme_dark_cursor_scheme: self.theme.dark_cursor_scheme.clone(),
            theme_restore_wallpaper: self.theme.restore_wallpaper.clone(),
            theme_restore_cursor: self.theme.restore_cursor.clone(),
            update_check_enabled: self.app.update_check,
            ctx_menu_enabled: self.ctx.enabled,
            ctx_copy_enabled: self.ctx.copy.enabled,
            ctx_copy_quote: self.ctx.copy.quote.as_str().to_string(),
            ctx_copy_separator: self.ctx.copy.separator.as_str().to_string(),
            ctx_win11_classic: self.ctx.win11_classic,
            ctx_rules_submenu: self.ctx.rules_submenu,
            ctx_menu_grouped: self.ctx.grouped,
        }
    }

    /// Applies scalar settings from the flat `config::Config` view while
    /// preserving `automation.rules`, `ctx.rules`, and `extensions`.
    pub fn apply_flat(&mut self, c: &crate::config::Config) {
        self.app.language = Language::from_str_lossy(&c.language);
        self.app.logging = c.logging_enabled;
        self.app.update_check = c.update_check_enabled;
        self.app.hotkeys_enabled = c.hotkeys_enabled;

        self.power.stay_awake = c.nosleep_enabled;
        self.power.keep_screen_on = c.keep_screen_on;
        self.power.allow_on_battery = c.nosleep_on_battery;
        self.power.battery_threshold = c.nosleep_battery_threshold;
        self.power.pause_on_lock = c.nosleep_pause_on_lock;

        self.idle.enabled = c.idle_enabled;
        self.idle.timeout_minutes = c.idle_timeout_minutes;
        self.idle.action = SystemAction::from_str_lossy(&c.idle_action);
        self.idle.warning_seconds = c.idle_warning_seconds;
        self.idle.enhanced_monitor = c.idle_enhanced_monitor;
        self.idle.pause_fullscreen = c.idle_pause_fullscreen;

        self.automation.enabled = c.automation_enabled;

        self.theme.enabled = c.theme_switch_enabled;
        self.theme.mode = ThemeMode::from_str_lossy(&c.theme_mode);
        self.theme.light_time = c.theme_light_time.clone();
        self.theme.dark_time = c.theme_dark_time.clone();
        self.theme.ip_location = c.theme_ip_location_enabled;
        self.theme.dark_on_battery = c.theme_dark_on_battery;
        self.theme.skip_fullscreen = c.theme_skip_fullscreen;
        self.theme.light_wallpaper = c.theme_light_wallpaper.clone();
        self.theme.dark_wallpaper = c.theme_dark_wallpaper.clone();
        self.theme.wallpapers = c.theme_wallpapers.clone();
        self.theme.light_cursor_scheme = c.theme_light_cursor_scheme.clone();
        self.theme.dark_cursor_scheme = c.theme_dark_cursor_scheme.clone();
        self.theme.restore_wallpaper = c.theme_restore_wallpaper.clone();
        self.theme.restore_cursor = c.theme_restore_cursor.clone();

        self.hud.style = HudStyle::from_str_lossy(&c.hud_style);
        self.hud.animation = HudAnimation::from_str_lossy(&c.hud_animation);
        self.hud.size = HudSize::from_str_lossy(&c.hud_size);
        self.hud.anchor = HudAnchor::from_str_lossy(&c.hud_anchor);
        self.hud.monitor = HudMonitor::from_str_lossy(&c.hud_monitor);
        self.hud.lock_keys.enabled = c.lock_keys_enabled;
        self.hud.lock_keys.caps = c.lock_keys_caps_enabled;
        self.hud.lock_keys.num = c.lock_keys_num_enabled;
        self.hud.lock_keys.scroll = c.lock_keys_scroll_enabled;
        self.hud.lock_keys.skip_fullscreen = c.lock_keys_skip_fullscreen;
        self.hud.key_cast.enabled = c.key_hud_enabled;
        self.hud.key_cast.filter = KeyHudFilter::from_str_lossy(&c.key_hud_filter);
        self.hud.key_cast.mod_accent = c.key_hud_mod_accent;
        self.hud.key_cast.icon_symbols = c.key_hud_icon_symbols;
        self.hud.key_cast.mouse_combo = c.key_hud_mouse_combo;
        self.hud.key_cast.max_history = c.key_hud_max_history;
        self.hud.key_cast.duration_ms = c.key_hud_duration_ms;
        self.hud.key_cast.password_safe = c.key_hud_password_safe;
        self.hud.key_cast.hotkey = c.key_hud_hotkey.clone();
        self.hud.find_mouse.enabled = c.find_mouse_enabled;
        self.hud.find_mouse.trigger = FindMouseTrigger::from_str_lossy(&c.find_mouse_trigger);
        self.hud.find_mouse.size = HudSize::from_str_lossy(&c.find_mouse_size);
        self.hud.find_mouse.skip_fullscreen = c.find_mouse_skip_fullscreen;

        self.ctx.enabled = c.ctx_menu_enabled;
        self.ctx.win11_classic = c.ctx_win11_classic;
        self.ctx.rules_submenu = c.ctx_rules_submenu;
        self.ctx.grouped = c.ctx_menu_grouped;
        self.ctx.copy.enabled = c.ctx_copy_enabled;
        self.ctx.copy.quote = CopyQuote::from_str_lossy(&c.ctx_copy_quote);
        self.ctx.copy.separator = CopySeparator::from_str_lossy(&c.ctx_copy_separator);
        self.ctx.enhance.copy_content = c.ctx_enh_copy_content;
        self.ctx.enhance.file_hash = c.ctx_enh_file_hash;
        self.ctx.enhance.perm_delete = c.ctx_enh_perm_delete;
        self.ctx.enhance.open_terminal = c.ctx_enh_open_terminal;
        self.ctx.enhance.open_admin_terminal = c.ctx_enh_open_admin_terminal;
        self.ctx.enhance.take_ownership = c.ctx_enh_take_ownership;
        self.ctx.enhance.toggle_hidden = c.ctx_enh_toggle_hidden;
        self.ctx.enhance.reg_dll = c.ctx_enh_reg_dll;
        self.ctx.enhance.unblock = c.ctx_enh_unblock;
        self.ctx.enhance.copy_tree = c.ctx_enh_copy_tree;
        self.ctx.enhance.tree_dirs_only = c.ctx_enh_tree_dirs_only;
        self.ctx.enhance.tree_max_depth = c.ctx_enh_tree_max_depth;
        self.ctx.enhance.tree_ignore_noise = c.ctx_enh_tree_ignore_noise;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v4_round_trip_preserves_all_sections() {
        let mut cfg = AppConfig::default();
        cfg.app.language = Language::ZhCn;
        cfg.power.stay_awake = true;
        cfg.idle.action = SystemAction::Lock;
        cfg.theme.mode = ThemeMode::Fixed;
        cfg.hud.key_cast.enabled = true;
        cfg.ctx.enhance.copy_tree = true;

        let serialized = serialize_config(&cfg).expect("serialize");
        let parsed: AppConfig = toml::from_str(&serialized).expect("deserialize");
        assert_eq!(parsed, cfg);
    }

    #[test]
    fn v3_flat_config_migrates_cleanly() {
        let v3 = r#"
            language = "zh-CN"
            nosleep_enabled = true
            nosleep_battery_threshold = 35
            idle_action = "hibernate"
            theme_switch_enabled = true
            theme_mode = "fixed"
            theme_light_time = "08:15"
            key_hud_enabled = true
            ctx_enh_copy_tree = true
            ctx_enh_tree_max_depth = 6
        "#;
        let migrated = migrate_v3::parse_v3_toml(v3).expect("migrate v3");
        assert_eq!(migrated.schema_version, SCHEMA_VERSION);
        assert_eq!(migrated.app.language, Language::ZhCn);
        assert!(migrated.power.stay_awake);
        assert_eq!(migrated.power.battery_threshold, 35);
        assert_eq!(migrated.idle.action, SystemAction::Hibernate);
        assert!(migrated.theme.enabled);
        assert_eq!(migrated.theme.mode, ThemeMode::Fixed);
        assert_eq!(migrated.theme.light_time, "08:15");
        assert!(migrated.hud.key_cast.enabled);
        assert!(migrated.ctx.enhance.copy_tree);
        assert_eq!(migrated.ctx.enhance.tree_max_depth, 6);
    }
}
