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

        let id = self
            .allocate_id()
            .ok_or_else(|| "no free Win32 hotkey IDs available".to_string())?;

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

    /// Allocates the next unused Win32 application hotkey ID within `100..=0xBFFF`.
    fn allocate_id(&mut self) -> Option<i32> {
        let mut id = self.next_id;
        for _ in 100..=0xBFFF {
            if !self.by_id.contains_key(&id) {
                self.next_id = if id >= 0xBFFF { 100 } else { id + 1 };
                return Some(id);
            }
            id = if id >= 0xBFFF { 100 } else { id + 1 };
        }
        None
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

#[cfg(test)]
mod tests {
    use super::*;

    fn insert_mock(reg: &mut HotkeyRegistry, module: &str, action: &str, spec: &str) -> i32 {
        let id = reg.allocate_id().expect("free hotkey id");
        let binding = HotkeyBinding {
            module_id: module.to_string(),
            action_id: action.to_string(),
        };
        reg.by_id.insert(
            id,
            RegisteredHotkey {
                id,
                spec: spec.to_string(),
                mods: 0,
                vk: 0x41,
                binding: binding.clone(),
            },
        );
        reg.by_binding.insert(binding, id);
        id
    }

    #[test]
    fn allocate_id_wraps_and_skips_occupied_slots() {
        let mut reg = HotkeyRegistry::new();
        reg.next_id = 0xBFFE;
        let a = insert_mock(&mut reg, "m", "a", "Ctrl+A");
        let b = insert_mock(&mut reg, "m", "b", "Ctrl+B");
        assert_eq!(a, 0xBFFE);
        assert_eq!(b, 0xBFFF);

        // Occupy 100 so wrap-around must skip to 101.
        let binding_100 = HotkeyBinding {
            module_id: "m".to_string(),
            action_id: "pinned".to_string(),
        };
        reg.by_id.insert(
            100,
            RegisteredHotkey {
                id: 100,
                spec: "Ctrl+C".to_string(),
                mods: 0,
                vk: 0x43,
                binding: binding_100.clone(),
            },
        );
        reg.by_binding.insert(binding_100, 100);

        assert_eq!(reg.allocate_id(), Some(101));
    }

    #[test]
    fn empty_and_invalid_specs_and_unregister_with_null_hwnd() {
        let mut reg = HotkeyRegistry::new();
        assert!(reg.is_empty());

        let id = insert_mock(&mut reg, "hud", "toggle", "Ctrl+Alt+K");
        assert!(!reg.is_empty());
        assert_eq!(
            reg.resolve(id),
            Some(&HotkeyBinding {
                module_id: "hud".to_string(),
                action_id: "toggle".to_string(),
            })
        );

        // Empty spec clears the binding cleanly even with an invalid HWND.
        assert!(
            reg.set_binding(HWND::default(), "hud", "toggle", "   ")
                .is_ok()
        );
        assert!(reg.is_empty());
        assert_eq!(reg.resolve(id), None);

        // Invalid spec returns an error without mutating registry state.
        assert!(
            reg.set_binding(HWND::default(), "hud", "toggle", "NotAKeySpec")
                .is_err()
        );
        assert!(reg.is_empty());

        insert_mock(&mut reg, "m", "x", "Ctrl+X");
        insert_mock(&mut reg, "m", "y", "Ctrl+Y");
        reg.unregister_all(HWND::default());
        assert!(reg.is_empty());
    }
}
