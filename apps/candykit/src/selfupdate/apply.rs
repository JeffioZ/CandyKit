use super::*;
use candykit_core::i18n::MsgKey;

// ---- Apply (replace + restart) ---------------------------------------------

/// Applies the staged update: re-verifies, probes the install folder for
/// writability, writes the replacement script and starts it detached. The
/// caller then exits the process; the script replaces the EXE and restarts.
pub(super) fn apply_ready_update(expected_version: &str) -> Result<(), String> {
    let Some((version, sha256, _)) = ready_state() else {
        return Err(crate::t_pub(MsgKey::UpdateErrNoReady));
    };
    if version != expected_version || !is_newer_semver(&version) {
        return Err(crate::t_pub(MsgKey::UpdateErrVersionMismatch));
    }
    let dir = update_dir();
    let staged = dir.join(STAGED_NAME);
    // Second verification right before the swap covers "file replaced after
    // download completed".
    verify_staged(&staged, &sha256)?;

    // A restricted folder (Program Files) would doom the script after the
    // process is gone; bail out while the app is still alive instead.
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    // A timestamp suffix keeps a retry in the same process from colliding with
    // a probe whose delete was blocked (antivirus hold); only the create is
    // required — a leftover file still proves the folder writable.
    let millis = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0);
    let probe = exe.with_file_name(format!("{PROBE_PREFIX}-{}-{millis}", std::process::id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(file) => {
            drop(file);
            if let Err(error) = std::fs::remove_file(&probe) {
                crate::log_line(&format!("self-update: probe cleanup failed: {error}"));
            }
        }
        Err(error) => {
            crate::log_line(&format!(
                "self-update: install folder not writable: {error}"
            ));
            return Err(crate::t_pub(MsgKey::UpdateErrNotWritable));
        }
    }

    // Written with a BOM: Windows PowerShell 5.1 decodes BOM-less .ps1 as
    // ANSI, which mangles non-ASCII paths inside the script.
    let script = dir.join(REPLACE_SCRIPT);
    std::fs::write(
        &script,
        format!("\u{FEFF}{}", replace_script(&staged, &exe, &sha256)),
    )
    .map_err(|error| {
        crate::log_line(&format!(
            "self-update: writing the replace script failed: {error}"
        ));
        crate::t_pub(MsgKey::UpdateErrScript)
    })?;

    // Resolve PowerShell from System32 explicitly: CreateProcess search order
    // prefers the app directory, closing a same-name-exe hijack surface.
    let powershell = std::env::var_os("SYSTEMROOT")
        .map(|root| PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .unwrap_or_else(|| PathBuf::from("powershell"));
    let mut command = std::process::Command::new(powershell);
    command
        .args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script);
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
    // The replacement script requires this marker before it starts. The new
    // process removes it only after successful runtime initialization.
    if let Err(error) = std::fs::write(dir.join(PENDING_APPLY_MARKER), &version) {
        crate::log_line(&format!(
            "self-update: writing the apply marker failed: {error}"
        ));
        return Err(crate::t_pub(MsgKey::UpdateErrScript));
    }
    if command.spawn().is_err() {
        let _ = std::fs::remove_file(dir.join(PENDING_APPLY_MARKER));
        return Err(crate::t_pub(MsgKey::UpdateErrSpawn));
    }
    crate::log_line(&format!(
        "self-update: applying {version}, exiting so the replace script can restart the app ({exe:?})"
    ));
    Ok(())
}

/// Stages the new EXE beside the running one and atomically replaces via
/// `File.Replace`, re-verifying the digest inside the script before the swap.
/// Wait for the old process's system-operation cleanup before replacement.
/// A bounded retry loop handles remaining file locks. Every failure path
/// relaunches the executable at `$dst` (rolled back or intact) — the old
/// process already exited on the script's behalf, so a failed round must not
/// leave the machine without a running app; the sole exception is an updated
/// build still alive when its startup confirmation times out.
pub(super) fn replace_script(source: &Path, destination: &Path, expected_sha256: &str) -> String {
    // PowerShell lexes ASCII '\'' and the four Unicode curly single quotes as
    // single-quoted string delimiters; doubling each prevents syntax breaks
    // and command injection from paths containing smart apostrophes.
    let ps_quote = |path: &Path| {
        let mut out = String::new();
        for ch in path.to_string_lossy().chars() {
            if matches!(ch, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
                out.push(ch);
            }
            out.push(ch);
        }
        out
    };
    format!(
        "$ErrorActionPreference = 'Stop'\n\
         $src = '{}'\n\
         $dst = '{}'\n\
         $new = $dst + '.new'\n\
         $old = $dst + '.old'\n\
         $expected = '{}'\n\
         $replaced = $false\n\
         $process = $null\n\
         $marker = Join-Path (Split-Path -Parent $src) '{PENDING_APPLY_MARKER}'\n\
         try {{\n\
           $previous = Get-Process -Id {} -ErrorAction SilentlyContinue\n\
           if ($null -ne $previous) {{\n\
             $sameExe = $true\n\
             try {{ if ($previous.Path -and ($previous.Path -ne $dst)) {{ $sameExe = $false }} }} catch {{}}\n\
             if ($sameExe) {{ $null = $previous.WaitForExit(30000) }}\n\
             $previous.Dispose()\n\
           }}\n\
           if ((-not (Test-Path -LiteralPath $dst)) -and (Test-Path -LiteralPath $old)) {{ Move-Item -LiteralPath $old -Destination $dst -Force }}\n\
           Copy-Item -LiteralPath $src -Destination $new -Force\n\
           $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $new).Hash.ToLowerInvariant()\n\
           if ($actual -ne $expected) {{ throw 'staged executable digest mismatch' }}\n\
           $i = 0\n\
           while ($i -lt 60 -and -not $replaced) {{\n\
             try {{\n\
               if (Test-Path -LiteralPath $old) {{ Remove-Item -LiteralPath $old -Force }}\n\
               if (Test-Path -LiteralPath $dst) {{ [System.IO.File]::Replace($new, $dst, $old, $true) }} else {{ Move-Item -LiteralPath $new -Destination $dst -Force }}\n\
               $replaced = $true\n\
             }} catch {{ Start-Sleep -Milliseconds 500; $i++ }}\n\
           }}\n\
           if (-not $replaced) {{ throw 'unable to replace executable' }}\n\
           $process = Start-Process -FilePath $dst -WorkingDirectory (Split-Path -Parent $dst) -WindowStyle Hidden -PassThru\n\
           $deadline = [DateTime]::UtcNow.AddMinutes(2)\n\
           while (Test-Path -LiteralPath $marker) {{\n\
             if ($process.HasExited) {{ throw 'updated executable exited before startup confirmation' }}\n\
             if ([DateTime]::UtcNow -ge $deadline) {{ throw 'startup confirmation timed out; running process and backup retained' }}\n\
             Start-Sleep -Milliseconds 250\n\
           }}\n\
         }} catch {{\n\
           $failure = $_\n\
           # Failure trail: the next start logs and deletes it (drain_replace_error).\n\
           try {{ $failure | Out-File -LiteralPath (Join-Path (Split-Path -Parent $src) '{REPLACE_ERROR_LOG}') -Encoding utf8 }} catch {{}}\n\
           try {{\n\
             if ($replaced -and ($null -eq $process -or $process.HasExited) -and (Test-Path -LiteralPath $old)) {{\n\
               $restored = $false\n\
               for ($r = 0; $r -lt 10 -and -not $restored; $r++) {{\n\
                 try {{\n\
                   if (Test-Path -LiteralPath $dst) {{ [System.IO.File]::Replace($old, $dst, $null, $true) }} else {{ Move-Item -LiteralPath $old -Destination $dst -Force }}\n\
                   $restored = $true\n\
                 }} catch {{ Start-Sleep -Milliseconds 250 }}\n\
               }}\n\
             }} elseif ((-not (Test-Path -LiteralPath $dst)) -and (Test-Path -LiteralPath $old)) {{ Copy-Item -LiteralPath $old -Destination $dst -Force }}\n\
           }} catch {{}}\n\
           $updatedAlive = $replaced -and $null -ne $process -and -not $process.HasExited\n\
           if (-not $updatedAlive -and (Test-Path -LiteralPath $dst)) {{\n\
             try {{ Start-Process -FilePath $dst -WorkingDirectory (Split-Path -Parent $dst) -WindowStyle Hidden }} catch {{}}\n\
           }}\n\
           exit 1\n\
         }} finally {{\n\
           if (Test-Path -LiteralPath $new) {{ Remove-Item -LiteralPath $new -Force -ErrorAction SilentlyContinue }}\n\
         }}\n",
        ps_quote(source),
        ps_quote(destination),
        expected_sha256.to_ascii_lowercase(),
        std::process::id(),
    )
}

/// Reads and deletes the previous round's replace-error trail (UTF-8 with
/// BOM, as written by PowerShell's Out-File). None when absent.
pub(super) fn drain_replace_error(dir: &Path) -> Option<String> {
    let content = std::fs::read_to_string(dir.join(REPLACE_ERROR_LOG))
        .ok()?
        .trim_start_matches('\u{FEFF}')
        .trim()
        .to_string();
    let _ = std::fs::remove_file(dir.join(REPLACE_ERROR_LOG));
    (!content.is_empty()).then_some(content)
}

/// Startup reclamation of the previous round's leftovers: the staging folder
/// goes once the running version matches the apply marker; the `.old` backup
/// only then. Any mismatch (replacement failed, rollback pending) keeps
/// everything for the retry. Errors log and never block.
pub(crate) fn cleanup_on_startup() {
    let dir = update_dir();
    // Log the failure trail before any cleanup decision: with a failed
    // replacement the marker never matches, so the marker branch alone would
    // never surface this error.
    if let Some(error) = drain_replace_error(&dir) {
        // The one benign trail: the replace succeeded but the script's
        // startup-confirmation window timed out (e.g. the new build showed
        // a startup dialog the user left open). When the running version
        // is the marker's target, this process IS the updated build —
        // surfacing a rollback notice would be a false alarm.
        if replace_error_is_stale(&dir, crate::APP_VERSION) {
            crate::log_line(
                "self-update: replace script flagged a timeout, but this build matches the apply marker; ignoring the stale trail",
            );
        } else {
            crate::log_line(&format!(
                "self-update: the previous replace script failed (old version restored or kept for retry):\n{error}"
            ));
            // The relaunched app comes up silently (rolled back or intact), so
            // the trail is surfaced once here — without it a failed round leaves
            // no user-visible trace beyond the panel still offering the update.
            crate::warn_dialog("", &crate::t_args(MsgKey::UpdateRollbackNotice, &[&error]));
        }
    }
    let part = part_path();
    if part.exists() {
        // Downloads never resume across runs; a leftover .part is junk.
        let _ = std::fs::remove_file(&part);
    }
    // A crash between the writability probe's write and remove — or a remove
    // blocked by antivirus — strands the probe beside the EXE. Reclaim every
    // prefixed leftover (the pre-PID fixed name included). A hard-killed
    // replace script equally never reaches its finally, stranding the copied
    // candidate — after any successful swap the candidate is gone, so a
    // leftover here is always junk (the staged original lives on in the
    // update folder until its own cleanup).
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let name = fname.to_string_lossy();
            if name.starts_with(PROBE_PREFIX) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut leftover = exe.into_os_string();
        leftover.push(".new");
        let _ = std::fs::remove_file(PathBuf::from(leftover));
    }
    let exe_old = std::env::current_exe().ok().map(|exe| {
        let mut old = exe.into_os_string();
        old.push(".old");
        PathBuf::from(old)
    });
    if cleanup_applied_update_in(&dir, crate::APP_VERSION, exe_old.as_deref()) {
        crate::log_line(
            "self-update: previous update confirmed, staging folder and old backup reclaimed",
        );
    }
}

/// True when the pending-apply marker names the running version: the last
/// replace round actually landed, so a replace-error trail is stale (the
/// script's confirmation timeout fired while the new build was already up).
pub(super) fn replace_error_is_stale(dir: &Path, running_version: &str) -> bool {
    std::fs::read_to_string(dir.join(PENDING_APPLY_MARKER))
        .map(|target| {
            let target = target.trim();
            !target.is_empty() && target == running_version
        })
        .unwrap_or(false)
}

/// Marker-driven cleanup decision (pure for tests): true when cleanup ran.
pub(super) fn cleanup_applied_update_in(
    dir: &Path,
    running_version: &str,
    exe_old: Option<&Path>,
) -> bool {
    let marker = dir.join(PENDING_APPLY_MARKER);
    let Ok(target) = std::fs::read_to_string(&marker) else {
        return false; // No marker: the last round never entered the replace flow.
    };
    let target = target.trim();
    if target.is_empty() || target != running_version {
        // The replacement did not finish (or another channel overwrote the
        // version): keep staging, backup and marker for rollback or the
        // still-running retry window; the next round rewrites the marker.
        return false;
    }
    // Conservative cleanup: delete ONLY the files this updater itself wrote,
    // then drop the folder when that leaves it empty. A user's own "update"
    // folder beside the EXE keeps every unrelated file — std::fs::remove_dir
    // refuses non-empty directories, which is exactly the guard we want.
    for name in [
        STAGED_NAME,
        &format!("{STAGED_NAME}.part"),
        PRIMARY_ASSET,
        &format!("{PRIMARY_ASSET}.part"),
        READY_FILE,
        &format!("{READY_FILE}.new"),
        REPLACE_SCRIPT,
        REPLACE_ERROR_LOG,
    ] {
        let _ = std::fs::remove_file(dir.join(name));
    }
    // The marker goes last; an unknown leftover file simply keeps the folder.
    let _ = std::fs::remove_file(&marker);
    if dir.exists()
        && let Err(_error) = std::fs::remove_dir(dir)
    {
        // Non-empty (files we did not create) or a busy handle: keeping the
        // empty-ish folder behind is harmless and never worth a scary log.
        crate::log_line("self-update: staging folder kept; it holds files we did not create");
    }
    if let Some(old) = exe_old
        && old.exists()
        && let Err(error) = std::fs::remove_file(old)
    {
        crate::log_line(&format!(
            "self-update: removing the old backup failed: {error}"
        ));
    }
    true
}
