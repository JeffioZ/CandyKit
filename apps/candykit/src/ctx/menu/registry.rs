use super::*;

// ---- Raw registry helpers (HKCU-relative paths only) ---------------------

pub(super) fn open_read(path: &str, root: HKEY, wow64: bool) -> Option<HKEY> {
    let mut hkey = HKEY::default();
    let access = if wow64 {
        KEY_READ | KEY_WOW64_64KEY
    } else {
        KEY_READ
    };
    let opened =
        unsafe { RegOpenKeyExW(root, PCWSTR(wide(path).as_ptr()), None, access, &mut hkey) };
    (opened == ERROR_SUCCESS).then_some(hkey)
}

pub(super) fn read_sz(path: &str, name: Option<&str>) -> Option<String> {
    read_sz_at(HKEY_CURRENT_USER, path, name, true)
}

pub(super) fn read_sz_at(
    root: HKEY,
    path: &str,
    name: Option<&str>,
    wow64: bool,
) -> Option<String> {
    crate::reg::read_sz(root, path, name, wow64)
}

pub(super) fn subkeys(path: &str) -> Vec<String> {
    subkeys_at(HKEY_CURRENT_USER, path, true)
}

pub(super) fn subkeys_at(root: HKEY, path: &str, wow64: bool) -> Vec<String> {
    let Some(hkey) = open_read(path, root, wow64) else {
        return Vec::new();
    };
    let result = (|| {
        let mut count = 0u32;
        let status = unsafe {
            RegQueryInfoKeyW(
                hkey,
                None,
                None,
                None,
                Some(&mut count),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            return Vec::new();
        }
        let mut names = Vec::with_capacity(count as usize);
        for index in 0..count {
            let mut buffer = [0u16; 256];
            let mut len = buffer.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    hkey,
                    index,
                    Some(windows::core::PWSTR(buffer.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if status == ERROR_SUCCESS {
                names.push(String::from_utf16_lossy(&buffer[..len as usize]));
            }
        }
        names
    })();
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    result
}

pub(super) fn write_dword(path: &str, name: Option<&str>, value: u32) -> bool {
    let mut hkey = HKEY::default();
    let created = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(path).as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut hkey,
            None,
        )
    };
    if created != ERROR_SUCCESS {
        return false;
    }
    let value_name = wide(name.unwrap_or(""));
    let name_ptr = if name.is_some() {
        PCWSTR(value_name.as_ptr())
    } else {
        PCWSTR::null()
    };
    let ok = unsafe {
        windows::Win32::System::Registry::RegSetValueExW(
            hkey,
            name_ptr,
            None,
            windows::Win32::System::Registry::REG_DWORD,
            Some(&value.to_le_bytes()),
        )
    } == ERROR_SUCCESS;
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    ok
}

pub(super) fn delete_value(path: &str, name: &str) -> bool {
    let mut hkey = HKEY::default();
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(path).as_ptr()),
            None,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };
    if opened != ERROR_SUCCESS {
        return false;
    }
    // An empty name addresses the key's default value.
    let value_name = wide(name);
    let ptr = if name.is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(value_name.as_ptr())
    };
    let ok = unsafe { RegDeleteValueW(hkey, ptr) } == ERROR_SUCCESS;
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    ok
}

pub(super) fn write_sz(path: &str, name: Option<&str>, value: &str) -> bool {
    let mut hkey = HKEY::default();
    let created = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(path).as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut hkey,
            None,
        )
    };
    if created != ERROR_SUCCESS {
        return false;
    }
    let value_name = wide(name.unwrap_or(""));
    let name_ptr = if name.is_some() {
        PCWSTR(value_name.as_ptr())
    } else {
        PCWSTR::null()
    };
    let value = value.split('\0').next().unwrap_or("");
    let mut wide_val: Vec<u16> = value.encode_utf16().take((1 << 19) - 1).collect();
    wide_val.push(0);
    let data: Vec<u8> = wide_val.into_iter().flat_map(u16::to_le_bytes).collect();
    let ok = unsafe { RegSetValueExW(hkey, name_ptr, None, REG_SZ, Some(&data)) } == ERROR_SUCCESS;
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    ok
}

pub(super) fn delete_tree(path: &str) -> bool {
    let Some((parent, name)) = path.rsplit_once('\\') else {
        return false;
    };
    let mut key = HKEY::default();
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(parent).as_ptr()),
            None,
            KEY_WRITE
                | KEY_READ
                | KEY_WOW64_64KEY
                | windows::Win32::System::Registry::REG_SAM_FLAGS(0x00010000),
            &mut key,
        )
    };
    if opened == ERROR_FILE_NOT_FOUND {
        return true;
    }
    if opened != ERROR_SUCCESS {
        return false;
    }
    let status = unsafe { RegDeleteTreeW(key, PCWSTR(wide(name).as_ptr())) };
    unsafe {
        let _ = RegCloseKey(key);
    }
    status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND
}

pub(super) fn key_exists(path: &str) -> bool {
    let Some(key) = open_read(path, HKEY_CURRENT_USER, true) else {
        return false;
    };
    unsafe {
        let _ = RegCloseKey(key);
    }
    true
}

pub(super) fn read_dword(path: &str, name: &str) -> Option<u32> {
    crate::reg::read_dword(HKEY_CURRENT_USER, path, name, true)
}
