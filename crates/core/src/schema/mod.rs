//! CandyKit v4 strongly-typed sectioned configuration schema.
//!
//! Designed for long-term extensibility:
//! - Every core domain owns an isolated config section (`[app]`, `[power]`,
//!   `[idle]`, `[automation]`, `[theme]`, `[hud]`, `[ctx]`).
//! - Future modules and external plugins can store arbitrary typed settings in
//!   `[extensions.<module_id>]` without touching core schema definitions.

pub mod migrate_v3;
pub mod store;
pub mod types;

use std::collections::BTreeMap;

use candypack::CandyPack;

use crate::agent_usage::{AgentProviderId, AgentSyncInterval};
use crate::automation::{self, Rule};
use crate::ctx_menu::CtxRule;
use crate::hosts::{self, DohProviderId, HostsWriteMode};
use crate::key_hud;
use crate::repo_monitor::{GitHubAccelPrefs, MonitorSyncFrequency};
pub use store::{LoadedConfig, load_config, save_config, serialize_config};
pub use types::*;

pub const SCHEMA_VERSION: u32 = 1;

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
pub struct AppConfig {
    #[pack(default = "default_schema_version")]
    pub schema_version: u32,
    pub app: AppSection,
    pub power: PowerSection,
    pub idle: IdleSection,
    pub automation: AutomationSection,
    pub theme: ThemeSection,
    pub hud: HudSection,
    pub ctx: CtxSection,
    #[pack(default)]
    pub github: GitHubSection,
    #[pack(default)]
    pub monitor: MonitorSection,
    #[pack(default)]
    pub hosts: HostsSection,
    #[pack(default)]
    pub agent_usage: AgentUsageSection,
    /// Open extension table for future built-in modules and external plugins,
    /// keyed by `module_id`.
    #[pack(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, candypack::Value>,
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
            github: GitHubSection::default(),
            monitor: MonitorSection::default(),
            hosts: HostsSection::default(),
            agent_usage: AgentUsageSection::default(),
            extensions: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
pub struct AppSection {
    pub language: Language,
    pub logging: bool,
    #[pack(default = "default_true")]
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

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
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

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
pub struct IdleSection {
    pub enabled: bool,
    pub timeout_minutes: i32,
    pub action: SystemAction,
    pub warning_seconds: i32,
    pub enhanced_monitor: bool,
    #[pack(default = "default_true")]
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

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
pub struct AutomationSection {
    #[pack(default = "default_true")]
    pub enabled: bool,
    #[pack(default, skip_serializing_if = "Vec::is_empty")]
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

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
pub struct ThemeSection {
    pub enabled: bool,
    pub mode: ThemeMode,
    pub light_time: String,
    pub dark_time: String,
    pub ip_location: bool,
    pub dark_on_battery: bool,
    #[pack(default = "default_true")]
    pub skip_fullscreen: bool,
    #[pack(default, skip_serializing_if = "String::is_empty")]
    pub light_wallpaper: String,
    #[pack(default, skip_serializing_if = "String::is_empty")]
    pub dark_wallpaper: String,
    #[pack(default, skip_serializing_if = "Vec::is_empty")]
    pub wallpapers: Vec<String>,
    #[pack(default, skip_serializing_if = "String::is_empty")]
    pub light_cursor_scheme: String,
    #[pack(default, skip_serializing_if = "String::is_empty")]
    pub dark_cursor_scheme: String,
    #[pack(default, skip_serializing_if = "String::is_empty")]
    pub restore_wallpaper: String,
    #[pack(default, skip_serializing_if = "String::is_empty")]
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

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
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

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
pub struct LockKeysConfig {
    pub enabled: bool,
    #[pack(default = "default_true")]
    pub caps: bool,
    #[pack(default = "default_true")]
    pub num: bool,
    #[pack(default = "default_true")]
    pub scroll: bool,
    #[pack(default = "default_true")]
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

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
pub struct KeyCastConfig {
    pub enabled: bool,
    pub filter: KeyHudFilter,
    #[pack(default = "default_true")]
    pub mod_accent: bool,
    #[pack(default = "default_true")]
    pub icon_symbols: bool,
    #[pack(default = "default_true")]
    pub mouse_combo: bool,
    pub max_history: i32,
    pub duration_ms: i32,
    #[pack(default = "default_true")]
    pub password_safe: bool,
    #[pack(default, skip_serializing_if = "String::is_empty")]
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

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
pub struct FindMouseConfig {
    pub enabled: bool,
    pub trigger: FindMouseTrigger,
    pub size: HudSize,
    #[pack(default = "default_true")]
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

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
pub struct CtxSection {
    pub enabled: bool,
    pub win11_classic: bool,
    pub rules_submenu: bool,
    #[pack(default = "default_true")]
    pub grouped: bool,
    pub copy: CopyPathConfig,
    pub enhance: CtxEnhanceConfig,
    #[pack(default, skip_serializing_if = "Vec::is_empty")]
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

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
pub struct CopyPathConfig {
    #[pack(default = "default_true")]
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

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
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
    #[pack(default = "default_true")]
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

#[derive(Debug, Clone, Default, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct GitHubSection {
    pub accel: GitHubAccelPrefs,
}

#[derive(Debug, Clone, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct MonitorSection {
    pub sync_frequency: MonitorSyncFrequency,
    #[pack(default = "default_true")]
    pub check_on_open: bool,
    #[pack(default = "default_true")]
    pub notifications_enabled: bool,
}

impl Default for MonitorSection {
    fn default() -> Self {
        Self {
            sync_frequency: MonitorSyncFrequency::Every6Hours,
            check_on_open: true,
            notifications_enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
pub struct HostsSection {
    pub write_mode: HostsWriteMode,
    #[pack(default = "default_true")]
    pub remove_duplicate: bool,
    pub refresh_on_startup: bool,
    pub doh_provider: DohProviderId,
    pub doh_custom_url: String,
    pub history_limit: u32,
    pub post_apply_cmd: String,
    /// Optional hidden override for the system hosts path (defaults to Windows hosts).
    pub custom_hosts_path: String,
}

impl Default for HostsSection {
    fn default() -> Self {
        Self {
            write_mode: HostsWriteMode::Append,
            remove_duplicate: true,
            refresh_on_startup: false,
            doh_provider: DohProviderId::AliDns,
            doh_custom_url: String::new(),
            history_limit: hosts::DEFAULT_HISTORY_LIMIT,
            post_apply_cmd: String::new(),
            custom_hosts_path: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
pub struct AgentUsageSection {
    pub enabled: bool,
    #[pack(default = "default_true")]
    pub refresh_on_open: bool,
    pub hide_accounts: bool,
    pub sync_interval: AgentSyncInterval,
    #[pack(default, skip_serializing_if = "Vec::is_empty")]
    pub enabled_providers: Vec<AgentProviderId>,
    pub openrouter_label: String,
    pub deepseek_label: String,
}

impl Default for AgentUsageSection {
    fn default() -> Self {
        Self {
            enabled: false,
            refresh_on_open: true,
            hide_accounts: false,
            sync_interval: AgentSyncInterval::Every15Min,
            enabled_providers: Vec::new(),
            openrouter_label: String::new(),
            deepseek_label: String::new(),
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
        self.github.accel = self.github.accel.with_migrated_built_in_nodes();
        self.hosts.history_limit = self.hosts.history_limit.clamp(1, hosts::MAX_HISTORY_LIMIT);
        self
    }

    /// Reads a strongly-typed extension config block for a future module or plugin.
    pub fn extension<T>(&self, module_id: &str) -> Option<T>
    where
        T: candypack::Unpack,
    {
        self.extensions
            .get(module_id)
            .and_then(|val| val.clone().into_typed().ok())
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
        let parsed: AppConfig = candypack::toml::from_str(&serialized).expect("deserialize");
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

    #[test]
    fn example_config_parses_with_every_section() {
        let text = include_str!("../../../../CandyKit.example.toml");
        let parsed: AppConfig = candypack::toml::from_str(text).expect("example config must parse");
        assert_eq!(parsed.schema_version, SCHEMA_VERSION);
        assert_eq!(
            parsed.monitor.sync_frequency,
            crate::repo_monitor::MonitorSyncFrequency::Every6Hours
        );
        assert!(parsed.monitor.check_on_open);
        assert!(!parsed.github.accel.enabled);
        assert!(parsed.github.accel.fallback_to_direct);
        assert!(
            !parsed.github.accel.nodes.is_empty(),
            "built-in nodes fill in when omitted"
        );
    }

    #[test]
    fn v4_sections_without_schema_version_are_not_treated_as_v3() {
        let dir = std::env::temp_dir().join(format!(
            "candykit-schema-test-{}-{}",
            std::process::id(),
            line!()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(
            &path,
            "[power]\nstay_awake = true\nbattery_threshold = 42\n\n[theme]\nenabled = true\n",
        )
        .unwrap();
        let loaded = load_config(&path).expect("load");
        assert!(!loaded.migrated_from_v3);
        assert!(loaded.config.power.stay_awake);
        assert_eq!(loaded.config.power.battery_threshold, 42);
        assert!(loaded.config.theme.enabled);
        assert!(!dir.join("config.v3.bak").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
