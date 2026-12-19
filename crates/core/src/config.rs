//! CandyKit configuration facade backed by the v4 sectioned `schema::AppConfig`
//! store (with automatic one-time migration from v3.x flat `config.toml`).

use std::path::Path;

use crate::schema::{self, AppConfig};

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub language: String,
    pub logging_enabled: bool,
    pub nosleep_enabled: bool,
    pub keep_screen_on: bool,
    pub nosleep_on_battery: bool,
    pub nosleep_battery_threshold: i32,
    pub nosleep_pause_on_lock: bool,
    pub idle_enabled: bool,
    pub idle_timeout_minutes: i32,
    pub idle_action: String,
    pub idle_warning_seconds: i32,
    pub idle_enhanced_monitor: bool,
    pub idle_pause_fullscreen: bool,
    pub automation_enabled: bool,
    pub hotkeys_enabled: bool,
    pub lock_keys_enabled: bool,
    pub lock_keys_caps_enabled: bool,
    pub lock_keys_num_enabled: bool,
    pub lock_keys_scroll_enabled: bool,
    pub lock_keys_skip_fullscreen: bool,
    pub key_hud_enabled: bool,
    pub key_hud_filter: String,
    pub key_hud_mod_accent: bool,
    pub key_hud_icon_symbols: bool,
    pub key_hud_mouse_combo: bool,
    pub key_hud_max_history: i32,
    pub key_hud_duration_ms: i32,
    pub key_hud_password_safe: bool,
    pub key_hud_hotkey: String,
    pub hud_style: String,
    pub hud_animation: String,
    pub hud_size: String,
    pub hud_anchor: String,
    pub hud_monitor: String,
    pub ctx_enh_copy_content: bool,
    pub ctx_enh_file_hash: bool,
    pub ctx_enh_perm_delete: bool,
    pub ctx_enh_open_terminal: bool,
    pub ctx_enh_open_admin_terminal: bool,
    pub ctx_enh_take_ownership: bool,
    pub ctx_enh_toggle_hidden: bool,
    pub ctx_enh_reg_dll: bool,
    pub ctx_enh_unblock: bool,
    pub ctx_enh_copy_tree: bool,
    pub ctx_enh_tree_dirs_only: bool,
    pub ctx_enh_tree_max_depth: i32,
    pub ctx_enh_tree_ignore_noise: bool,
    pub find_mouse_enabled: bool,
    pub find_mouse_trigger: String,
    pub find_mouse_size: String,
    pub find_mouse_skip_fullscreen: bool,
    pub theme_switch_enabled: bool,
    pub theme_mode: String,
    pub theme_light_time: String,
    pub theme_dark_time: String,
    pub theme_ip_location_enabled: bool,
    pub theme_dark_on_battery: bool,
    pub theme_skip_fullscreen: bool,
    pub theme_light_wallpaper: String,
    pub theme_dark_wallpaper: String,
    pub theme_wallpapers: Vec<String>,
    pub theme_light_cursor_scheme: String,
    pub theme_dark_cursor_scheme: String,
    pub theme_restore_wallpaper: String,
    pub theme_restore_cursor: String,
    pub update_check_enabled: bool,
    pub ctx_menu_enabled: bool,
    pub ctx_copy_enabled: bool,
    pub ctx_copy_quote: String,
    pub ctx_copy_separator: String,
    pub ctx_win11_classic: bool,
    pub ctx_rules_submenu: bool,
    pub ctx_menu_grouped: bool,
}

impl Default for Config {
    fn default() -> Self {
        AppConfig::default().to_flat()
    }
}

/// Result of loading `config.toml` via the v4 `schema::store`.
pub struct Loaded {
    /// Exact on-disk text used for optimistic external-edit conflict detection.
    pub source_text: Option<String>,
    /// Flat settings view projected from `app`.
    pub config: Config,
    /// Full v4 sectioned configuration (including automation/ctx rules and extensions).
    pub app: AppConfig,
    /// Parse or I/O error; defaults were used when `Some`.
    pub load_error: Option<String>,
    /// Retained for API compatibility (v4 typed deserialization reports errors via `load_error`).
    pub field_errors: Option<String>,
    /// True when no config file existed yet.
    pub created_from_template: bool,
    /// True when an existing CandyKit v3.x flat config was automatically upgraded.
    pub migrated_from_v3: bool,
}

pub fn load(path: &Path) -> Loaded {
    match schema::load_config(path) {
        Ok(loaded) => {
            let flat = loaded.config.to_flat();
            Loaded {
                source_text: loaded.source_text,
                config: flat,
                app: loaded.config,
                load_error: None,
                field_errors: None,
                created_from_template: loaded.created_default,
                migrated_from_v3: loaded.migrated_from_v3,
            }
        }
        Err(err) => {
            let app = AppConfig::default();
            Loaded {
                source_text: None,
                config: app.to_flat(),
                app,
                load_error: Some(err.to_string()),
                field_errors: None,
                created_from_template: false,
                migrated_from_v3: false,
            }
        }
    }
}

/// Atomically persists the v4 `AppConfig` to `path` and returns the written text.
pub fn save_app(path: &Path, app: &AppConfig) -> Result<String, String> {
    schema::save_config(path, app).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_roundtrip_through_v4_schema_preserves_every_field() {
        let flat = Config {
            language: "zh-CN".into(),
            logging_enabled: true,
            nosleep_enabled: true,
            keep_screen_on: true,
            nosleep_on_battery: true,
            nosleep_battery_threshold: 42,
            nosleep_pause_on_lock: true,
            idle_enabled: true,
            idle_timeout_minutes: 45,
            idle_action: "hibernate".into(),
            idle_warning_seconds: 60,
            idle_enhanced_monitor: true,
            idle_pause_fullscreen: false,
            automation_enabled: false,
            hotkeys_enabled: true,
            lock_keys_enabled: true,
            key_hud_enabled: true,
            key_hud_filter: "all".into(),
            key_hud_max_history: 4,
            key_hud_duration_ms: 2400,
            key_hud_hotkey: "Ctrl+Alt+K".into(),
            hud_style: "mechanical".into(),
            hud_animation: "pop".into(),
            hud_size: "lg".into(),
            hud_anchor: "tr".into(),
            hud_monitor: "cursor".into(),
            find_mouse_enabled: true,
            find_mouse_trigger: "both".into(),
            theme_switch_enabled: true,
            theme_mode: "fixed".into(),
            theme_light_time: "06:30".into(),
            theme_dark_time: "20:15".into(),
            theme_wallpapers: vec![r"C:\walls\day.jpg".into()],
            ctx_menu_enabled: true,
            ctx_copy_quote: "always".into(),
            ctx_copy_separator: "space".into(),
            ctx_enh_copy_tree: true,
            ctx_enh_tree_max_depth: 6,
            ..Default::default()
        };

        let mut app = AppConfig::default();
        app.apply_flat(&flat);
        let serialized = schema::serialize_config(&app).expect("serialize");
        let parsed: AppConfig = toml::from_str(&serialized).expect("deserialize");
        assert_eq!(parsed.sanitized().to_flat(), flat);
    }
}
