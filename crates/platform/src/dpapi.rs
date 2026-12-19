//! Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`) wrapper for
//! storing user-scoped secrets (such as a GitHub PAT) encrypted at rest.
//!
//! Plaintext secrets are never written to `config.toml` or logs.

use std::io::Write;
use std::path::Path;

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::PCWSTR;

/// Encrypts `plaintext` with the current Windows user's DPAPI key.
pub fn protect_bytes(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    if plaintext.is_empty() {
        return Ok(Vec::new());
    }
    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: plaintext.len().min(u32::MAX as usize) as u32,
            pbData: plaintext.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(
            &input,
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|e| format!("CryptProtectData failed: {e}"))?;

        if output.pbData.is_null() || output.cbData == 0 {
            return Err("CryptProtectData returned empty buffer".into());
        }
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(result)
    }
}

/// Decrypts a DPAPI blob created by [`protect_bytes`].
pub fn unprotect_bytes(ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    if ciphertext.is_empty() {
        return Ok(Vec::new());
    }
    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: ciphertext.len().min(u32::MAX as usize) as u32,
            pbData: ciphertext.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|e| format!("CryptUnprotectData failed: {e}"))?;

        if output.pbData.is_null() {
            return Ok(Vec::new());
        }
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let result = slice.to_vec();
        // Zero out plaintext buffer before freeing.
        std::ptr::write_bytes(output.pbData, 0, output.cbData as usize);
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(result)
    }
}

/// Atomically writes a DPAPI-encrypted UTF-8 secret to `path`.
/// If `secret` is empty, removes the file if it exists.
pub fn save_dpapi_secret(path: &Path, secret: &str) -> Result<(), String> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        if path.exists() {
            std::fs::remove_file(path).map_err(|e| format!("remove secret failed: {e}"))?;
        }
        return Ok(());
    }
    let encrypted = protect_bytes(trimmed.as_bytes())?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
    }
    let tmp = path.with_file_name(format!(".token-{}.tmp", std::process::id()));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("create temp failed: {e}"))?;
        f.write_all(&encrypted)
            .map_err(|e| format!("write temp failed: {e}"))?;
        let _ = f.sync_all();
    }
    if let Err(err) = std::fs::rename(&tmp, path) {
        if path.exists() {
            let _ = std::fs::remove_file(path);
            std::fs::rename(&tmp, path).map_err(|e| format!("rename secret failed: {e}"))?;
        } else {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("rename secret failed: {err}"));
        }
    }
    Ok(())
}

/// Loads and decrypts a DPAPI-encrypted UTF-8 secret from `path`.
/// Returns `Ok(None)` when the file does not exist or is empty.
pub fn load_dpapi_secret(path: &Path) -> Result<Option<String>, String> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("read secret failed: {e}")),
    };
    if bytes.is_empty() {
        return Ok(None);
    }
    let plain = unprotect_bytes(&bytes)?;
    let text =
        String::from_utf8(plain).map_err(|_| "decrypted secret is not valid UTF-8".to_string())?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed.to_string()))
    }
}
