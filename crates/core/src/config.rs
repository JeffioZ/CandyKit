//! CandyKit configuration: TOML load, validate, save.
//!
//! Stable field names allow existing `IdleTrigger.toml` / `config.toml` files to load.
//! Saving edits the loaded document in place via `toml_edit`, preserving
//! other keys and comments; loading never rewrites the file.

use std::path::Path;

/// The annotated template, identical to `CandyKit.example.toml`, LZ4-compressed at build time.
const TEMPLATE_LZ4: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/template.lz4"));
include!(concat!(env!("OUT_DIR"), "/template.rs"));

#[cfg(test)]
const TEMPLATE: &str = include_str!("../../../CandyKit.example.toml");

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
    // Built-in Context Menu Enhancements (native Rust, off by default except ctx_copy_enabled)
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
    // Find My Mouse spotlight HUD (off by default)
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
    /// Wallpaper paths offered in the appearance dropdowns.
    pub theme_wallpapers: Vec<String>,
    pub theme_light_cursor_scheme: String,
    pub theme_dark_cursor_scheme: String,
    /// Snapshot of the wallpaper state before the first day/night
    /// application (compact tab-separated encoding; empty = not captured).
    pub theme_restore_wallpaper: String,
    /// Snapshot of the cursor state before the first day/night application
    /// (scheme name + 15 role paths, tab-separated; empty = not captured).
    pub theme_restore_cursor: String,
    /// Panel-shown background checks against GitHub Releases (at most once
    /// per minute); manual checks from the tray menu or settings stay
    /// available regardless.
    pub update_check_enabled: bool,
    /// Explorer context-menu integration master switch: on registers every
    /// `IdleTrigger.*` verb, off removes them all (install/uninstall).
    pub ctx_menu_enabled: bool,
    /// Shows the built-in copy-path cascade among the context-menu entries.
    pub ctx_copy_enabled: bool,
    /// Copy-path quoting: "auto" (quotes when spaces), "always", "none".
    pub ctx_copy_quote: String,
    /// Multi-selection join for copy-path: "newline" or "space".
    pub ctx_copy_separator: String,
    /// Intent behind the Windows 11 classic-menu rollback key; the registry
    /// stays the source of truth for what is actually in effect.
    /// Last classic-menu action recorded by Settings, not a startup system policy.
    pub ctx_win11_classic: bool,
    /// Group the custom rules under one cascade submenu (required for
    /// separator rows; flat top-level verbs cannot draw separators).
    pub ctx_rules_submenu: bool,
    /// Put copy tools and custom rules under a single IdleTrigger cascade.
    pub ctx_menu_grouped: bool,
    // Per-rule selection_mode belongs to [[ctx_rules]] (ctx_menu::CtxRule),
    // not to this global settings snapshot. Missing values default to Each.
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: "auto".to_string(),
            logging_enabled: false,
            nosleep_enabled: false,
            keep_screen_on: false,
            nosleep_on_battery: false,
            nosleep_battery_threshold: 20,
            nosleep_pause_on_lock: false,
            idle_enabled: false,
            idle_timeout_minutes: 30,
            idle_action: "sleep".to_string(),
            idle_warning_seconds: 30,
            idle_enhanced_monitor: false,
            idle_pause_fullscreen: true,
            automation_enabled: true,
            hotkeys_enabled: false,
            lock_keys_enabled: false,
            lock_keys_caps_enabled: true,
            lock_keys_num_enabled: true,
            lock_keys_scroll_enabled: true,
            lock_keys_skip_fullscreen: true,
            key_hud_enabled: false,
            key_hud_filter: crate::key_hud::FILTER_HOTKEY.to_string(),
            key_hud_mod_accent: true,
            key_hud_icon_symbols: true,
            key_hud_mouse_combo: true,
            key_hud_max_history: 2,
            key_hud_duration_ms: 1600,
            key_hud_password_safe: true,
            key_hud_hotkey: String::new(),
            hud_style: crate::key_hud::STYLE_CAPSULE.to_string(),
            hud_animation: crate::key_hud::ANIM_SLIDE.to_string(),
            hud_size: crate::key_hud::SIZE_MD.to_string(),
            hud_anchor: crate::key_hud::ANCHOR_BC.to_string(),
            hud_monitor: crate::key_hud::MONITOR_ACTIVE.to_string(),
            ctx_enh_copy_content: false,
            ctx_enh_file_hash: false,
            ctx_enh_perm_delete: false,
            ctx_enh_open_terminal: false,
            ctx_enh_open_admin_terminal: false,
            ctx_enh_take_ownership: false,
            ctx_enh_toggle_hidden: false,
            ctx_enh_reg_dll: false,
            ctx_enh_unblock: false,
            ctx_enh_copy_tree: false,
            ctx_enh_tree_dirs_only: false,
            ctx_enh_tree_max_depth: 4,
            ctx_enh_tree_ignore_noise: true,
            find_mouse_enabled: false,
            find_mouse_trigger: "ctrl".to_string(),
            find_mouse_size: crate::key_hud::SIZE_MD.to_string(),
            find_mouse_skip_fullscreen: true,
            theme_switch_enabled: false,
            theme_mode: "sunrise".to_string(),
            theme_light_time: "07:00".to_string(),
            theme_dark_time: "19:00".to_string(),
            theme_ip_location_enabled: false,
            theme_dark_on_battery: false,
            theme_skip_fullscreen: true,
            theme_light_wallpaper: String::new(),
            theme_dark_wallpaper: String::new(),
            theme_wallpapers: Vec::new(),
            theme_light_cursor_scheme: String::new(),
            theme_dark_cursor_scheme: String::new(),
            theme_restore_wallpaper: String::new(),
            theme_restore_cursor: String::new(),
            update_check_enabled: true,
            ctx_menu_enabled: false,
            ctx_copy_enabled: true,
            ctx_copy_quote: "auto".to_string(),
            ctx_copy_separator: "newline".to_string(),
            ctx_win11_classic: false,
            ctx_rules_submenu: false,
            ctx_menu_grouped: true,
        }
    }
}

impl Config {
    /// Clamp helper used after loading user values.
    fn sanitized(mut self) -> Self {
        if !matches!(self.language.as_str(), "auto" | "en" | "zh-CN") {
            self.language = "auto".into();
        }
        if !matches!(
            self.idle_action.as_str(),
            "sleep" | "hibernate" | "shutdown" | "lock" | "restart" | "screen_off" | "logoff"
        ) {
            self.idle_action = "sleep".into();
        }
        self.idle_timeout_minutes = self
            .idle_timeout_minutes
            .clamp(1, crate::automation::MAX_IDLE_MINUTES);
        // System actions always carry a cancellable countdown: the idle path
        // shares the automation rules' minimum instead of allowing 0 (silent).
        self.idle_warning_seconds = self
            .idle_warning_seconds
            .clamp(crate::automation::MIN_WARNING_SECONDS, 3600);
        self.nosleep_battery_threshold = self.nosleep_battery_threshold.clamp(0, 100);
        if !matches!(self.theme_mode.as_str(), "fixed" | "sunrise") {
            self.theme_mode = "sunrise".into();
        }
        if !crate::automation::valid_hhmm(&self.theme_light_time) {
            self.theme_light_time = "07:00".into();
        }
        if !crate::automation::valid_hhmm(&self.theme_dark_time) {
            self.theme_dark_time = "19:00".into();
        }
        if !matches!(
            self.ctx_copy_quote.as_str(),
            crate::ctx_menu::QUOTE_AUTO
                | crate::ctx_menu::QUOTE_ALWAYS
                | crate::ctx_menu::QUOTE_NONE
        ) {
            self.ctx_copy_quote = crate::ctx_menu::QUOTE_AUTO.into();
        }
        if !matches!(
            self.ctx_copy_separator.as_str(),
            crate::ctx_menu::SEPARATOR_NEWLINE | crate::ctx_menu::SEPARATOR_SPACE
        ) {
            self.ctx_copy_separator = crate::ctx_menu::SEPARATOR_NEWLINE.into();
        }
        if !matches!(self.ctx_enh_tree_max_depth, 0 | 2 | 3 | 4 | 6) {
            self.ctx_enh_tree_max_depth = 4;
        }
        if !crate::key_hud::valid_filter(&self.key_hud_filter) {
            self.key_hud_filter = crate::key_hud::FILTER_HOTKEY.into();
        }
        self.key_hud_max_history = self.key_hud_max_history.clamp(
            crate::key_hud::MAX_HISTORY_MIN,
            crate::key_hud::MAX_HISTORY_MAX,
        );
        self.key_hud_duration_ms = self.key_hud_duration_ms.clamp(
            crate::key_hud::DURATION_MS_MIN,
            crate::key_hud::DURATION_MS_MAX,
        );
        if !self.key_hud_hotkey.is_empty()
            && crate::key_hud::parse_hotkey_spec(&self.key_hud_hotkey).is_none()
        {
            self.key_hud_hotkey.clear();
        }
        if !crate::key_hud::valid_style(&self.hud_style) {
            self.hud_style = crate::key_hud::STYLE_CAPSULE.into();
        }
        if !crate::key_hud::valid_anim(&self.hud_animation) {
            self.hud_animation = crate::key_hud::ANIM_SLIDE.into();
        }
        if !crate::key_hud::valid_size(&self.hud_size) {
            self.hud_size = crate::key_hud::SIZE_MD.into();
        }
        if !crate::key_hud::valid_anchor(&self.hud_anchor) {
            self.hud_anchor = crate::key_hud::ANCHOR_BC.into();
        }
        if !crate::key_hud::valid_monitor(&self.hud_monitor) {
            self.hud_monitor = crate::key_hud::MONITOR_ACTIVE.into();
        }
        if !matches!(self.find_mouse_trigger.as_str(), "ctrl" | "shake" | "both") {
            self.find_mouse_trigger = "ctrl".into();
        }
        if !crate::key_hud::valid_size(&self.find_mouse_size) {
            self.find_mouse_size = crate::key_hud::SIZE_MD.into();
        }
        self
    }
}

/// The loaded configuration plus the parsed document used for round-trips.
pub struct Loaded {
    /// Exact input used by this load, for optimistic external-edit detection.
    pub source_text: Option<String>,
    pub config: Config,
    /// Human-readable load problem; defaults were used for broken fields.
    pub load_error: Option<String>,
    /// Present-but-mistyped fields that fell back to defaults. Softer than
    /// `load_error`: the document still parses, and saving once rewrites
    /// the offenders with correct types, so saving stays available.
    pub field_errors: Option<String>,
    /// The document the file was parsed into (template-based when absent).
    pub document: toml_edit::DocumentMut,
    /// True when no config file existed yet.
    pub created_from_template: bool,
}

pub fn load(path: &Path) -> Loaded {
    let defaults = Config::default();
    let base = Loaded {
        source_text: None,
        config: Config::default().sanitized(),
        load_error: None,
        field_errors: None,
        document: template_document(),
        created_from_template: true,
    };
    match std::fs::read_to_string(path) {
        Ok(text) => {
            // A zero-byte or whitespace-only file is a truncated save
            // (power cut / crash), not a fresh install: treat it as a load
            // error so the runtime refuses to save pure defaults over the
            // committed .bak. Only a genuinely absent file takes the
            // template path below.
            if text.trim().is_empty() {
                return Loaded {
                    source_text: Some(text),
                    config: Config::default().sanitized(),
                    load_error: Some("configuration file is empty".into()),
                    field_errors: None,
                    document: template_document(),
                    created_from_template: false,
                };
            }
            match text.parse::<toml_edit::DocumentMut>() {
                Ok(document) => {
                    let mut bad_fields = Vec::new();
                    let config = read_config(&document, defaults, &mut bad_fields).sanitized();
                    let field_errors = (!bad_fields.is_empty()).then(|| bad_fields.join(", "));
                    Loaded {
                        source_text: Some(text),
                        config,
                        load_error: None,
                        field_errors,
                        document,
                        created_from_template: false,
                    }
                }
                Err(err) => Loaded {
                    source_text: Some(text),
                    load_error: Some(format!("parse error: {err}")),
                    created_from_template: false,
                    ..base
                },
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => base,
        Err(err) => {
            // The file exists but cannot be read (locked, permissions):
            // keep the parse-failure semantics, not the "no file yet"
            // template semantics — hot_reload reports the latter as
            // "configuration file is missing", which would be wrong here.
            let mut loaded = base;
            loaded.load_error = Some(format!("read error: {err}"));
            loaded.created_from_template = false;
            loaded
        }
    }
}

pub fn template_document() -> toml_edit::DocumentMut {
    crate::lz4::decompress_utf8(TEMPLATE_LZ4, TEMPLATE_LEN)
        .parse::<toml_edit::DocumentMut>()
        .expect("embedded template must parse")
}

/// Reads one typed field; a present-but-mistyped value is recorded so the
/// loader can tell the user which fields fell back to defaults.
fn typed<'a, T>(
    document: &'a toml_edit::DocumentMut,
    key: &str,
    cast: impl FnOnce(&'a toml_edit::Item) -> Option<T>,
    bad_fields: &mut Vec<String>,
) -> Option<T> {
    let item = document.get(key)?;
    match cast(item) {
        Some(value) => Some(value),
        None => {
            bad_fields.push(key.to_string());
            None
        }
    }
}

fn as_bool(
    document: &toml_edit::DocumentMut,
    key: &str,
    bad_fields: &mut Vec<String>,
) -> Option<bool> {
    typed(document, key, |v| v.as_bool(), bad_fields)
}

fn as_int(
    document: &toml_edit::DocumentMut,
    key: &str,
    bad_fields: &mut Vec<String>,
) -> Option<i64> {
    typed(document, key, |v| v.as_integer(), bad_fields)
}

fn as_str<'a>(
    document: &'a toml_edit::DocumentMut,
    key: &str,
    bad_fields: &mut Vec<String>,
) -> Option<&'a str> {
    typed(document, key, |v| v.as_str(), bad_fields)
}

fn read_config(
    document: &toml_edit::DocumentMut,
    defaults: Config,
    bad_fields: &mut Vec<String>,
) -> Config {
    Config {
        language: as_str(document, "language", bad_fields)
            .unwrap_or(&defaults.language)
            .to_string(),
        logging_enabled: as_bool(document, "logging_enabled", bad_fields)
            .unwrap_or(defaults.logging_enabled),
        nosleep_enabled: as_bool(document, "nosleep_enabled", bad_fields)
            .unwrap_or(defaults.nosleep_enabled),
        keep_screen_on: as_bool(document, "keep_screen_on", bad_fields)
            .unwrap_or(defaults.keep_screen_on),
        nosleep_on_battery: as_bool(document, "nosleep_on_battery", bad_fields)
            .unwrap_or(defaults.nosleep_on_battery),
        nosleep_battery_threshold: as_int(document, "nosleep_battery_threshold", bad_fields)
            .map(|v| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
            .unwrap_or(defaults.nosleep_battery_threshold),
        nosleep_pause_on_lock: as_bool(document, "nosleep_pause_on_lock", bad_fields)
            .unwrap_or(defaults.nosleep_pause_on_lock),
        idle_enabled: as_bool(document, "idle_enabled", bad_fields)
            .unwrap_or(defaults.idle_enabled),
        idle_timeout_minutes: as_int(document, "idle_timeout_minutes", bad_fields)
            .map(|v| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
            .unwrap_or(defaults.idle_timeout_minutes),
        idle_action: as_str(document, "idle_action", bad_fields)
            .unwrap_or(&defaults.idle_action)
            .to_string(),
        idle_warning_seconds: as_int(document, "idle_warning_seconds", bad_fields)
            .map(|v| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
            .unwrap_or(defaults.idle_warning_seconds),
        idle_enhanced_monitor: as_bool(document, "idle_enhanced_monitor", bad_fields)
            .unwrap_or(defaults.idle_enhanced_monitor),
        idle_pause_fullscreen: as_bool(document, "idle_pause_fullscreen", bad_fields)
            .unwrap_or(defaults.idle_pause_fullscreen),
        automation_enabled: as_bool(document, "automation_enabled", bad_fields)
            .unwrap_or(defaults.automation_enabled),
        hotkeys_enabled: as_bool(document, "hotkeys_enabled", bad_fields)
            .unwrap_or(defaults.hotkeys_enabled),
        lock_keys_enabled: as_bool(document, "lock_keys_enabled", bad_fields)
            .unwrap_or(defaults.lock_keys_enabled),
        lock_keys_caps_enabled: as_bool(document, "lock_keys_caps_enabled", bad_fields)
            .unwrap_or(defaults.lock_keys_caps_enabled),
        lock_keys_num_enabled: as_bool(document, "lock_keys_num_enabled", bad_fields)
            .unwrap_or(defaults.lock_keys_num_enabled),
        lock_keys_scroll_enabled: as_bool(document, "lock_keys_scroll_enabled", bad_fields)
            .unwrap_or(defaults.lock_keys_scroll_enabled),
        lock_keys_skip_fullscreen: as_bool(document, "lock_keys_skip_fullscreen", bad_fields)
            .unwrap_or(defaults.lock_keys_skip_fullscreen),
        key_hud_enabled: as_bool(document, "key_hud_enabled", bad_fields)
            .unwrap_or(defaults.key_hud_enabled),
        key_hud_filter: as_str(document, "key_hud_filter", bad_fields)
            .unwrap_or(&defaults.key_hud_filter)
            .to_string(),
        key_hud_mod_accent: as_bool(document, "key_hud_mod_accent", bad_fields)
            .unwrap_or(defaults.key_hud_mod_accent),
        key_hud_icon_symbols: as_bool(document, "key_hud_icon_symbols", bad_fields)
            .unwrap_or(defaults.key_hud_icon_symbols),
        key_hud_mouse_combo: as_bool(document, "key_hud_mouse_combo", bad_fields)
            .unwrap_or(defaults.key_hud_mouse_combo),
        key_hud_max_history: as_int(document, "key_hud_max_history", bad_fields)
            .map(|v| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
            .unwrap_or(defaults.key_hud_max_history),
        key_hud_duration_ms: as_int(document, "key_hud_duration_ms", bad_fields)
            .map(|v| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
            .unwrap_or(defaults.key_hud_duration_ms),
        key_hud_password_safe: as_bool(document, "key_hud_password_safe", bad_fields)
            .unwrap_or(defaults.key_hud_password_safe),
        key_hud_hotkey: as_str(document, "key_hud_hotkey", bad_fields)
            .unwrap_or(&defaults.key_hud_hotkey)
            .to_string(),
        hud_style: as_str(document, "hud_style", bad_fields)
            .unwrap_or(&defaults.hud_style)
            .to_string(),
        hud_animation: as_str(document, "hud_animation", bad_fields)
            .unwrap_or(&defaults.hud_animation)
            .to_string(),
        hud_size: as_str(document, "hud_size", bad_fields)
            .unwrap_or(&defaults.hud_size)
            .to_string(),
        hud_anchor: as_str(document, "hud_anchor", bad_fields)
            .unwrap_or(&defaults.hud_anchor)
            .to_string(),
        hud_monitor: as_str(document, "hud_monitor", bad_fields)
            .unwrap_or(&defaults.hud_monitor)
            .to_string(),
        ctx_enh_copy_content: as_bool(document, "ctx_enh_copy_content", bad_fields)
            .unwrap_or(defaults.ctx_enh_copy_content),
        ctx_enh_file_hash: as_bool(document, "ctx_enh_file_hash", bad_fields)
            .unwrap_or(defaults.ctx_enh_file_hash),
        ctx_enh_perm_delete: as_bool(document, "ctx_enh_perm_delete", bad_fields)
            .unwrap_or(defaults.ctx_enh_perm_delete),
        ctx_enh_open_terminal: as_bool(document, "ctx_enh_open_terminal", bad_fields)
            .unwrap_or(defaults.ctx_enh_open_terminal),
        ctx_enh_open_admin_terminal: as_bool(document, "ctx_enh_open_admin_terminal", bad_fields)
            .unwrap_or(defaults.ctx_enh_open_admin_terminal),
        ctx_enh_take_ownership: as_bool(document, "ctx_enh_take_ownership", bad_fields)
            .unwrap_or(defaults.ctx_enh_take_ownership),
        ctx_enh_toggle_hidden: as_bool(document, "ctx_enh_toggle_hidden", bad_fields)
            .unwrap_or(defaults.ctx_enh_toggle_hidden),
        ctx_enh_reg_dll: as_bool(document, "ctx_enh_reg_dll", bad_fields)
            .unwrap_or(defaults.ctx_enh_reg_dll),
        ctx_enh_unblock: as_bool(document, "ctx_enh_unblock", bad_fields)
            .unwrap_or(defaults.ctx_enh_unblock),
        ctx_enh_copy_tree: as_bool(document, "ctx_enh_copy_tree", bad_fields)
            .unwrap_or(defaults.ctx_enh_copy_tree),
        ctx_enh_tree_dirs_only: as_bool(document, "ctx_enh_tree_dirs_only", bad_fields)
            .unwrap_or(defaults.ctx_enh_tree_dirs_only),
        ctx_enh_tree_max_depth: as_int(document, "ctx_enh_tree_max_depth", bad_fields)
            .map(|v| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
            .unwrap_or(defaults.ctx_enh_tree_max_depth),
        ctx_enh_tree_ignore_noise: as_bool(document, "ctx_enh_tree_ignore_noise", bad_fields)
            .unwrap_or(defaults.ctx_enh_tree_ignore_noise),
        find_mouse_enabled: as_bool(document, "find_mouse_enabled", bad_fields)
            .unwrap_or(defaults.find_mouse_enabled),
        find_mouse_trigger: as_str(document, "find_mouse_trigger", bad_fields)
            .unwrap_or(&defaults.find_mouse_trigger)
            .to_string(),
        find_mouse_size: as_str(document, "find_mouse_size", bad_fields)
            .unwrap_or(&defaults.find_mouse_size)
            .to_string(),
        find_mouse_skip_fullscreen: as_bool(document, "find_mouse_skip_fullscreen", bad_fields)
            .unwrap_or(defaults.find_mouse_skip_fullscreen),
        theme_switch_enabled: as_bool(document, "theme_switch_enabled", bad_fields)
            .unwrap_or(defaults.theme_switch_enabled),
        theme_mode: as_str(document, "theme_mode", bad_fields)
            .unwrap_or(&defaults.theme_mode)
            .to_string(),
        theme_light_time: as_str(document, "theme_light_time", bad_fields)
            .unwrap_or(&defaults.theme_light_time)
            .to_string(),
        theme_dark_time: as_str(document, "theme_dark_time", bad_fields)
            .unwrap_or(&defaults.theme_dark_time)
            .to_string(),
        theme_ip_location_enabled: as_bool(document, "theme_ip_location_enabled", bad_fields)
            .unwrap_or(defaults.theme_ip_location_enabled),
        theme_dark_on_battery: as_bool(document, "theme_dark_on_battery", bad_fields)
            .unwrap_or(defaults.theme_dark_on_battery),
        theme_skip_fullscreen: as_bool(document, "theme_skip_fullscreen", bad_fields)
            .unwrap_or(defaults.theme_skip_fullscreen),
        theme_light_wallpaper: as_str(document, "theme_light_wallpaper", bad_fields)
            .unwrap_or(&defaults.theme_light_wallpaper)
            .to_string(),
        theme_dark_wallpaper: as_str(document, "theme_dark_wallpaper", bad_fields)
            .unwrap_or(&defaults.theme_dark_wallpaper)
            .to_string(),
        // The library rides the same mistyped-field contract as every
        // other field: a non-array value (or any non-string element) is
        // recorded in bad_fields so the startup notice names it and one
        // save rewrites the offender. Well-formed entries survive a bad
        // neighbor — dropping the whole list made the "save once to fix"
        // hint erase the library for real.
        theme_wallpapers: match document.get("theme_wallpapers") {
            Some(toml_edit::Item::Value(toml_edit::Value::Array(array))) => {
                let mut parsed = Vec::with_capacity(array.len());
                let mut dropped = false;
                for value in array.iter() {
                    match value.as_str() {
                        Some(path) => parsed.push(path.to_string()),
                        None => dropped = true,
                    }
                }
                if dropped {
                    bad_fields.push("theme_wallpapers".to_string());
                }
                parsed
            }
            Some(_) => {
                bad_fields.push("theme_wallpapers".to_string());
                defaults.theme_wallpapers.clone()
            }
            None => defaults.theme_wallpapers.clone(),
        },
        theme_light_cursor_scheme: as_str(document, "theme_light_cursor_scheme", bad_fields)
            .unwrap_or(&defaults.theme_light_cursor_scheme)
            .to_string(),
        theme_dark_cursor_scheme: as_str(document, "theme_dark_cursor_scheme", bad_fields)
            .unwrap_or(&defaults.theme_dark_cursor_scheme)
            .to_string(),
        theme_restore_wallpaper: as_str(document, "theme_restore_wallpaper", bad_fields)
            .unwrap_or(&defaults.theme_restore_wallpaper)
            .to_string(),
        theme_restore_cursor: as_str(document, "theme_restore_cursor", bad_fields)
            .unwrap_or(&defaults.theme_restore_cursor)
            .to_string(),
        update_check_enabled: as_bool(document, "update_check_enabled", bad_fields)
            .unwrap_or(defaults.update_check_enabled),
        ctx_menu_enabled: as_bool(document, "ctx_menu_enabled", bad_fields)
            .unwrap_or(defaults.ctx_menu_enabled),
        ctx_copy_enabled: as_bool(document, "ctx_copy_enabled", bad_fields)
            .unwrap_or(defaults.ctx_copy_enabled),
        ctx_copy_quote: as_str(document, "ctx_copy_quote", bad_fields)
            .unwrap_or(&defaults.ctx_copy_quote)
            .to_string(),
        ctx_copy_separator: as_str(document, "ctx_copy_separator", bad_fields)
            .unwrap_or(&defaults.ctx_copy_separator)
            .to_string(),
        ctx_win11_classic: as_bool(document, "ctx_win11_classic", bad_fields)
            .unwrap_or(defaults.ctx_win11_classic),
        ctx_rules_submenu: as_bool(document, "ctx_rules_submenu", bad_fields)
            .unwrap_or(defaults.ctx_rules_submenu),
        ctx_menu_grouped: as_bool(document, "ctx_menu_grouped", bad_fields)
            .unwrap_or(defaults.ctx_menu_grouped),
    }
}

/// Writes `config` back into `document` and saves atomically (tmp + rename).
pub fn save(
    path: &Path,
    document: &mut toml_edit::DocumentMut,
    config: &Config,
) -> std::io::Result<()> {
    let mut candidate = document.clone();
    save_candidate(path, &mut candidate, config)?;
    *document = candidate;
    Ok(())
}

fn save_candidate(
    path: &Path,
    document: &mut toml_edit::DocumentMut,
    config: &Config,
) -> std::io::Result<()> {
    let set_value = |doc: &mut toml_edit::DocumentMut, key: &str, mut value: toml_edit::Value| {
        if let Some(old) = doc.get(key).and_then(toml_edit::Item::as_value) {
            if (old.is_bool() && old.as_bool() == value.as_bool())
                || (old.is_integer() && old.as_integer() == value.as_integer())
                || (old.is_str() && old.as_str() == value.as_str())
            {
                return;
            }
            *value.decor_mut() = old.decor().clone();
        }
        doc[key] = toml_edit::Item::Value(value);
    };
    let set_bool = |doc: &mut toml_edit::DocumentMut, key: &str, value: bool| {
        set_value(doc, key, value.into())
    };
    let set_int = |doc: &mut toml_edit::DocumentMut, key: &str, value: i32| {
        set_value(doc, key, i64::from(value).into())
    };
    let set_str = |doc: &mut toml_edit::DocumentMut, key: &str, value: &str| {
        set_value(doc, key, value.into())
    };
    set_bool(document, "logging_enabled", config.logging_enabled);
    set_bool(document, "nosleep_enabled", config.nosleep_enabled);
    set_bool(document, "keep_screen_on", config.keep_screen_on);
    set_bool(document, "nosleep_on_battery", config.nosleep_on_battery);
    set_int(
        document,
        "nosleep_battery_threshold",
        config.nosleep_battery_threshold,
    );
    set_bool(
        document,
        "nosleep_pause_on_lock",
        config.nosleep_pause_on_lock,
    );
    set_bool(document, "idle_enabled", config.idle_enabled);
    set_int(
        document,
        "idle_timeout_minutes",
        config.idle_timeout_minutes,
    );
    set_str(document, "idle_action", &config.idle_action);
    set_int(
        document,
        "idle_warning_seconds",
        config.idle_warning_seconds,
    );
    set_bool(
        document,
        "idle_enhanced_monitor",
        config.idle_enhanced_monitor,
    );
    set_bool(
        document,
        "idle_pause_fullscreen",
        config.idle_pause_fullscreen,
    );
    set_bool(document, "automation_enabled", config.automation_enabled);
    set_bool(document, "hotkeys_enabled", config.hotkeys_enabled);
    set_bool(document, "lock_keys_enabled", config.lock_keys_enabled);
    set_bool(
        document,
        "lock_keys_caps_enabled",
        config.lock_keys_caps_enabled,
    );
    set_bool(
        document,
        "lock_keys_num_enabled",
        config.lock_keys_num_enabled,
    );
    set_bool(
        document,
        "lock_keys_scroll_enabled",
        config.lock_keys_scroll_enabled,
    );
    set_bool(
        document,
        "lock_keys_skip_fullscreen",
        config.lock_keys_skip_fullscreen,
    );
    set_bool(document, "key_hud_enabled", config.key_hud_enabled);
    set_str(document, "key_hud_filter", &config.key_hud_filter);
    set_bool(document, "key_hud_mod_accent", config.key_hud_mod_accent);
    set_bool(
        document,
        "key_hud_icon_symbols",
        config.key_hud_icon_symbols,
    );
    set_bool(document, "key_hud_mouse_combo", config.key_hud_mouse_combo);
    set_int(document, "key_hud_max_history", config.key_hud_max_history);
    set_int(document, "key_hud_duration_ms", config.key_hud_duration_ms);
    set_bool(
        document,
        "key_hud_password_safe",
        config.key_hud_password_safe,
    );
    set_str(document, "key_hud_hotkey", &config.key_hud_hotkey);
    set_str(document, "hud_style", &config.hud_style);
    set_str(document, "hud_animation", &config.hud_animation);
    set_str(document, "hud_size", &config.hud_size);
    set_str(document, "hud_anchor", &config.hud_anchor);
    set_str(document, "hud_monitor", &config.hud_monitor);
    set_bool(
        document,
        "ctx_enh_copy_content",
        config.ctx_enh_copy_content,
    );
    set_bool(document, "ctx_enh_file_hash", config.ctx_enh_file_hash);
    set_bool(document, "ctx_enh_perm_delete", config.ctx_enh_perm_delete);
    set_bool(
        document,
        "ctx_enh_open_terminal",
        config.ctx_enh_open_terminal,
    );
    set_bool(
        document,
        "ctx_enh_open_admin_terminal",
        config.ctx_enh_open_admin_terminal,
    );
    set_bool(
        document,
        "ctx_enh_take_ownership",
        config.ctx_enh_take_ownership,
    );
    set_bool(
        document,
        "ctx_enh_toggle_hidden",
        config.ctx_enh_toggle_hidden,
    );
    set_bool(document, "ctx_enh_reg_dll", config.ctx_enh_reg_dll);
    set_bool(document, "ctx_enh_unblock", config.ctx_enh_unblock);
    set_bool(document, "ctx_enh_copy_tree", config.ctx_enh_copy_tree);
    set_bool(
        document,
        "ctx_enh_tree_dirs_only",
        config.ctx_enh_tree_dirs_only,
    );
    set_int(
        document,
        "ctx_enh_tree_max_depth",
        config.ctx_enh_tree_max_depth,
    );
    set_bool(
        document,
        "ctx_enh_tree_ignore_noise",
        config.ctx_enh_tree_ignore_noise,
    );
    set_bool(document, "find_mouse_enabled", config.find_mouse_enabled);
    set_str(document, "find_mouse_trigger", &config.find_mouse_trigger);
    set_str(document, "find_mouse_size", &config.find_mouse_size);
    set_bool(
        document,
        "find_mouse_skip_fullscreen",
        config.find_mouse_skip_fullscreen,
    );
    set_bool(
        document,
        "theme_switch_enabled",
        config.theme_switch_enabled,
    );
    set_str(document, "theme_mode", &config.theme_mode);
    set_str(document, "theme_light_time", &config.theme_light_time);
    set_str(document, "theme_dark_time", &config.theme_dark_time);
    set_bool(
        document,
        "theme_ip_location_enabled",
        config.theme_ip_location_enabled,
    );
    set_bool(
        document,
        "theme_dark_on_battery",
        config.theme_dark_on_battery,
    );
    set_bool(
        document,
        "theme_skip_fullscreen",
        config.theme_skip_fullscreen,
    );
    set_str(
        document,
        "theme_light_wallpaper",
        &config.theme_light_wallpaper,
    );
    set_str(
        document,
        "theme_dark_wallpaper",
        &config.theme_dark_wallpaper,
    );
    {
        // Compare structurally so TOML decor (leading spaces or inline
        // comments) never triggers a spurious rewrite of an unchanged list.
        let unchanged = document
            .get("theme_wallpapers")
            .and_then(toml_edit::Item::as_array)
            .is_some_and(|arr| {
                arr.len() == config.theme_wallpapers.len()
                    && arr
                        .iter()
                        .zip(config.theme_wallpapers.iter())
                        .all(|(v, expected)| v.as_str() == Some(expected.as_str()))
            });
        if !unchanged {
            let array = toml_edit::Array::from_iter(config.theme_wallpapers.iter().cloned());
            let mut value = toml_edit::Value::Array(array);
            // Carry the old decor over (set_value parity): an inline comment
            // after the array must survive a content change.
            if let Some(old) = document
                .get("theme_wallpapers")
                .and_then(toml_edit::Item::as_value)
            {
                *value.decor_mut() = old.decor().clone();
            }
            document["theme_wallpapers"] = toml_edit::Item::Value(value);
        }
    }
    set_str(
        document,
        "theme_light_cursor_scheme",
        &config.theme_light_cursor_scheme,
    );
    set_str(
        document,
        "theme_dark_cursor_scheme",
        &config.theme_dark_cursor_scheme,
    );
    set_str(
        document,
        "theme_restore_wallpaper",
        &config.theme_restore_wallpaper,
    );
    set_str(
        document,
        "theme_restore_cursor",
        &config.theme_restore_cursor,
    );
    set_bool(
        document,
        "update_check_enabled",
        config.update_check_enabled,
    );
    set_bool(document, "ctx_menu_enabled", config.ctx_menu_enabled);
    set_bool(document, "ctx_copy_enabled", config.ctx_copy_enabled);
    set_str(document, "ctx_copy_quote", &config.ctx_copy_quote);
    set_str(document, "ctx_copy_separator", &config.ctx_copy_separator);
    set_bool(document, "ctx_win11_classic", config.ctx_win11_classic);
    set_bool(document, "ctx_rules_submenu", config.ctx_rules_submenu);
    set_bool(document, "ctx_menu_grouped", config.ctx_menu_grouped);
    set_str(document, "language", &config.language);

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let mut tmp = parent
        .canonicalize()
        .unwrap_or_else(|_| parent.to_path_buf());
    tmp.push(format!(
        ".{}-{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config"),
        std::process::id()
    ));
    let text = document.to_string();
    if std::fs::read_to_string(path).is_ok_and(|original| original == text) {
        return Ok(());
    }
    // Keep the last on-disk state as a sibling .bak: NTFS only journals
    // metadata, so a power cut between data write and rename can leave a
    // zeroed/truncated file — the backup is the user's only way back.
    let mut bak = parent.to_path_buf();
    bak.push(format!(
        "{}.bak",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config")
    ));
    let _ = std::fs::copy(path, &bak);
    let result = (|| {
        // sync_all before the rename: without the flush barrier the rename
        // can be journaled ahead of the data blocks.
        let mut file = std::fs::File::create(&tmp)?;
        std::io::Write::write_all(&mut file, text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result?;
    Ok(())
}

#[cfg(test)]
mod embedded_template_tests {
    use super::{Config, TEMPLATE, read_config};
    #[test]
    fn embedded_template_parses() {
        TEMPLATE
            .parse::<toml_edit::DocumentMut>()
            .expect("embedded template must parse");
    }
    #[test]
    fn embedded_template_matches_defaults() {
        let document = TEMPLATE
            .parse::<toml_edit::DocumentMut>()
            .expect("embedded template must parse");
        let mut bad_fields = Vec::new();
        let parsed = read_config(&document, Config::default(), &mut bad_fields).sanitized();
        assert!(
            bad_fields.is_empty(),
            "template has mistyped fields: {bad_fields:?}"
        );
        assert_eq!(parsed, Config::default());
    }
}

#[cfg(test)]
mod save_tests {
    use super::*;
    #[test]
    fn idle_warning_below_minimum_sanitizes_upward() {
        // 0 used to mean "silent execution"; the idle path now shares the
        // automation rules' cancellable-countdown minimum.
        let config = Config {
            idle_warning_seconds: 0,
            ..Config::default()
        }
        .sanitized();
        assert_eq!(
            config.idle_warning_seconds,
            crate::automation::MIN_WARNING_SECONDS
        );
    }
    #[test]
    fn mistyped_fields_surface_in_load_error_and_fall_back() {
        let path = std::env::temp_dir().join(format!(
            "idletrigger-mistyped-{}-{}.toml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(
            &path,
            "idle_timeout_minutes = \"30\"
",
        )
        .unwrap();
        let loaded = load(&path);
        std::fs::remove_file(&path).unwrap();
        // Field-level mistakes are a soft warning, not a load failure: the
        // document parses and one save repairs the offenders.
        assert!(loaded.load_error.is_none());
        assert!(
            loaded
                .field_errors
                .as_deref()
                .is_some_and(|err| err.contains("idle_timeout_minutes"))
        );
        assert_eq!(loaded.config.idle_timeout_minutes, 30); // default, not the string
    }
    #[test]
    fn empty_file_is_a_load_error_not_a_fresh_install() {
        // A zero-byte file is a truncated save (power cut), not a missing
        // config: loading it as defaults would let the next save overwrite
        // the committed .bak with pure defaults. It must surface as a load
        // error so the runtime refuses to save until it is repaired.
        let path = std::env::temp_dir().join(format!(
            "idletrigger-empty-{}-{}.toml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&path, "  \n\t").unwrap();
        let loaded = load(&path);
        std::fs::remove_file(&path).unwrap();
        assert!(
            loaded
                .load_error
                .as_deref()
                .is_some_and(|err| err.contains("empty"))
        );
        assert!(!loaded.created_from_template);
    }
    #[test]
    fn wallpaper_library_keeps_good_entries_beside_bad_ones() {
        let path = std::env::temp_dir().join(format!(
            "idletrigger-walllib-{}-{}.toml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(
            &path,
            "theme_wallpapers = [\"C:\\\\a.png\", 7, \"C:\\\\b.png\"]
",
        )
        .unwrap();
        let loaded = load(&path);
        std::fs::remove_file(&path).unwrap();
        // The well-formed entries survive; only the bad element is flagged.
        assert_eq!(
            loaded.config.theme_wallpapers,
            vec!["C:\\a.png".to_string(), "C:\\b.png".to_string()]
        );
        assert!(
            loaded
                .field_errors
                .as_deref()
                .is_some_and(|err| err.contains("theme_wallpapers"))
        );
    }
    #[test]
    fn save_load_preserves_comments_and_ui_limits() {
        let path = std::env::temp_dir().join(format!(
            "idletrigger-roundtrip-{}-{}.toml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut doc: toml_edit::DocumentMut =
            "# user note\nnosleep_enabled = false # inline note\ncustom = 42\n"
                .parse()
                .unwrap();
        let config = Config {
            nosleep_enabled: true,
            idle_timeout_minutes: 10080,
            idle_warning_seconds: 3600,
            nosleep_battery_threshold: 0,
            ..Config::default()
        };
        save(&path, &mut doc, &config).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let loaded = load(&path);
        std::fs::remove_file(&path).unwrap();
        assert!(text.contains("nosleep_enabled = true # inline note"));
        assert!(text.contains("# user note"));
        assert_eq!(loaded.document["custom"].as_integer(), Some(42));
        assert_eq!(loaded.config.idle_timeout_minutes, 10080);
        assert_eq!(loaded.config.idle_warning_seconds, 3600);
        assert_eq!(loaded.config.nosleep_battery_threshold, 0);
    }
    #[test]
    fn every_config_field_roundtrips_through_save() {
        // Every field set non-default with no `..Default` spread: adding a
        // Config field must extend this literal (compilation fails otherwise),
        // so a field missed in read_config or the save path fails here instead
        // of silently keeping its default.
        let config = Config {
            language: "en".into(),
            logging_enabled: true,
            nosleep_enabled: true,
            keep_screen_on: true,
            nosleep_on_battery: true,
            nosleep_battery_threshold: 55,
            nosleep_pause_on_lock: true,
            idle_enabled: true,
            idle_timeout_minutes: 120,
            idle_action: "hibernate".into(),
            idle_warning_seconds: 45,
            idle_enhanced_monitor: true,
            idle_pause_fullscreen: false,
            automation_enabled: false,
            hotkeys_enabled: true,
            lock_keys_enabled: true,
            lock_keys_caps_enabled: false,
            lock_keys_num_enabled: false,
            lock_keys_scroll_enabled: false,
            lock_keys_skip_fullscreen: false,
            key_hud_enabled: true,
            key_hud_filter: "all".into(),
            key_hud_mod_accent: false,
            key_hud_icon_symbols: false,
            key_hud_mouse_combo: false,
            key_hud_max_history: 4,
            key_hud_duration_ms: 2400,
            key_hud_password_safe: false,
            key_hud_hotkey: "Ctrl+Alt+K".into(),
            hud_style: "mechanical".into(),
            hud_animation: "pop".into(),
            hud_size: "lg".into(),
            hud_anchor: "br".into(),
            hud_monitor: "cursor".into(),
            ctx_enh_copy_content: true,
            ctx_enh_file_hash: true,
            ctx_enh_perm_delete: true,
            ctx_enh_open_terminal: true,
            ctx_enh_open_admin_terminal: true,
            ctx_enh_take_ownership: true,
            ctx_enh_toggle_hidden: true,
            ctx_enh_reg_dll: true,
            ctx_enh_unblock: true,
            ctx_enh_copy_tree: true,
            ctx_enh_tree_dirs_only: true,
            ctx_enh_tree_max_depth: 6,
            ctx_enh_tree_ignore_noise: false,
            find_mouse_enabled: true,
            find_mouse_trigger: "both".into(),
            find_mouse_size: "lg".into(),
            find_mouse_skip_fullscreen: false,
            theme_switch_enabled: true,
            theme_mode: "fixed".into(),
            theme_light_time: "06:30".into(),
            theme_dark_time: "20:30".into(),
            theme_ip_location_enabled: true,
            theme_dark_on_battery: true,
            theme_skip_fullscreen: false,
            theme_light_wallpaper: "C:\\walls\\day.jpg".into(),
            theme_dark_wallpaper: "D:\\pics\\night.png".into(),
            theme_wallpapers: vec!["C:\\walls\\day.jpg".into(), "D:\\pics\\night.png".into()],
            theme_light_cursor_scheme: "Windows Standard".into(),
            theme_dark_cursor_scheme: "Windows Black".into(),
            theme_restore_wallpaper: "picture\tfill\tMON1\tC:\\walls\\orig.jpg".into(),
            theme_restore_cursor: "No Scheme\t\tC:\\c\\a.cur".into(),
            update_check_enabled: false,
            ctx_menu_enabled: true,
            ctx_copy_enabled: false,
            ctx_copy_quote: "always".into(),
            ctx_copy_separator: "space".into(),
            ctx_win11_classic: true,
            ctx_rules_submenu: true,
            ctx_menu_grouped: false,
        };
        let path = std::env::temp_dir().join(format!(
            "idletrigger-full-field-{}-{}.toml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut doc: toml_edit::DocumentMut = "custom = 7\n".parse().unwrap();
        save(&path, &mut doc, &config).unwrap();
        let loaded = load(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(loaded.config, config);
        assert_eq!(loaded.document["custom"].as_integer(), Some(7));
    }
    #[test]
    fn failed_save_does_not_publish_candidate_document() {
        let mut doc: toml_edit::DocumentMut =
            "nosleep_enabled = false # preserved\n".parse().unwrap();
        let original = doc.to_string();
        let config = Config {
            nosleep_enabled: true,
            ..Config::default()
        };
        let missing = std::env::temp_dir().join(format!(
            "idletrigger-no-parent-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        assert!(save(&missing.join("config.toml"), &mut doc, &config).is_err());
        assert_eq!(doc.to_string(), original);
    }
}
