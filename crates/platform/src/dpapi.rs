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

/// Decrypted UTF-8 secret returned by [`load_dpapi_secret`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedSecret {
    pub value: String,
    /// `true` when decryption succeeded only after falling back to legacy
    /// (no-entropy) DPAPI; callers should re-save with the current entropy.
    pub legacy: bool,
}

fn entropy_blob(entropy: Option<&[u8]>) -> Option<CRYPT_INTEGER_BLOB> {
    entropy
        .filter(|e| !e.is_empty())
        .map(|e| CRYPT_INTEGER_BLOB {
            cbData: e.len().min(u32::MAX as usize) as u32,
            pbData: e.as_ptr() as *mut u8,
        })
}

/// Encrypts `plaintext` with the current Windows user's DPAPI key and optional
/// application-specific `entropy`.
pub fn protect_bytes(plaintext: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    if plaintext.is_empty() {
        return Ok(Vec::new());
    }
    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: plaintext.len().min(u32::MAX as usize) as u32,
            pbData: plaintext.as_ptr() as *mut u8,
        };
        let ent = entropy_blob(entropy);
        let ent_ptr = ent.as_ref().map(|b| b as *const CRYPT_INTEGER_BLOB);
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(
            &input,
            PCWSTR::null(),
            ent_ptr,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|e| format!("CryptProtectData failed: {e}"))?;

        if output.pbData.is_null() {
            return Err("CryptProtectData returned empty buffer".into());
        }
        if output.cbData == 0 {
            let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
            return Err("CryptProtectData returned empty buffer".into());
        }
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(result)
    }
}

/// Decrypts a DPAPI blob created by [`protect_bytes`] using the matching `entropy`.
pub fn unprotect_bytes(ciphertext: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    if ciphertext.is_empty() {
        return Ok(Vec::new());
    }
    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: ciphertext.len().min(u32::MAX as usize) as u32,
            pbData: ciphertext.as_ptr() as *mut u8,
        };
        let ent = entropy_blob(entropy);
        let ent_ptr = ent.as_ref().map(|b| b as *const CRYPT_INTEGER_BLOB);
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(
            &input,
            None,
            ent_ptr,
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
pub fn save_dpapi_secret(path: &Path, secret: &str, entropy: Option<&[u8]>) -> Result<(), String> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        if path.exists() {
            std::fs::remove_file(path).map_err(|e| format!("remove secret failed: {e}"))?;
        }
        return Ok(());
    }
    let encrypted = protect_bytes(trimmed.as_bytes(), entropy)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
    }
    static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".token-{}-{seq}.tmp", std::process::id()));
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
///
/// Returns `Ok(None)` when the file does not exist or is empty.
/// When `entropy` is provided and decryption fails, falls back once to
/// legacy (no-entropy) decryption and reports `legacy = true` on success.
pub fn load_dpapi_secret(
    path: &Path,
    entropy: Option<&[u8]>,
) -> Result<Option<LoadedSecret>, String> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("read secret failed: {e}")),
    };
    if bytes.is_empty() {
        return Ok(None);
    }
    let (plain, legacy) = match unprotect_bytes(&bytes, entropy) {
        Ok(plain) => (plain, false),
        Err(primary_err) => {
            if entropy.is_some_and(|e| !e.is_empty()) {
                match unprotect_bytes(&bytes, None) {
                    Ok(plain) => (plain, true),
                    Err(_) => return Err(primary_err),
                }
            } else {
                return Err(primary_err);
            }
        }
    };
    let text =
        String::from_utf8(plain).map_err(|_| "decrypted secret is not valid UTF-8".to_string())?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(LoadedSecret {
            value: trimmed.to_string(),
            legacy,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_secret_path(tag: &str) -> std::path::PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "candykit-dpapi-test-{tag}-{}-{n}.dpapi",
            std::process::id()
        ))
    }

    #[test]
    fn round_trip_with_entropy_succeeds_and_rejects_missing_entropy() {
        let ent = b"CandyKit.Test.Entropy.v1";
        let cipher = protect_bytes(b"ghp_example_token_12345", Some(ent)).expect("protect");
        let plain = unprotect_bytes(&cipher, Some(ent)).expect("unprotect with entropy");
        assert_eq!(plain, b"ghp_example_token_12345");
        assert!(
            unprotect_bytes(&cipher, None).is_err(),
            "decrypting without entropy must fail"
        );
    }

    #[test]
    fn legacy_no_entropy_file_loads_with_migration_flag() {
        let path = temp_secret_path("legacy");
        let ent = b"CandyKit.Test.Entropy.v1";
        save_dpapi_secret(&path, "ghp_legacy_secret", None).expect("save legacy");
        let loaded = load_dpapi_secret(&path, Some(ent))
            .expect("load fallback")
            .expect("some");
        assert_eq!(loaded.value, "ghp_legacy_secret");
        assert!(loaded.legacy);

        // Re-saving with entropy clears the legacy flag.
        save_dpapi_secret(&path, &loaded.value, Some(ent)).expect("resave");
        let migrated = load_dpapi_secret(&path, Some(ent))
            .expect("load migrated")
            .expect("some");
        assert_eq!(migrated.value, "ghp_legacy_secret");
        assert!(!migrated.legacy);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn empty_secret_removes_existing_file() {
        let path = temp_secret_path("remove");
        let ent = b"CandyKit.Test.Entropy.v1";
        save_dpapi_secret(&path, "ghp_temp", Some(ent)).expect("save");
        assert!(path.exists());
        save_dpapi_secret(&path, "   ", Some(ent)).expect("clear");
        assert!(!path.exists());
    }
}
