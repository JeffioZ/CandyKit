use super::*;
use candykit_core::i18n::MsgKey;

// ---- Download and verification ---------------------------------------------

pub(super) fn update_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("update")
}

pub(super) fn staged_path() -> PathBuf {
    update_dir().join(STAGED_NAME)
}

pub(super) fn part_path() -> PathBuf {
    update_dir().join(format!("{STAGED_NAME}.part"))
}

/// ready.json: the staged version + digest + source channel, persisted so a
/// staged update survives restarts (the panel prompt then offers to apply it
/// and keeps release-notes links pointed at the right repository).
pub(super) fn ready_state() -> Option<(String, String, &'static Channel)> {
    let text = std::fs::read_to_string(update_dir().join(READY_FILE)).ok()?;
    let value: Json = candypack::json::from_str(&text).ok()?;
    Some((
        value.get("version")?.as_str()?.to_string(),
        value.get("sha256")?.as_str()?.to_string(),
        &PRIMARY,
    ))
}

pub(super) fn write_ready(version: &str, sha256: &str, channel: &Channel) -> Result<(), String> {
    let mut map = candypack::Table::new();
    map.insert("version".to_string(), Json::Str(version.to_string()));
    map.insert("sha256".to_string(), Json::Str(sha256.to_string()));
    map.insert("repo".to_string(), Json::Str(channel.repo.to_string()));
    let document = Json::Table(map);
    std::fs::create_dir_all(update_dir()).map_err(|_| crate::t_pub(MsgKey::UpdateErrDir))?;
    // Write-then-rename: a crash mid-write must not leave a truncated
    // ready.json — that would strand the verified staged file as an orphan
    // reporting "no update pending" until the next successful round.
    let target = update_dir().join(READY_FILE);
    let temp = update_dir().join(format!("{READY_FILE}.new"));
    let body = candypack::json::to_string(&document).unwrap_or_else(|_| "{}".to_string());
    std::fs::write(&temp, body)
        .map_err(|error| crate::t_args(MsgKey::UpdateErrWrite, &[&error.to_string()]))?;
    if let Err(error) = std::fs::rename(&temp, &target) {
        let _ = std::fs::remove_file(&temp);
        return Err(crate::t_args(MsgKey::UpdateErrWrite, &[&error.to_string()]));
    }
    Ok(())
}

/// Existence + size floor + MZ header + SHA-256: the staged file must prove
/// itself again right before every use, covering the window between staging
/// and applying.
pub(super) fn verify_staged(path: &Path, expected_sha256: &str) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|_| crate::t_pub(MsgKey::UpdateErrNoReady))?;
    if meta.len() > MAX_EXE_BYTES {
        return Err(crate::t_pub(MsgKey::UpdateErrOversize));
    }
    if meta.len() < MIN_EXE_BYTES {
        return Err(crate::t_pub(MsgKey::UpdateErrTooSmall));
    }
    let mut file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut mz = [0u8; 2];
    file.read_exact(&mut mz)
        .map_err(|error| error.to_string())?;
    if &mz != b"MZ" {
        return Err(crate::t_pub(MsgKey::UpdateErrNoMz));
    }
    drop(file);
    let actual = sha256_file(path)?;
    if actual != expected_sha256.to_ascii_lowercase() {
        return Err(crate::t_pub(MsgKey::UpdateErrHash));
    }
    Ok(())
}

/// Downloads the release EXE to the `.part` file with progress reporting,
/// then verifies and promotes it to the staged name. Failures clean up the
/// half-written file.
pub(super) fn download_staged(
    meta: &ReleaseMeta,
    version: &str,
    channel: &Channel,
) -> Result<(), String> {
    let dir = update_dir();
    std::fs::create_dir_all(&dir).map_err(|_| crate::t_pub(MsgKey::UpdateErrDir))?;
    let part = part_path();
    let _ = std::fs::remove_file(&part);
    let mut progress = |done: u64, total: u64| {
        let percent = done
            .saturating_mul(100)
            .checked_div(total)
            .unwrap_or(0)
            .min(100) as u32;
        if let Phase::Downloading { percent: slot, .. } = &mut *lock(&PHASE) {
            *slot = percent;
        }
        notify_ui(false);
    };
    // http_download already removed the half-written .part on failure.
    http_download(&meta.url, &part, MAX_EXE_BYTES, &mut progress)?;
    if let Err(error) = verify_staged(&part, &meta.sha256) {
        let _ = std::fs::remove_file(&part);
        return Err(error);
    }
    // rename replaces an existing target on Windows, so no pre-delete:
    // deleting first would open a staged-file-less window a crash could
    // turn into a lost update.
    let staged = dir.join(STAGED_NAME);
    if let Err(error) = std::fs::rename(&part, &staged) {
        let _ = std::fs::remove_file(&part);
        return Err(error.to_string());
    }
    write_ready(version, &meta.sha256, channel)?;
    crate::log_line(&format!(
        "self-update: {version} downloaded and verified, ready to apply"
    ));
    Ok(())
}

// ---- UI plumbing -----------------------------------------------------------

/// Posts WM_REFRESH_UI so the panel refreshes the update link. Throttled
/// during download chunks; force=true on phase transitions.
pub(super) fn notify_ui(force: bool) {
    static LAST_POST: Mutex<Option<Instant>> = Mutex::new(None);
    if !force {
        let mut last = lock(&LAST_POST);
        if let Some(at) = last.as_ref()
            && at.elapsed() < Duration::from_millis(200)
        {
            return;
        }
        *last = Some(Instant::now());
    }
    unsafe {
        let _ = PostMessageW(
            Some(crate::hwnd(&crate::HIDDEN)),
            crate::WM_REFRESH_UI,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

// ---- Network (shared transport in net.rs) -----------------------------------

/// Localizes transport failures for update paths; every networked call in
/// this module reports through it.
pub(super) fn net_error(error: crate::net::NetError) -> String {
    match error {
        crate::net::NetError::Network(detail) => {
            format!("{}: {detail}", crate::t_pub(MsgKey::UpdateErrNetwork))
        }
        crate::net::NetError::Status(status) => t_http_error(status),
        crate::net::NetError::Oversize => crate::t_pub(MsgKey::UpdateErrOversize),
        crate::net::NetError::Write(detail) => crate::t_args(MsgKey::UpdateErrWrite, &[&detail]),
        crate::net::NetError::Cancelled => crate::t_pub(MsgKey::UpdateErrNetwork),
        crate::net::NetError::UnexpectedContentType(ct) => {
            format!("{}: {ct}", crate::t_pub(MsgKey::UpdateErrNetwork))
        }
    }
}

/// Buffered GET with one transport retry: the very first request on the
/// shared session can spend its whole attempt on proxy discovery (WPAD/PAC);
/// the immediate second attempt reuses the discovered route and usually
/// succeeds. Only transport failures reach the retry — HTTP statuses return
/// Ok and are judged by the caller — and the first error stays the reported
/// one.
pub(super) fn http_get(
    url: &str,
    timeouts: crate::net::Timeouts,
    max_bytes: usize,
) -> Result<crate::net::HttpResponse, String> {
    let first = crate::net::http_get(url, timeouts, max_bytes);
    match first {
        Ok(response) => Ok(response),
        // Only transport failures retry (the setup failures the original
        // per-request code retried, plus mid-read drops); a size rejection
        // is deterministic and refetching would only repeat it.
        Err(first_error) if matches!(first_error, crate::net::NetError::Network(_)) => {
            match crate::net::http_get(url, timeouts, max_bytes) {
                Ok(response) => Ok(response),
                Err(_) => Err(net_error(first_error)),
            }
        }
        Err(error) => Err(net_error(error)),
    }
}

pub(super) fn http_get_text(url: &str, max_bytes: usize) -> Result<String, String> {
    let response = http_get(url, CHECK_TIMEOUTS, max_bytes)?;
    if response.status != 200 {
        return Err(t_http_error(response.status));
    }
    Ok(String::from_utf8_lossy(&response.body).into_owned())
}

/// Streams a large response to `path`, aborting past `max_bytes` and
/// reporting (done, total) progress. The destination is removed on failure.
pub(super) fn http_download(
    url: &str,
    path: &Path,
    max_bytes: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    crate::github::accel::accelerated_download(
        url,
        DOWNLOAD_TIMEOUTS,
        path,
        max_bytes,
        &cancel,
        progress,
    )
    .map(|_| ())
    .map_err(|error| match error {
        // The download cap is about the EXE size, not a document body.
        crate::net::NetError::Oversize => crate::t_pub(MsgKey::UpdateErrDownloadSize),
        other => net_error(other),
    })
}

// BCrypt SHA-256 (bcrypt.dll) keeps the runtime dependency set at "Windows
// system DLLs" — no hash crate.
pub(super) fn sha256_file(path: &Path) -> Result<String, String> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
        BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash,
        BCryptHashData, BCryptOpenAlgorithmProvider,
    };

    struct HashGuard(BCRYPT_HASH_HANDLE);
    impl Drop for HashGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = BCryptDestroyHash(self.0);
            }
        }
    }

    let mut file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut algorithm = BCRYPT_ALG_HANDLE::default();
    unsafe {
        BCryptOpenAlgorithmProvider(
            &mut algorithm,
            windows::core::w!("SHA256"),
            windows::core::PCWSTR::null(),
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
        )
        .ok()
        .map_err(|error| error.to_string())?;
    }
    let result = (|| -> Result<String, String> {
        let mut handle = BCRYPT_HASH_HANDLE::default();
        unsafe {
            BCryptCreateHash(algorithm, &mut handle, None, None, 0)
                .ok()
                .map_err(|error| error.to_string())?;
        }
        let _hash = HashGuard(handle);
        let mut digest = [0u8; 32];
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = file.read(&mut buffer).map_err(|error| error.to_string())?;
            if read == 0 {
                break;
            }
            unsafe {
                BCryptHashData(_hash.0, &buffer[..read], 0)
                    .ok()
                    .map_err(|error| error.to_string())?;
            }
        }
        unsafe {
            BCryptFinishHash(_hash.0, &mut digest, 0)
                .ok()
                .map_err(|error| error.to_string())?;
        }
        Ok(candykit_core::encoding::hex_lower(&digest))
    })();
    unsafe {
        let _ = BCryptCloseAlgorithmProvider(algorithm, 0);
    }
    result
}
