//! Self-update subsystem for the single-file Windows EXE via GitHub Releases.
//!
//! Split by lifecycle stage:
//! - `mod`: Public API, UI-facing phase state machine, check entry points, devtools preview
//! - `discover`: Release metadata, SHA256SUMS / GitHub API discovery, SemVer comparison
//! - `download`: Streaming download, SHA-256 verification, `ready.json`, WinHTTP transport
//! - `apply`: Atomic PowerShell replace-and-restart script & startup staging cleanup

mod apply;
mod discover;
mod download;

pub(crate) use apply::cleanup_on_startup;
use apply::*;
use discover::*;
use download::*;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value as Json;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// One update channel: a repository paired with its era's asset naming.
/// Discovery tries the primary (the renamed home) first and falls back to
/// the legacy channel only when the primary feed cannot be reached — before
/// the rename that keeps the current release line answering; after it both
/// URLs serve the same content, so a successful primary round never falls
/// back. Every step of a round (feed, metadata, sums, URL validation, the
/// notes link) stays on the channel that won discovery.
pub(crate) struct Channel {
    pub(crate) repo: &'static str,
    pub(crate) asset: &'static str,
}

#[cfg(target_arch = "x86_64")]
const PRIMARY_ASSET: &str = "CandyKit-x64.exe";
#[cfg(target_arch = "x86")]
const PRIMARY_ASSET: &str = "CandyKit-x86.exe";
#[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
const PRIMARY_ASSET: &str = "CandyKit.exe";

pub(crate) const PRIMARY: Channel = Channel {
    repo: "JeffioZ/CandyKit",
    asset: PRIMARY_ASSET,
};

/// The channel of the latest successful discovery; the download tail and the
/// release-notes link read it so they address the same repository the offer
/// came from. Defaults to the primary CandyKit channel.
static SOURCE_CHANNEL: Mutex<&'static Channel> = Mutex::new(&PRIMARY);

/// Repository that served the current update state (for the notes link).
pub(crate) fn source_repo() -> &'static str {
    lock(&SOURCE_CHANNEL).repo
}

/// The staged download's local file name. Deliberately channel-independent:
/// the asset name differs per channel, and a fixed staging name keeps the
/// apply/rollback machinery agnostic of where a package came from.
const STAGED_NAME: &str = "staged.exe";

const DOWNLOAD_TIMEOUTS: (i32, i32, i32, i32) = (10000, 10000, 10000, 30000);
// The release EXE is a few MB; the cap only guards against pathological or
// hostile responses filling the disk.
const MAX_EXE_BYTES: u64 = 128 * 1024 * 1024;
const MIN_EXE_BYTES: u64 = 256 * 1024;
// Panel-show checks stay at most one per minute while an update is known;
// the check itself is silent. A "no update" answer caches for half a day
// (frequent panel opens must not hammer GitHub), and a failed round backs
// off for ten minutes instead of retrying every minute.
const CHECK_COOLDOWN: Duration = Duration::from_secs(60);
const UP_TO_DATE_CACHE: Duration = Duration::from_secs(12 * 60 * 60);
const FAILURE_BACKOFF: Duration = Duration::from_secs(10 * 60);
// Metadata fetches (feed, checksums, API fallback): proxied routes to
// GitHub often need more than five seconds to establish, so the connect
// budget is generous; HTTP status errors never pay it (they answer fast).
const CHECK_TIMEOUTS: (i32, i32, i32, i32) = (5000, 10000, 10000, 15000);
const PENDING_APPLY_MARKER: &str = "pending-apply";
const READY_FILE: &str = "ready.json";
const REPLACE_SCRIPT: &str = "update.ps1";
const REPLACE_ERROR_LOG: &str = "replace-error.log";
// Writability probe beside the EXE; the writing process's PID is appended so
// concurrent probes never share a file. Startup reclaims every leftover by
// this prefix.
const PROBE_PREFIX: &str = ".candykit-update-probe";

// ---- UI-facing state (read by the panel) ----------------------------------

/// Lifecycle of the update flow, mirrored onto the panel's header link.
#[derive(Clone, PartialEq)]
pub(crate) enum Phase {
    /// No known update (or the check has not run yet).
    Idle,
    Checking,
    /// A newer release exists; nothing downloaded yet.
    Available(String),
    Downloading {
        version: String,
        percent: u32,
    },
    /// Staged and verified; a restart applies it.
    Ready(String),
}

static PHASE: Mutex<Phase> = Mutex::new(Phase::Idle);
/// Newest version seen by the last successful check (drives the retry caption
/// after a failed apply).
static KNOWN_UPDATE: Mutex<Option<String>> = Mutex::new(None);
/// Failed apply errors waiting to be shown on the UI thread.
static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);
static EXIT_REQUESTED: AtomicBool = AtomicBool::new(false);
static COOLDOWN_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
// A confirmed apply owns the flow through handover, including while it is
// waiting for an in-flight check. Do not queue duplicate replacement scripts.
static APPLY_REQUESTED: AtomicBool = AtomicBool::new(false);
/// An explicit (tray/settings) check is queued but its thread has not yet
/// taken the BUSY gate; panel-show auto checks yield to it.
static MANUAL_REQUESTED: AtomicBool = AtomicBool::new(false);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    crate::runtime::lock(mutex)
}

pub(crate) fn phase() -> Phase {
    lock(&PHASE).clone()
}

fn is_busy() -> bool {
    BUSY.load(Ordering::SeqCst)
}

/// Errors queued for the UI thread (dialog), drained once each.
pub(crate) fn take_error() -> Option<String> {
    lock(&LAST_ERROR).take()
}

/// Set once the replace script is running; the UI thread exits on drain.
pub(crate) fn take_exit_request() -> bool {
    EXIT_REQUESTED.swap(false, Ordering::SeqCst)
}

/// One-shot dialog texts queued for the UI thread: "already up to date"
/// after a manual check, or the devtools preview's end-of-flow notice.
static FEEDBACK: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn take_feedback() -> Option<String> {
    lock(&FEEDBACK).take()
}

/// An explicit check (tray menu or the settings button) is waiting for its
/// answer: when the round that finishes while this is latched finds a newer
/// release, the UI thread opens the one-click confirm dialog automatically
/// instead of leaving the user to click a caption that merely changed.
/// Consumed exactly once — including by an in-flight auto check the click
/// landed on.
/// An explicit manual check offer (may be a prerelease) queued for the UI
/// thread's one-click confirmation dialog. Keeping prereleases here instead of
/// `KNOWN_UPDATE`/`PHASE` guarantees that cancelling a manual prerelease
/// prompt never leaks a prerelease into the passive panel update bar.
#[derive(Clone)]
pub(crate) struct UpdateOffer {
    pub(crate) version: String,
    pub(crate) prerelease: bool,
    channel: &'static Channel,
}

static PROMPT_AFTER_CHECK: AtomicBool = AtomicBool::new(false);
static MANUAL_OFFER: Mutex<Option<UpdateOffer>> = Mutex::new(None);

/// Queued request for the UI thread to open the one-click update confirm
/// (the same dialog the panel's update link opens).
pub(crate) fn take_update_prompt() -> Option<UpdateOffer> {
    lock(&MANUAL_OFFER).take()
}

/// The update link's click payload: the target version (release notes live
/// on the release page, opened from the panel's notes link).
pub(crate) fn pending_update_version() -> Option<String> {
    match &*lock(&PHASE) {
        Phase::Available(version) | Phase::Ready(version) => Some(version.clone()),
        _ => None,
    }
}

// ---- Check entry points (all three funnel into run_check) ------------------

/// The panel was just shown: run one silent check unless the config switch is
/// off, a check/download is already running, an explicit check is in flight,
/// or the cooldown is active. Devtools preview bypasses the gates so the
/// simulated state always presents.
pub(crate) fn on_panel_shown() {
    #[cfg(feature = "devtools")]
    let preview = crate::devtools::UPDATE_PREVIEW.load(Ordering::SeqCst);
    #[cfg(not(feature = "devtools"))]
    let preview = false;
    if !preview
        && (!crate::cfg_map(|c| c.update_check_enabled)
            || is_busy()
            || APPLY_REQUESTED.load(Ordering::SeqCst)
            || MANUAL_REQUESTED.load(Ordering::SeqCst))
    {
        return;
    }
    if !preview
        && let Some(until) = lock(&COOLDOWN_UNTIL).as_ref()
        && Instant::now() < *until
    {
        return;
    }
    spawn_check(false);
}

/// Explicit manual check (tray menu / settings button): ignores the config
/// switch and the cooldown; a "no update" outcome answers with an up-to-date
/// dialog. The pending flag makes a panel-show auto check yield to it.
pub(crate) fn manual_check() {
    if is_busy() || APPLY_REQUESTED.load(Ordering::SeqCst) {
        return;
    }
    MANUAL_REQUESTED.store(true, Ordering::SeqCst);
    spawn_check(true);
}

/// Explicit check that wants a dialog answer (the tray menu entry — the
/// panel stays hidden there — and the settings button): when the round this
/// starts finds a newer release, the one-click confirm opens by itself,
/// because the user's click already said "check" and a caption that merely
/// changed to "Update to vX" would force a second click for no reason. If a
/// check is already running, the request still latches and that in-flight
/// round answers it; up-to-date and failure answers arrive via the existing
/// feedback and error boxes.
pub(crate) fn manual_check_prompting() {
    // Only a live check round drains the prompt flag. BUSY held by an apply
    // (Downloading) has no round that would ever answer it — a latched flag
    // would leak into a later, unrelated check popping a stale dialog — so
    // the request is dropped instead: the download already in flight is the
    // answer.
    if APPLY_REQUESTED.load(Ordering::SeqCst)
        || (is_busy() && !matches!(&*lock(&PHASE), Phase::Checking))
    {
        return;
    }
    PROMPT_AFTER_CHECK.store(true, Ordering::SeqCst);
    manual_check();
}

/// Single spawn site for checks: run_check owns the BUSY gate, so a losing
/// thread exits immediately without disturbing the winner. A failed spawn
/// clears the manual flag — a stuck flag would disable auto checks forever.
fn spawn_check(manual: bool) {
    let spawned = std::thread::Builder::new()
        .name(if manual {
            "self-update-manual".into()
        } else {
            "self-update".into()
        })
        .spawn(move || {
            crate::runtime::catch_and_log("self-update", || run_check(manual));
        });
    if let Err(error) = spawned {
        MANUAL_REQUESTED.store(false, Ordering::SeqCst);
        let explicit_answer = PROMPT_AFTER_CHECK.swap(false, Ordering::SeqCst);
        if manual || explicit_answer {
            report_error(crate::t_pub("update_err_start"));
        }
        crate::log_line(&format!(
            "self-update: failed to spawn the check thread: {error}"
        ));
    }
}

/// The panel link was confirmed: download (if needed), apply and request the
/// exit. Runs the whole tail on a worker; a confirm landing while a check
/// round is mid-flight waits that round out (see `apply_flow`) instead of
/// vanishing. Failures surface via `take_error`.
pub(crate) fn begin_update(version: String) {
    begin_update_inner(version, None);
}

/// Starts an update directly from an explicit manual-check offer (which may be
/// a prerelease not published into the passive panel `PHASE`).
pub(crate) fn begin_update_offer(offer: UpdateOffer) {
    begin_update_inner(offer.version, Some(offer.channel));
}

fn begin_update_inner(version: String, explicit_channel: Option<&'static Channel>) {
    // Use the version displayed in the confirmation, not a possibly newer
    // offer published while its modal message loop was running.
    if APPLY_REQUESTED.swap(true, Ordering::SeqCst) {
        return;
    }
    // This confirmation already answers any explicit check still finishing.
    PROMPT_AFTER_CHECK.store(false, Ordering::SeqCst);
    *lock(&MANUAL_OFFER) = None;
    let spawned = std::thread::Builder::new()
        .name("self-update-apply".into())
        .spawn(move || {
            let mut restarting = false;
            let panicked = crate::runtime::catch_and_log("self-update-apply", || {
                #[cfg(feature = "devtools")]
                if crate::devtools::UPDATE_PREVIEW.load(Ordering::SeqCst) {
                    preview_apply(version);
                    return;
                }
                restarting = apply_flow(version, explicit_channel);
            });
            if panicked {
                *lock(&PHASE) = fallback_phase();
                report_error(crate::t_pub("update_err_interrupted"));
            }
            // On success keep the gate until exit; a second UI click must
            // not start another script during the handover interval.
            if !restarting {
                APPLY_REQUESTED.store(false, Ordering::SeqCst);
            }
            notify_ui(true);
        });
    if let Err(error) = spawned {
        APPLY_REQUESTED.store(false, Ordering::SeqCst);
        crate::log_line(&format!(
            "self-update: failed to spawn the apply thread: {error}"
        ));
        report_error(crate::t_pub("update_err_start"));
    }
}

fn report_error(error: String) {
    *lock(&LAST_ERROR) = Some(error);
    notify_ui(true);
}

/// RAII release of the update BUSY flag: whichever flow holds the slot
/// clears it on drop, including through a panic unwind.
struct BusyGuard;
impl Drop for BusyGuard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

/// One silent check: atom discovery → prerelease filter → semver compare.
/// Never dialogs on failure; the phase just falls back to what is known.
/// `manual` (tray menu) additionally answers "already up to date".
fn run_check(manual: bool) {
    // A queued check thread may only get CPU after the user confirmed an
    // update. It must not replace that offer or start during handover.
    if APPLY_REQUESTED.load(Ordering::SeqCst) {
        if manual {
            MANUAL_REQUESTED.store(false, Ordering::SeqCst);
        }
        return;
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        if manual {
            MANUAL_REQUESTED.store(false, Ordering::SeqCst);
        }
        return;
    }
    if manual {
        MANUAL_REQUESTED.store(false, Ordering::SeqCst);
    }
    let _reset = BusyGuard;

    #[cfg(feature = "devtools")]
    if crate::devtools::UPDATE_PREVIEW.load(Ordering::SeqCst) {
        preview_inject();
        PROMPT_AFTER_CHECK.store(false, Ordering::SeqCst);
        notify_ui(true);
        return;
    }

    *lock(&PHASE) = Phase::Checking;
    notify_ui(true);
    let mut result: Result<(Option<String>, &'static Channel), String> =
        Err(crate::t_pub("update_err_interrupted"));
    // Keep BUSY owned while recovering, so a panic cannot strand Checking
    // or reset a newer round started by another click.
    // Auto checks only consider stable releases; manual checks also see
    // prereleases (e.g. `-preview.N`, `-beta.N`).
    crate::runtime::catch_and_log("self-update-check", || result = fetch_latest(manual));
    let mut cooldown: Option<Duration> = None;
    match result {
        Ok((Some(version), channel)) if is_prerelease_tag(&version) => {
            // Manual check hit a prerelease: never pollute KNOWN_UPDATE or the
            // passive panel bar, and do not extend auto-check's up-to-date
            // cache so a subsequent stable release is still discovered promptly.
            *lock(&PHASE) = fallback_phase();
            let explicit_answer = PROMPT_AFTER_CHECK.swap(false, Ordering::SeqCst);
            if manual || explicit_answer {
                *lock(&MANUAL_OFFER) = Some(UpdateOffer {
                    version,
                    prerelease: true,
                    channel,
                });
            }
        }
        Ok((latest, channel)) => {
            *lock(&SOURCE_CHANNEL) = channel;
            *lock(&KNOWN_UPDATE) = latest.clone();
            let next = offer_phase(latest);
            cooldown = Some(if next == Phase::Idle {
                UP_TO_DATE_CACHE
            } else {
                CHECK_COOLDOWN
            });
            let available_version = match &next {
                Phase::Available(v) | Phase::Ready(v) => Some(v.clone()),
                _ => None,
            };
            *lock(&PHASE) = next;
            let explicit_answer = PROMPT_AFTER_CHECK.swap(false, Ordering::SeqCst);
            if let Some(version) = available_version {
                if explicit_answer {
                    *lock(&MANUAL_OFFER) = Some(UpdateOffer {
                        version,
                        prerelease: false,
                        channel,
                    });
                }
            } else if manual || explicit_answer {
                *lock(&FEEDBACK) = Some(crate::t_args("update_up_to_date", &[crate::APP_VERSION]));
            }
        }
        Err(error) => {
            cooldown = Some(FAILURE_BACKOFF);
            crate::log_line(&format!("self-update: check failed: {error}"));
            *lock(&PHASE) = fallback_phase();
            let explicit_answer = PROMPT_AFTER_CHECK.swap(false, Ordering::SeqCst);
            if manual || explicit_answer {
                // Timeouts/transport errors/HTTP rejections all land here
                // (WinHTTP bounds each phase: 5s connect, 8s receive), so an
                // explicit check never hangs the button. Failure surfaces as
                // a warning dialog (LAST_ERROR), keeping FEEDBACK for the
                // informational "already up to date" answer.
                *lock(&LAST_ERROR) = Some(error);
            }
        }
    }
    if let Some(duration) = cooldown {
        stamp_cooldown(duration);
    }
    notify_ui(true);
}

/// Wait up to 30 seconds for an in-flight check. Network timeouts bound
/// individual operations, so a slow check can still exceed this wait.
fn acquire_busy_for_apply() -> bool {
    let deadline = Instant::now() + Duration::from_secs(30);
    while BUSY.swap(true, Ordering::SeqCst) {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

/// Download (unless already staged), verify and request the exit. One confirm
/// covers the whole tail — no second click before the restart. A confirm that
/// lands while a check round is still mid-flight waits for that round; if it
/// withdraws the offer while we waited, the apply exits without touching
/// anything.
fn apply_flow(version: String, explicit_channel: Option<&'static Channel>) -> bool {
    if !acquire_busy_for_apply() {
        crate::log_line("self-update: the busy gate never freed; the confirmed update was dropped");
        report_error(crate::t_pub("update_err_busy"));
        return false;
    }
    let _reset = BusyGuard;

    // Panel-link confirms rely on PHASE still presenting this version (a
    // waiting check round may have withdrawn it). Explicit manual-offer
    // confirms carry their own validated (version, channel) directly.
    let channel = if let Some(channel) = explicit_channel {
        if !is_newer_semver(&version) {
            report_error(crate::t_pub("update_err_version_mismatch"));
            return false;
        }
        channel
    } else {
        match &*lock(&PHASE) {
            Phase::Available(offered) | Phase::Ready(offered) if offered == &version => {}
            _ => {
                crate::log_line(&format!(
                    "self-update: {version} is no longer offered; the confirmed apply was skipped"
                ));
                report_error(crate::t_pub("update_err_version_mismatch"));
                return false;
            }
        }
        // Copy the &'static reference out first: holding the guard across
        // fetch_release_meta would keep the lock over network round trips.
        *lock(&SOURCE_CHANNEL)
    };

    let outcome = (|| -> Result<(), String> {
        let already_ready = verified_ready().is_some_and(|(ready_ver, _, _)| ready_ver == version);
        if !already_ready {
            *lock(&PHASE) = Phase::Downloading {
                version: version.clone(),
                percent: 0,
            };
            notify_ui(true);
            let meta = fetch_release_meta(&version, channel)?;
            download_staged(&meta, &version, channel)?;
        }
        // Re-verifies the staged file before writing the replace script.
        apply_ready_update(&version)
    })();
    match outcome {
        Ok(()) => {
            EXIT_REQUESTED.store(true, Ordering::SeqCst);
            true
        }
        Err(error) => {
            crate::log_line(&format!("self-update: applying {version} failed: {error}"));
            *lock(&LAST_ERROR) = Some(error);
            *lock(&PHASE) = fallback_phase();
            false
        }
    }
}

// ---- Devtools update preview (feature-gated; no network, no replace) ------

/// Injects the simulated release ("9.9.9") whenever the phase is idle, so
/// every panel show presents the available-update state.
#[cfg(feature = "devtools")]
fn preview_inject() {
    const PREVIEW_VERSION: &str = "9.9.9";
    *lock(&KNOWN_UPDATE) = Some(PREVIEW_VERSION.to_string());
    *lock(&SOURCE_CHANNEL) = &PRIMARY;
    if !matches!(&*lock(&PHASE), Phase::Ready(_)) {
        *lock(&PHASE) = Phase::Available(PREVIEW_VERSION.to_string());
    }
}

/// Simulated apply, mirroring the real one-confirm tail: an animated
/// download (percent ticks via the same throttled UI posts) straight into
/// the exit handover — which the preview replaces with an end-of-tour notice
/// (it never exits or replaces anything).
#[cfg(feature = "devtools")]
fn preview_apply(version: String) {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let _reset = BusyGuard;

    if lock(&PHASE).clone() != Phase::Ready(version.clone()) {
        *lock(&PHASE) = Phase::Downloading {
            version: version.clone(),
            percent: 0,
        };
        notify_ui(true);
        let mut percent: u32 = 0;
        while percent < 100 {
            std::thread::sleep(Duration::from_millis(250));
            percent = (percent + 9).min(100);
            if let Phase::Downloading { percent: slot, .. } = &mut *lock(&PHASE) {
                *slot = percent;
            }
            notify_ui(false);
        }
        *lock(&PHASE) = Phase::Ready(version);
        notify_ui(true);
    }
    *lock(&FEEDBACK) = Some(crate::t_pub("update_preview_feedback"));
    notify_ui(true);
}
/// A verified staged update remains usable without another download. A
/// strictly newer remote offer takes precedence over that cached package.
fn offer_phase(latest: Option<String>) -> Phase {
    if let Some((version, _, _)) = verified_ready()
        && latest
            .as_ref()
            .is_none_or(|latest| compare_versions(&version, latest) != std::cmp::Ordering::Less)
    {
        return Phase::Ready(version);
    }
    latest.map_or(Phase::Idle, Phase::Available)
}

fn fallback_phase() -> Phase {
    let latest = lock(&KNOWN_UPDATE).clone();
    offer_phase(latest)
}

fn stamp_cooldown(duration: Duration) {
    *lock(&COOLDOWN_UNTIL) = Some(Instant::now() + duration);
}

fn is_newer_semver(version: &str) -> bool {
    parse_semver(version.trim_start_matches('v')).is_some()
        && compare_versions(version, crate::APP_VERSION) == std::cmp::Ordering::Greater
}

/// A staged update must still be newer than the running build. A manually
/// upgraded EXE must not offer a leftover older package as an update.
/// Staged packages only exist after an explicit user confirmation, so valid
/// newer prereleases are accepted here too.
fn verified_ready() -> Option<(String, String, &'static Channel)> {
    let (version, sha256, channel) = ready_state()?;
    if !is_newer_semver(&version) || verify_staged(&staged_path(), &sha256).is_err() {
        return None;
    }
    Some((version, sha256, channel))
}

/// Restores the Ready phase for a staged update found at startup so the next
/// panel show offers "restart and update" without waiting for a fresh check.
pub(crate) fn restore_ready_phase() {
    if let Some((version, _, channel)) = verified_ready() {
        *lock(&SOURCE_CHANNEL) = channel;
        *lock(&PHASE) = Phase::Ready(version);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare_numeric_and_prerelease() {
        use std::cmp::Ordering;
        assert_eq!(compare_versions("2.3.0", "2.3.0"), Ordering::Equal);
        assert_eq!(compare_versions("0.10.0", "0.9.0"), Ordering::Greater);
        assert_eq!(compare_versions("v2.3.1", "2.3.0"), Ordering::Greater);
        // Prerelease identifiers follow semver precedence.
        assert_eq!(
            compare_versions("1.0.0-rc.2", "1.0.0-rc.1"),
            Ordering::Greater
        );
        assert_eq!(
            compare_versions("1.0.0-rc.9", "1.0.0-rc.10"),
            Ordering::Less
        );
        assert_eq!(compare_versions("1.0.0", "1.0.0-rc.1"), Ordering::Greater);
        assert_eq!(compare_versions("1.0.0-rc.1", "1.0.0"), Ordering::Less);
        assert_eq!(
            compare_versions("1.0.0-alpha.9", "1.0.0-beta.1"),
            Ordering::Less
        );
        // Build metadata never changes precedence.
        assert_eq!(compare_versions("1.0.0+a", "1.0.0+b"), Ordering::Equal);
        // Unparseable input degrades to a stable string comparison: letters
        // sort after digits, so "ci" reads as newer than any release.
        assert_eq!(compare_versions("ci", "2.0.0"), Ordering::Greater);
    }

    #[test]
    fn releases_atom_parses_tags_in_order() {
        let xml = r#"<?xml version="1.0"?>
<feed><entry>
  <link rel="alternate" type="text/html" href="https://github.com/o/r/releases/tag/v0.2.0"/>
  <title>v0.2.0</title>
</entry><entry>
  <link rel="alternate" type="text/html" href="https://github.com/o/r/releases/tag/v0.1.0"/>
</entry></feed>"#;
        assert_eq!(parse_releases_atom(xml), vec!["v0.2.0", "v0.1.0"]);
        let self_link = "<entry><link rel=\"alternate\" href=\"https://github.com/o/r/releases/tag/v1.0.0\"/><link rel=\"self\" href=\"https://x/atom\"/></entry>";
        assert_eq!(parse_releases_atom(self_link), vec!["v1.0.0"]);
    }

    #[test]
    fn latest_stable_tag_skips_prereleases_and_takes_highest_stable() {
        let tags = vec![
            "v2.0.0-rc.1".to_string(),
            "v1.9.1-dev.3".to_string(),
            "v1.8.1".to_string(), // A later maintenance release on the old branch.
            "v1.9.0".to_string(),
            "v1.8.0-beta.2".to_string(),
        ];
        assert_eq!(latest_stable_tag(&tags).as_deref(), Some("1.9.0"));
        // Every hyphenated tag is a prerelease, whatever the suffix.
        let all_pre = vec![
            "v2.0.0-rc.1".to_string(),
            "v1.9.0-nightly".to_string(),
            "v1.9.0-preview".to_string(),
        ];
        assert_eq!(latest_stable_tag(&all_pre), None);
        // Build metadata is not a prerelease marker (kept verbatim; the
        // comparison ignores it).
        let build = vec!["v2.0.0+build.1".to_string()];
        assert_eq!(latest_stable_tag(&build).as_deref(), Some("2.0.0+build.1"));
    }

    #[test]
    fn sha256sums_binds_the_digest_to_the_exact_asset() {
        const NAME: &str = "IdleTrigger-x64.exe";
        let hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        // BSD-style marker plus CRLF, uppercase normalized to lowercase.
        let sums = format!(
            "{hex} *IdleTrigger-x86.exe\r\n{} *{NAME}\r\n",
            hex.to_ascii_uppercase()
        );
        assert_eq!(parse_sha256sums(&sums, NAME).as_deref(), Some(hex));
        // Plain double-space form also parses.
        assert_eq!(
            parse_sha256sums(&format!("{hex}  {NAME}\n"), NAME).as_deref(),
            Some(hex)
        );
        // Wrong asset, malformed hex, no space: no match.
        assert_eq!(parse_sha256sums(&format!("{hex} *other.exe"), NAME), None);
        assert_eq!(parse_sha256sums(&format!("01 *{NAME}"), NAME), None);
        assert_eq!(parse_sha256sums(&format!("{hex}*{NAME}"), NAME), None);
        assert_eq!(parse_sha256sums("", NAME), None);
    }

    #[test]
    fn api_rejection_classifies_rate_limit_tiers() {
        assert!(matches!(
            classify_api_rejection(403, Some("0"), Some("1000120"), None, 1_000_000),
            ApiRejection::RateLimit { minutes: 2 }
        ));
        assert!(matches!(
            classify_api_rejection(403, Some("0"), Some("999999"), None, 1_000_000),
            ApiRejection::RateLimit { minutes: 0 }
        ));
        assert!(matches!(
            classify_api_rejection(429, Some("0"), None, None, 0),
            ApiRejection::RateLimit { minutes: 0 }
        ));
        assert!(matches!(
            classify_api_rejection(403, Some("42"), None, Some("60"), 0),
            ApiRejection::RetryAfter { minutes: 1 }
        ));
        assert!(matches!(
            classify_api_rejection(404, Some("42"), Some("1000120"), None, 0),
            ApiRejection::Status(404)
        ));
        assert!(matches!(
            classify_api_rejection(500, Some("0"), Some("1000120"), Some("60"), 0),
            ApiRejection::Status(500)
        ));
    }

    fn api_asset_json(digest: Option<String>, url: &str, channel: &Channel) -> Json {
        let mut asset = serde_json::Map::new();
        asset.insert("name".into(), Json::String(channel.asset.into()));
        asset.insert("state".into(), Json::String("uploaded".into()));
        asset.insert("browser_download_url".into(), Json::String(url.into()));
        if let Some(digest) = digest {
            asset.insert("digest".into(), Json::String(digest));
        }
        let mut root = serde_json::Map::new();
        root.insert("tag_name".into(), Json::String("v0.2.0".into()));
        root.insert("draft".into(), Json::Bool(false));
        root.insert("prerelease".into(), Json::Bool(false));
        root.insert("assets".into(), Json::Array(vec![Json::Object(asset)]));
        Json::Object(root)
    }

    fn channel_asset_url(channel: &Channel) -> String {
        format!(
            "https://github.com/{}/releases/download/v0.2.0/{}",
            channel.repo, channel.asset
        )
    }

    #[test]
    fn api_asset_requires_exact_tag_url_and_digest() {
        let url = channel_asset_url(&PRIMARY);
        let digest = format!("sha256:{}", "ab".repeat(32));
        let (asset_url, returned) = parse_api_asset(
            &api_asset_json(Some(digest.clone()), &url, &PRIMARY),
            "0.2.0",
            &PRIMARY,
        )
        .unwrap();
        assert_eq!(asset_url, url);
        assert_eq!(returned, "ab".repeat(32));
        // Missing digest, version drift, draft state: rejected.
        assert!(parse_api_asset(&api_asset_json(None, &url, &PRIMARY), "0.2.0", &PRIMARY).is_err());
        assert!(
            parse_api_asset(
                &api_asset_json(Some(digest.clone()), &url, &PRIMARY),
                "0.3.0",
                &PRIMARY
            )
            .is_err()
        );
        let mut draft = api_asset_json(Some(digest.clone()), &url, &PRIMARY);
        draft
            .as_object_mut()
            .unwrap()
            .insert("draft".into(), Json::Bool(true));
        assert!(parse_api_asset(&draft, "0.2.0", &PRIMARY).is_err());
        // Unexpected host/path/query: rejected.
        assert!(
            parse_api_asset(
                &api_asset_json(
                    Some(digest.clone()),
                    &format!("https://objects.githubusercontent.com/x/{}", PRIMARY.asset),
                    &PRIMARY
                ),
                "0.2.0",
                &PRIMARY
            )
            .is_err()
        );
        assert!(
            parse_api_asset(
                &api_asset_json(
                    Some(digest),
                    &format!("{}?x=1", channel_asset_url(&PRIMARY)),
                    &PRIMARY
                ),
                "0.2.0",
                &PRIMARY
            )
            .is_err()
        );
    }

    #[test]
    fn api_asset_rejects_duplicate_windows_assets() {
        let url = channel_asset_url(&PRIMARY);
        let mut json = api_asset_json(Some(format!("sha256:{}", "ab".repeat(32))), &url, &PRIMARY);
        let assets = json
            .as_object_mut()
            .unwrap()
            .get_mut("assets")
            .unwrap()
            .as_array_mut()
            .unwrap();
        let asset = assets[0].clone();
        assets.push(asset);
        assert!(parse_api_asset(&json, "0.2.0", &PRIMARY).is_err());
    }

    #[test]
    fn replacement_script_stages_and_atomically_replaces() {
        let script = replace_script(
            Path::new(r"C:\cache\IdleTrigger-x64.exe"),
            Path::new(r"C:\app\IdleTrigger.exe"),
            &"a".repeat(64),
        );
        assert!(script.contains("Copy-Item -LiteralPath $src -Destination $new"));
        assert!(script.contains("[System.IO.File]::Replace($new, $dst, $old, $true)"));
        assert!(script.contains("Get-FileHash -Algorithm SHA256"));
        assert!(script.contains("Start-Process -FilePath $dst"));
        assert!(script.contains(REPLACE_ERROR_LOG));
        assert!(!script.contains("Move-Item -LiteralPath $dst -Destination $old"));
        // The failure path relaunches whatever $dst holds — a failed round
        // must never leave the app down — except an updated build that is
        // still alive (startup-confirmation timeout keeps it running).
        assert!(script.contains("$updatedAlive"));
        assert_eq!(script.matches("Start-Process -FilePath $dst").count(), 2);
    }

    #[test]
    fn cleanup_only_runs_with_a_matching_success_marker() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp = |tag: &str| {
            let dir = std::env::temp_dir().join(format!(
                "idletrigger-selfupdate-{tag}-{}-{nanos}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            dir
        };

        // No marker: the previous round never started, nothing is touched.
        let dir = temp("nomarker");
        let staged = dir.join(STAGED_NAME);
        std::fs::write(&staged, b"new").unwrap();
        assert!(!cleanup_applied_update_in(&dir, "1.2.3", None));
        assert!(staged.exists());
        assert!(!replace_error_is_stale(&dir, "1.2.3"));
        let nomarker_dir = dir;

        // Marker mismatch (replacement failed or rolled back): keep staging,
        // backup and marker for the retry window.
        let dir = temp("mismatch");
        std::fs::write(dir.join(STAGED_NAME), b"new").unwrap();
        std::fs::write(dir.join(PENDING_APPLY_MARKER), "1.9.9").unwrap();
        let old = temp("mismatch-old").join("IdleTrigger.exe.old");
        std::fs::write(&old, b"old").unwrap();
        assert!(!replace_error_is_stale(&dir, "1.2.3"));
        assert!(!cleanup_applied_update_in(&dir, "1.2.3", Some(&old)));
        assert!(dir.join(STAGED_NAME).exists());
        assert!(dir.join(PENDING_APPLY_MARKER).exists());
        assert!(old.exists());
        let mismatch_dir = dir;
        let mismatch_old = old.parent().unwrap().to_path_buf();

        // Matching marker (running == target): reclaim everything, idempotent.
        // A replace-error trail alongside it is stale (confirmation timeout
        // while the updated build was already up).
        let dir = temp("match");
        std::fs::write(dir.join(STAGED_NAME), b"new").unwrap();
        std::fs::write(dir.join(REPLACE_SCRIPT), b"script").unwrap();
        std::fs::write(dir.join(PENDING_APPLY_MARKER), "1.2.3").unwrap();
        let old = temp("match-old").join("IdleTrigger.exe.old");
        std::fs::write(&old, b"old").unwrap();
        assert!(replace_error_is_stale(&dir, "1.2.3"));
        assert!(cleanup_applied_update_in(&dir, "1.2.3", Some(&old)));
        assert!(!dir.exists());
        assert!(!old.exists());
        assert!(!cleanup_applied_update_in(&dir, "1.2.3", Some(&old)));
        let match_old = old.parent().unwrap().to_path_buf();

        // A user's own file inside a folder named "update" must survive the
        // cleanup: only updater-written files are removed, and the folder is
        // dropped solely when that leaves it empty.
        let dir = temp("userfile");
        std::fs::write(dir.join(STAGED_NAME), b"new").unwrap();
        std::fs::write(dir.join(PENDING_APPLY_MARKER), "1.2.3").unwrap();
        let user_file = dir.join("my-notes.txt");
        std::fs::write(&user_file, b"keep me").unwrap();
        assert!(cleanup_applied_update_in(&dir, "1.2.3", None));
        assert!(!dir.join(STAGED_NAME).exists());
        assert!(!dir.join(PENDING_APPLY_MARKER).exists());
        assert!(user_file.exists());
        assert!(dir.exists());

        let _ = std::fs::remove_dir_all(&mismatch_dir);
        let _ = std::fs::remove_dir_all(&mismatch_old);
        let _ = std::fs::remove_dir_all(&match_old);
        let _ = std::fs::remove_dir_all(&nomarker_dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_error_log_is_drained_once() {
        let dir = std::env::temp_dir().join(format!(
            "idletrigger-selfupdate-error-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(REPLACE_ERROR_LOG),
            "\u{FEFF}replacement failed boom\r\n",
        )
        .unwrap();
        assert_eq!(
            drain_replace_error(&dir).as_deref(),
            Some("replacement failed boom")
        );
        assert_eq!(drain_replace_error(&dir), None);
        assert!(!dir.join(REPLACE_ERROR_LOG).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_script_escapes_unicode_single_quotes_and_guards_recovery() {
        let script = replace_script(
            Path::new(r"C:\Alex’s Tools\it's\update\staged.exe"),
            Path::new(r"C:\Alex’s Tools\it's\IdleTrigger.exe"),
            "AABB",
        );
        assert!(script.contains(r"C:\Alex’’s Tools\it''s\update\staged.exe"));
        assert!(script.contains(r"C:\Alex’’s Tools\it''s\IdleTrigger.exe"));
        assert!(script.contains("WaitForExit(30000)"));
        assert!(script.contains("-ErrorAction SilentlyContinue"));
    }

    #[test]
    fn manual_discovery_includes_prereleases_while_auto_stays_stable() {
        let tags: Vec<String> = ["v2.8.0", "v2.9.0-preview.1", "v2.9.0-preview.2"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(latest_tag(&tags, false).as_deref(), Some("2.8.0"));
        assert_eq!(latest_tag(&tags, true).as_deref(), Some("2.9.0-preview.2"));

        // Once the matching stable ships, it outranks its previews in both modes.
        let with_stable: Vec<String> = ["v2.8.0", "v2.9.0-preview.2", "v2.9.0"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(latest_tag(&with_stable, false).as_deref(), Some("2.9.0"));
        assert_eq!(latest_tag(&with_stable, true).as_deref(), Some("2.9.0"));
    }

    #[test]
    fn api_asset_allows_prerelease_only_for_prerelease_target() {
        let digest = "a".repeat(64);
        let payload = |tag: &str, pre: bool| -> Json {
            let mut asset = serde_json::Map::new();
            asset.insert("name".into(), Json::String(PRIMARY.asset.into()));
            asset.insert("state".into(), Json::String("uploaded".into()));
            asset.insert(
                "browser_download_url".into(),
                Json::String(format!(
                    "https://github.com/{}/releases/download/v{tag}/{}",
                    PRIMARY.repo, PRIMARY.asset
                )),
            );
            asset.insert("digest".into(), Json::String(format!("sha256:{digest}")));
            let mut root = serde_json::Map::new();
            root.insert("tag_name".into(), Json::String(format!("v{tag}")));
            root.insert("draft".into(), Json::Bool(false));
            root.insert("prerelease".into(), Json::Bool(pre));
            root.insert("assets".into(), Json::Array(vec![Json::Object(asset)]));
            Json::Object(root)
        };
        assert!(
            parse_api_asset(
                &payload("2.9.0-preview.1", true),
                "2.9.0-preview.1",
                &PRIMARY
            )
            .is_ok()
        );
        assert!(parse_api_asset(&payload("2.9.0", true), "2.9.0", &PRIMARY).is_err());
    }

    #[test]
    fn parse_semver_rejects_empty_prerelease_segments() {
        assert!(parse_semver("2.9.0-").is_none());
        assert!(parse_semver("2.9.0-rc..1").is_none());
        assert!(parse_semver("2.9.0-.1").is_none());
        assert!(parse_semver("2.9.0-rc.1").is_some());
    }
}
