//! Isolated one-time migrator from CandyKit v3.x flat `config.toml` to the
//! v4 sectioned `AppConfig` schema.
//!
//! Kept in a standalone module with zero coupling to runtime services so it can
//! be removed cleanly in a future major release.

use candypack::Unpack;

use super::{
    AppConfig, AppSection, AutomationSection, CopyPathConfig, CtxEnhanceConfig, CtxSection,
    FindMouseConfig, HudSection, IdleSection, KeyCastConfig, LockKeysConfig, PowerSection,
    SCHEMA_VERSION, ThemeSection, types::*,
};
use crate::automation::Rule;
use crate::ctx_menu::CtxRule;

#[derive(Debug, Default, Unpack)]
#[pack(default)]
struct V3FlatConfig {
    language: Option<String>,
    logging_enabled: Option<bool>,
    update_check_enabled: Option<bool>,
    hotkeys_enabled: Option<bool>,

    nosleep_enabled: Option<bool>,
    keep_screen_on: Option<bool>,
    nosleep_on_battery: Option<bool>,
    nosleep_battery_threshold: Option<i32>,
    nosleep_pause_on_lock: Option<bool>,

    idle_enabled: Option<bool>,
    idle_timeout_minutes: Option<i32>,
    idle_action: Option<String>,
    idle_warning_seconds: Option<i32>,
    idle_enhanced_monitor: Option<bool>,
    idle_pause_fullscreen: Option<bool>,

    automation_enabled: Option<bool>,
    automation_rules: Vec<Rule>,

    theme_switch_enabled: Option<bool>,
    theme_mode: Option<String>,
    theme_light_time: Option<String>,
    theme_dark_time: Option<String>,
    theme_ip_location_enabled: Option<bool>,
    theme_dark_on_battery: Option<bool>,
    theme_skip_fullscreen: Option<bool>,
    theme_light_wallpaper: Option<String>,
    theme_dark_wallpaper: Option<String>,
    theme_wallpapers: Option<Vec<String>>,
    theme_light_cursor_scheme: Option<String>,
    theme_dark_cursor_scheme: Option<String>,
    theme_restore_wallpaper: Option<String>,
    theme_restore_cursor: Option<String>,

    lock_keys_enabled: Option<bool>,
    lock_keys_caps_enabled: Option<bool>,
    lock_keys_num_enabled: Option<bool>,
    lock_keys_scroll_enabled: Option<bool>,
    lock_keys_skip_fullscreen: Option<bool>,

    key_hud_enabled: Option<bool>,
    key_hud_filter: Option<String>,
    key_hud_mod_accent: Option<bool>,
    key_hud_icon_symbols: Option<bool>,
    key_hud_mouse_combo: Option<bool>,
    key_hud_max_history: Option<i32>,
    key_hud_duration_ms: Option<i32>,
    key_hud_password_safe: Option<bool>,
    key_hud_hotkey: Option<String>,

    hud_style: Option<String>,
    hud_animation: Option<String>,
    hud_size: Option<String>,
    hud_anchor: Option<String>,
    hud_monitor: Option<String>,

    find_mouse_enabled: Option<bool>,
    find_mouse_trigger: Option<String>,
    find_mouse_size: Option<String>,
    find_mouse_skip_fullscreen: Option<bool>,

    ctx_menu_enabled: Option<bool>,
    ctx_copy_enabled: Option<bool>,
    ctx_copy_quote: Option<String>,
    ctx_copy_separator: Option<String>,
    ctx_win11_classic: Option<bool>,
    ctx_rules_submenu: Option<bool>,
    ctx_menu_grouped: Option<bool>,
    ctx_rules: Vec<CtxRule>,

    ctx_enh_copy_content: Option<bool>,
    ctx_enh_file_hash: Option<bool>,
    ctx_enh_perm_delete: Option<bool>,
    ctx_enh_open_terminal: Option<bool>,
    ctx_enh_open_admin_terminal: Option<bool>,
    ctx_enh_take_ownership: Option<bool>,
    ctx_enh_toggle_hidden: Option<bool>,
    ctx_enh_reg_dll: Option<bool>,
    ctx_enh_unblock: Option<bool>,
    ctx_enh_copy_tree: Option<bool>,
    ctx_enh_tree_dirs_only: Option<bool>,
    ctx_enh_tree_max_depth: Option<i32>,
    ctx_enh_tree_ignore_noise: Option<bool>,
}

/// Converts a CandyKit v3.x flat TOML string into a sanitized v4 `AppConfig`.
pub fn parse_v3_toml(raw: &str) -> Result<AppConfig, String> {
    let flat: V3FlatConfig = candypack::toml::from_str(raw).map_err(|err| err.to_string())?;
    let def = AppConfig::default();

    let cfg = AppConfig {
        schema_version: SCHEMA_VERSION,
        app: AppSection {
            language: flat
                .language
                .as_deref()
                .map(Language::from_str_lossy)
                .unwrap_or(def.app.language),
            logging: flat.logging_enabled.unwrap_or(def.app.logging),
            update_check: flat.update_check_enabled.unwrap_or(def.app.update_check),
            hotkeys_enabled: flat.hotkeys_enabled.unwrap_or(def.app.hotkeys_enabled),
        },
        power: PowerSection {
            stay_awake: flat.nosleep_enabled.unwrap_or(def.power.stay_awake),
            keep_screen_on: flat.keep_screen_on.unwrap_or(def.power.keep_screen_on),
            allow_on_battery: flat
                .nosleep_on_battery
                .unwrap_or(def.power.allow_on_battery),
            battery_threshold: flat
                .nosleep_battery_threshold
                .unwrap_or(def.power.battery_threshold),
            pause_on_lock: flat
                .nosleep_pause_on_lock
                .unwrap_or(def.power.pause_on_lock),
        },
        idle: IdleSection {
            enabled: flat.idle_enabled.unwrap_or(def.idle.enabled),
            timeout_minutes: flat
                .idle_timeout_minutes
                .unwrap_or(def.idle.timeout_minutes),
            action: flat
                .idle_action
                .as_deref()
                .map(SystemAction::from_str_lossy)
                .unwrap_or(def.idle.action),
            warning_seconds: flat
                .idle_warning_seconds
                .unwrap_or(def.idle.warning_seconds),
            enhanced_monitor: flat
                .idle_enhanced_monitor
                .unwrap_or(def.idle.enhanced_monitor),
            pause_fullscreen: flat
                .idle_pause_fullscreen
                .unwrap_or(def.idle.pause_fullscreen),
        },
        automation: AutomationSection {
            enabled: flat.automation_enabled.unwrap_or(def.automation.enabled),
            rules: flat.automation_rules,
        },
        theme: ThemeSection {
            enabled: flat.theme_switch_enabled.unwrap_or(def.theme.enabled),
            mode: flat
                .theme_mode
                .as_deref()
                .map(ThemeMode::from_str_lossy)
                .unwrap_or(def.theme.mode),
            light_time: flat.theme_light_time.unwrap_or(def.theme.light_time),
            dark_time: flat.theme_dark_time.unwrap_or(def.theme.dark_time),
            ip_location: flat
                .theme_ip_location_enabled
                .unwrap_or(def.theme.ip_location),
            dark_on_battery: flat
                .theme_dark_on_battery
                .unwrap_or(def.theme.dark_on_battery),
            skip_fullscreen: flat
                .theme_skip_fullscreen
                .unwrap_or(def.theme.skip_fullscreen),
            light_wallpaper: flat
                .theme_light_wallpaper
                .unwrap_or(def.theme.light_wallpaper),
            dark_wallpaper: flat
                .theme_dark_wallpaper
                .unwrap_or(def.theme.dark_wallpaper),
            wallpapers: flat.theme_wallpapers.unwrap_or(def.theme.wallpapers),
            light_cursor_scheme: flat
                .theme_light_cursor_scheme
                .unwrap_or(def.theme.light_cursor_scheme),
            dark_cursor_scheme: flat
                .theme_dark_cursor_scheme
                .unwrap_or(def.theme.dark_cursor_scheme),
            restore_wallpaper: flat
                .theme_restore_wallpaper
                .unwrap_or(def.theme.restore_wallpaper),
            restore_cursor: flat
                .theme_restore_cursor
                .unwrap_or(def.theme.restore_cursor),
        },
        hud: HudSection {
            style: flat
                .hud_style
                .as_deref()
                .map(HudStyle::from_str_lossy)
                .unwrap_or(def.hud.style),
            animation: flat
                .hud_animation
                .as_deref()
                .map(HudAnimation::from_str_lossy)
                .unwrap_or(def.hud.animation),
            size: flat
                .hud_size
                .as_deref()
                .map(HudSize::from_str_lossy)
                .unwrap_or(def.hud.size),
            anchor: flat
                .hud_anchor
                .as_deref()
                .map(HudAnchor::from_str_lossy)
                .unwrap_or(def.hud.anchor),
            monitor: flat
                .hud_monitor
                .as_deref()
                .map(HudMonitor::from_str_lossy)
                .unwrap_or(def.hud.monitor),
            lock_keys: LockKeysConfig {
                enabled: flat.lock_keys_enabled.unwrap_or(def.hud.lock_keys.enabled),
                caps: flat
                    .lock_keys_caps_enabled
                    .unwrap_or(def.hud.lock_keys.caps),
                num: flat.lock_keys_num_enabled.unwrap_or(def.hud.lock_keys.num),
                scroll: flat
                    .lock_keys_scroll_enabled
                    .unwrap_or(def.hud.lock_keys.scroll),
                skip_fullscreen: flat
                    .lock_keys_skip_fullscreen
                    .unwrap_or(def.hud.lock_keys.skip_fullscreen),
            },
            key_cast: KeyCastConfig {
                enabled: flat.key_hud_enabled.unwrap_or(def.hud.key_cast.enabled),
                filter: flat
                    .key_hud_filter
                    .as_deref()
                    .map(KeyHudFilter::from_str_lossy)
                    .unwrap_or(def.hud.key_cast.filter),
                mod_accent: flat
                    .key_hud_mod_accent
                    .unwrap_or(def.hud.key_cast.mod_accent),
                icon_symbols: flat
                    .key_hud_icon_symbols
                    .unwrap_or(def.hud.key_cast.icon_symbols),
                mouse_combo: flat
                    .key_hud_mouse_combo
                    .unwrap_or(def.hud.key_cast.mouse_combo),
                max_history: flat
                    .key_hud_max_history
                    .unwrap_or(def.hud.key_cast.max_history),
                duration_ms: flat
                    .key_hud_duration_ms
                    .unwrap_or(def.hud.key_cast.duration_ms),
                password_safe: flat
                    .key_hud_password_safe
                    .unwrap_or(def.hud.key_cast.password_safe),
                hotkey: flat.key_hud_hotkey.unwrap_or(def.hud.key_cast.hotkey),
            },
            find_mouse: FindMouseConfig {
                enabled: flat
                    .find_mouse_enabled
                    .unwrap_or(def.hud.find_mouse.enabled),
                trigger: flat
                    .find_mouse_trigger
                    .as_deref()
                    .map(FindMouseTrigger::from_str_lossy)
                    .unwrap_or(def.hud.find_mouse.trigger),
                size: flat
                    .find_mouse_size
                    .as_deref()
                    .map(HudSize::from_str_lossy)
                    .unwrap_or(def.hud.find_mouse.size),
                skip_fullscreen: flat
                    .find_mouse_skip_fullscreen
                    .unwrap_or(def.hud.find_mouse.skip_fullscreen),
            },
        },
        ctx: CtxSection {
            enabled: flat.ctx_menu_enabled.unwrap_or(def.ctx.enabled),
            win11_classic: flat.ctx_win11_classic.unwrap_or(def.ctx.win11_classic),
            rules_submenu: flat.ctx_rules_submenu.unwrap_or(def.ctx.rules_submenu),
            grouped: flat.ctx_menu_grouped.unwrap_or(def.ctx.grouped),
            copy: CopyPathConfig {
                enabled: flat.ctx_copy_enabled.unwrap_or(def.ctx.copy.enabled),
                quote: flat
                    .ctx_copy_quote
                    .as_deref()
                    .map(CopyQuote::from_str_lossy)
                    .unwrap_or(def.ctx.copy.quote),
                separator: flat
                    .ctx_copy_separator
                    .as_deref()
                    .map(CopySeparator::from_str_lossy)
                    .unwrap_or(def.ctx.copy.separator),
            },
            enhance: CtxEnhanceConfig {
                copy_content: flat
                    .ctx_enh_copy_content
                    .unwrap_or(def.ctx.enhance.copy_content),
                file_hash: flat.ctx_enh_file_hash.unwrap_or(def.ctx.enhance.file_hash),
                perm_delete: flat
                    .ctx_enh_perm_delete
                    .unwrap_or(def.ctx.enhance.perm_delete),
                open_terminal: flat
                    .ctx_enh_open_terminal
                    .unwrap_or(def.ctx.enhance.open_terminal),
                open_admin_terminal: flat
                    .ctx_enh_open_admin_terminal
                    .unwrap_or(def.ctx.enhance.open_admin_terminal),
                take_ownership: flat
                    .ctx_enh_take_ownership
                    .unwrap_or(def.ctx.enhance.take_ownership),
                toggle_hidden: flat
                    .ctx_enh_toggle_hidden
                    .unwrap_or(def.ctx.enhance.toggle_hidden),
                reg_dll: flat.ctx_enh_reg_dll.unwrap_or(def.ctx.enhance.reg_dll),
                unblock: flat.ctx_enh_unblock.unwrap_or(def.ctx.enhance.unblock),
                copy_tree: flat.ctx_enh_copy_tree.unwrap_or(def.ctx.enhance.copy_tree),
                tree_dirs_only: flat
                    .ctx_enh_tree_dirs_only
                    .unwrap_or(def.ctx.enhance.tree_dirs_only),
                tree_max_depth: flat
                    .ctx_enh_tree_max_depth
                    .unwrap_or(def.ctx.enhance.tree_max_depth),
                tree_ignore_noise: flat
                    .ctx_enh_tree_ignore_noise
                    .unwrap_or(def.ctx.enhance.tree_ignore_noise),
            },
            rules: flat.ctx_rules,
        },
        github: def.github,
        monitor: def.monitor,
        hosts: def.hosts,
        agent_usage: def.agent_usage,
        extensions: Default::default(),
    };

    Ok(cfg.sanitized())
}
