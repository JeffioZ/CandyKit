//! Centralized Win32 global hotkey multiplexer.
//!
//! Prevents ID collisions and OS-level registration conflicts as built-in
//! modules and future plugins register global shortcuts.

use std::collections::BTreeMap;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HotkeyBinding {
    pub module_id: String,
    pub action_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredHotkey {
    pub id: i32,
    pub spec: String,
    pub mods: u32,
    pub vk: u32,
    pub binding: HotkeyBinding,
}

/// Manages all Win32 global hotkeys bound to one message-pumping host HWND.
pub struct HotkeyRegistry {
    next_id: i32,
    by_id: BTreeMap<i32, RegisteredHotkey>,
    by_binding: BTreeMap<HotkeyBinding, i32>,
}

impl Default for HotkeyRegistry {
    fn default() -> Self {
        Self {
            next_id: 100,
            by_id: BTreeMap::new(),
            by_binding: BTreeMap::new(),
        }
    }
}

impl HotkeyRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or replaces the hotkey for `(module_id, action_id)`.
    /// Empty `spec` unregisters any existing binding.
    pub fn set_binding(
        &mut self,
        hwnd: HWND,
        module_id: impl Into<String>,
        action_id: impl Into<String>,
        spec: &str,
    ) -> Result<(), String> {
        let binding = HotkeyBinding {
            module_id: module_id.into(),
            action_id: action_id.into(),
        };

        // Unregister existing binding first if present.
        self.unregister(hwnd, &binding);

        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return Ok(());
        }

        let Some((mods, vk)) = candykit_core::key_hud::parse_hotkey_spec(trimmed) else {
            return Err(format!("invalid hotkey spec: {trimmed}"));
        };

        // Win32 application hotkey IDs must stay within 0x0000..=0xBFFF;
        // wrap inside 100..=0xBFFF and skip IDs still held by live bindings.
        let mut id = self.next_id;
        for _ in 0..0xBFFF {
            if !self.by_id.contains_key(&id) {
                break;
            }
            id = if id >= 0xBFFF { 100 } else { id + 1 };
        }
        self.next_id = if id >= 0xBFFF { 100 } else { id + 1 };

        let flags = HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT;
        unsafe { RegisterHotKey(Some(hwnd), id, flags, u32::from(vk)) }
            .map_err(|_| format!("hotkey `{trimmed}` is already in use by another app"))?;

        let entry = RegisteredHotkey {
            id,
            spec: trimmed.to_string(),
            mods,
            vk: u32::from(vk),
            binding: binding.clone(),
        };
        self.by_id.insert(id, entry);
        self.by_binding.insert(binding, id);
        Ok(())
    }

    pub fn unregister(&mut self, hwnd: HWND, binding: &HotkeyBinding) {
        if let Some(id) = self.by_binding.remove(binding) {
            self.by_id.remove(&id);
            if !hwnd.is_invalid() {
                unsafe {
                    let _ = UnregisterHotKey(Some(hwnd), id);
                }
            }
        }
    }

    pub fn unregister_all(&mut self, hwnd: HWND) {
        for id in self.by_id.keys().copied() {
            if !hwnd.is_invalid() {
                unsafe {
                    let _ = UnregisterHotKey(Some(hwnd), id);
                }
            }
        }
        self.by_id.clear();
        self.by_binding.clear();
    }

    pub fn resolve(&self, id: i32) -> Option<&HotkeyBinding> {
        self.by_id.get(&id).map(|entry| &entry.binding)
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}
