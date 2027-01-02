//! Automatic-task runtime: low-frequency scan loop and rule evaluation.
//!
//! State actions (stay awake / idle monitor overrides) are runtime overrides
//! that never rewrite the user's manual toggles. Event actions go through
//! the cancellable countdown window. Rules come from the normalized
//! `candykit-core` model; occurrence bookkeeping lives in the data
//! folder's `state.json`.

pub(crate) mod processes;
pub(crate) mod rules;
mod scanner;
mod schedule;

use candykit_core::i18n::MsgKey;
use scanner::*;
pub use schedule::next_scheduled;
use schedule::*;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use candykit_core::automation as auto;

/// Runtime state-action overrides layered on top of the manual config.
static OVERRIDES: Mutex<auto::EffectiveState> = Mutex::new(auto::EffectiveState {
    stay_awake: false,
    keep_screen_on: false,
    pause_stay_awake: false,
    enable_idle: false,
    idle_minutes: auto::DEFAULT_IDLE_MINUTES,
    pause_idle: false,
    stay_awake_sources: Vec::new(),
});
static ACTIVE_RULES: Mutex<Vec<auto::Rule>> = Mutex::new(Vec::new());
/// Rules whose battery threshold already fired; cleared on recovery so each
/// threshold crossing triggers exactly once until the percentage recovers.
static BATTERY_FIRED: std::sync::LazyLock<Mutex<std::collections::HashSet<String>>> =
    std::sync::LazyLock::new(|| Mutex::new(std::collections::HashSet::new()));

/// Display name for a rule: saved names verbatim, or the language-following
/// summary when the user left the name blank (blank names persist since the
/// summary must follow language switches, not freeze at creation time).
pub fn display_name(rule: &auto::Rule) -> String {
    if rule.name.is_empty() {
        crate::automation::rules::rule_summary(rule)
    } else {
        rule.name.clone()
    }
}

/// aggregate_state with the display fallback applied: nameless stay-awake
/// rules contribute their summary to the reason sources, so the panel never
/// renders an empty 「task ""」.
fn aggregate_display_state<'a>(
    rules: impl IntoIterator<Item = &'a auto::Rule>,
) -> auto::EffectiveState {
    let rules: Vec<&auto::Rule> = rules.into_iter().collect();
    let mut state = auto::aggregate_state(rules.iter().copied());
    // aggregate_state pushes enabled stay-awake names in iteration order;
    // the nameless summaries line up with the empty slots one-to-one.
    let mut summaries = rules
        .iter()
        .filter(|r| r.enabled && r.action == auto::ACTION_STAY_AWAKE && r.name.is_empty())
        .map(|r| crate::automation::rules::rule_summary(r));
    for source in &mut state.stay_awake_sources {
        if source.is_empty()
            && let Some(summary) = summaries.next()
        {
            *source = summary;
        }
    }
    state
}

pub fn overrides() -> auto::EffectiveState {
    crate::runtime::lock(&OVERRIDES).clone()
}

pub static RULES: Mutex<Vec<auto::Rule>> = Mutex::new(Vec::new());

/// Validation issues from the last reload (Go State.Issues): the manager list
/// marks the affected rows as invalid instead of hiding them.
pub static ISSUES: Mutex<Vec<auto::RuleIssue>> = Mutex::new(Vec::new());
pub static STATE_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
// Recovering lock: a torn record inserts a duplicate occurrence at worst —
// the same-day dedup absorbs it and the next persist rewrites whole state.
pub static RUNTIME_STATE: Mutex<auto::RuntimeState> = Mutex::new(auto::RuntimeState {
    last_occurrences: BTreeMap::new(),
    restore_taskbar_accent: false,
    window_pinned: false,
});

/// Reads the remembered always-on-top pin state from `state.json`.
pub(crate) fn saved_window_pinned() -> bool {
    crate::runtime::lock(&RUNTIME_STATE).window_pinned
}

/// Persists the main-window always-on-top toggle into `state.json`.
pub(crate) fn save_window_pinned(pinned: bool) {
    let changed = {
        let mut state = crate::runtime::lock(&RUNTIME_STATE);
        if state.window_pinned == pinned {
            false
        } else {
            state.window_pinned = pinned;
            true
        }
    };
    if changed && let Err(error) = persist_state() {
        crate::log_line(&format!("save window pinned state failed: {error}"));
    }
}

/// Persists whether dark-mode return should restore Windows' taskbar accent.
pub(crate) fn set_restore_taskbar_accent(value: bool) {
    let changed = {
        let mut state = crate::runtime::lock(&RUNTIME_STATE);
        if state.restore_taskbar_accent == value {
            false
        } else {
            state.restore_taskbar_accent = value;
            true
        }
    };
    if changed && let Err(error) = persist_state() {
        crate::log_line(&format!("save taskbar accent state failed: {error}"));
    }
}

/// Consumes and clears the persisted taskbar-accent restore flag.
pub(crate) fn take_restore_taskbar_accent() -> bool {
    let was_set = {
        let mut state = crate::runtime::lock(&RUNTIME_STATE);
        let prev = state.restore_taskbar_accent;
        state.restore_taskbar_accent = false;
        prev
    };
    if was_set && let Err(error) = persist_state() {
        crate::log_line(&format!("save taskbar accent state failed: {error}"));
    }
    was_set
}

/// An event action waiting for the countdown window.
#[derive(Clone)]
pub struct PendingAction {
    pub rule: Option<auto::Rule>,
    pub action: String,
    pub seconds: i32,
    pub rule_id: String,
    /// Some(date) when the rule is `once`; cancel disables the rule.
    pub once_date: Option<String>,
}

impl PendingAction {
    pub fn is_current(&self) -> bool {
        #[cfg(feature = "devtools")]
        if self.rule.is_none() && crate::devtools::preview_only() {
            return true;
        }
        crate::cfg_map(|c| c.automation.enabled)
            && self.rule.as_ref().is_some_and(|expected| {
                crate::runtime::lock(&RULES)
                    .iter()
                    .any(|rule| rule.enabled && rule == expected)
            })
    }
}

pub static PENDING_ACTION: Mutex<Option<PendingAction>> = Mutex::new(None);
pub static ACTION_BUSY: AtomicBool = AtomicBool::new(false);

// One baseline per rule, and absence grace per target shared by conditions
// and edges. A short restart must not create a second process-start event.
#[derive(Default)]
struct ProcessTracker {
    targets: BTreeMap<String, Presence>,
    edges: BTreeMap<String, (auto::Rule, bool)>,
}
#[derive(Default)]
struct Presence {
    /// Last confirmed observation; `None` until the first resolvable scan.
    known: Option<bool>,
    absent_since: Option<std::time::Instant>,
    /// The latest scan could not query every same-name instance.
    uncertain: bool,
}
impl Presence {
    /// `None` means absence is not confirmable (a same-name instance could
    /// not be queried): hold the last known state instead of manufacturing
    /// an exit. Confirmed absence still travels the exit grace window.
    fn update(&mut self, observed: Option<bool>, now: std::time::Instant) -> bool {
        match observed {
            Some(true) => {
                self.known = Some(true);
                self.absent_since = None;
            }
            Some(false) => {
                if self.known == Some(true) {
                    let since = self.absent_since.get_or_insert(now);
                    if now.saturating_duration_since(*since) >= EXIT_GRACE {
                        self.known = Some(false);
                        self.absent_since = None;
                    }
                } else {
                    self.known = Some(false);
                }
            }
            None => {}
        }
        self.uncertain = observed.is_none();
        self.known.unwrap_or(false)
    }
}
impl ProcessTracker {
    fn observe(
        &mut self,
        rules: &[auto::Rule],
        snapshot: Option<&Snapshot>,
        now: std::time::Instant,
    ) -> Option<BTreeMap<String, bool>> {
        self.edges
            .retain(|_, (previous, _)| rules.iter().any(|r| r.enabled && r == previous));
        let targets: BTreeMap<_, _> = rules
            .iter()
            .filter(|r| r.enabled)
            .flat_map(|r| &r.processes)
            .map(|t| (t.key(), t))
            .collect();
        self.targets.retain(|key, _| targets.contains_key(key));
        let Some(snapshot) = snapshot else {
            // A whole-snapshot failure is not evidence of absence — the same
            // contract as the per-target uncertain hold. Keep every target's
            // last known presence so one failed Toolhelp round cannot drop
            // stay-awake overrides. Event conditions separately require a
            // fresh, confirmed observation. Unobserved targets read as absent
            // only in the state/edge observation map.
            for presence in self.targets.values_mut() {
                presence.uncertain = true;
            }
            return Some(
                targets
                    .keys()
                    .map(|key| {
                        let known = self.targets.get(key).and_then(|p| p.known);
                        (key.clone(), known.unwrap_or(false))
                    })
                    .collect(),
            );
        };
        let mut observations = BTreeMap::new();
        for (key, target) in targets {
            let entry = self.targets.entry(key.clone()).or_default();
            let was_uncertain = entry.uncertain;
            let present = entry.update(target_present(target, snapshot), now);
            if entry.uncertain && !was_uncertain {
                crate::log_line(&format!(
                    "automation: could not query every {} instance; holding last state",
                    target.executable
                ));
            }
            observations.insert(key, present);
        }
        Some(observations)
    }

    /// System actions require a confirmed condition from this scan. State
    /// overrides may hold their last observation on failure, but a failed
    /// query must never manufacture permission to shut down or sleep.
    fn event_condition(&self, rule: &auto::Rule) -> bool {
        if rule.processes.is_empty() {
            return true;
        }
        let confirmed = |target: &auto::ProcessTarget, expected| {
            self.targets
                .get(&target.key())
                .is_some_and(|presence| !presence.uncertain && presence.known == Some(expected))
        };
        match rule.process_logic.as_str() {
            auto::LOGIC_ALL => rule.processes.iter().all(|target| confirmed(target, true)),
            auto::LOGIC_NONE => rule.processes.iter().all(|target| confirmed(target, false)),
            _ => rule.processes.iter().any(|target| confirmed(target, true)),
        }
    }

    fn edge(&mut self, rule: &auto::Rule, present: bool) -> bool {
        let previous = self.edges.insert(rule.id.clone(), (rule.clone(), present));
        let Some((previous_rule, previous)) = previous else {
            return false;
        };
        previous_rule == *rule
            && match rule.trigger.as_str() {
                auto::TRIGGER_PROCESS_STARTED => !previous && present,
                auto::TRIGGER_PROCESS_EXITED => previous && !present,
                _ => false,
            }
    }
}
// Recovering lock: a torn update costs at most one extra or missed
// process-start/exit edge; the next 5s scan rebuilds the baseline.
static PROCESS_TRACKER: Mutex<ProcessTracker> = Mutex::new(ProcessTracker {
    targets: BTreeMap::new(),
    edges: BTreeMap::new(),
});
struct WaitingEvent {
    rule: auto::Rule,
    occurrence: Option<String>,
    deadline: std::time::Instant,
}
// Recovering lock: a torn take-and-reinsert drops a pending event that was
// already en route — the same outcome as the deadline expiring.
static WAITING_EVENTS: Mutex<BTreeMap<String, WaitingEvent>> = Mutex::new(BTreeMap::new());

struct IncomingEvent {
    rule: auto::Rule,
    received_at: std::time::Instant,
}
// At most one unprocessed event per rule. The condition variable wakes the
// existing scanner promptly without moving process queries onto the UI thread.
static INCOMING_EVENTS: (Mutex<Vec<IncomingEvent>>, Condvar) =
    (Mutex::new(Vec::new()), Condvar::new());
// Bumped by reload_rules so the scanner's wait predicate sees "rules changed"
// even though a reload enqueues no event: notify_one alone cannot wake a
// `pending.is_empty()` predicate that is still true.
static RULES_VERSION: AtomicU64 = AtomicU64::new(1);

pub(crate) fn rules_version() -> u64 {
    RULES_VERSION.load(Ordering::SeqCst)
}

const SCAN_INTERVAL: Duration = Duration::from_secs(5);
const EXIT_GRACE: Duration = Duration::from_secs(5);

pub fn reload_rules() {
    let Some(app_cfg) = crate::runtime::config_app() else {
        return;
    };
    let (normalized, issues) = auto::prepare_rules(&app_cfg.automation.rules);
    let runtime = auto::runtime_rules(normalized, &issues);
    let issue_count = issues.len();
    *crate::runtime::lock(&ISSUES) = issues;
    let enabled = crate::cfg_map(|c| c.automation.enabled);
    let mut active = crate::runtime::lock(&ACTIVE_RULES);
    active.retain(|rule| {
        enabled
            && runtime
                .iter()
                .any(|current| current.enabled && current == rule)
    });
    publish_overrides(aggregate_display_state(active.iter()));
    drop(active);
    let is_current = |rule: &auto::Rule| {
        enabled
            && runtime
                .iter()
                .any(|current| current.enabled && current == rule)
    };
    crate::runtime::lock(&WAITING_EVENTS).retain(|_, pending| is_current(&pending.rule));
    crate::runtime::lock(&INCOMING_EVENTS.0).retain(|pending| is_current(&pending.rule));
    if !enabled {
        *crate::runtime::lock(&PROCESS_TRACKER) = ProcessTracker::default();
    }
    // Battery markers belong to live rules only: a deleted or disabled rule
    // must not leave a stale fired entry behind (it would suppress the
    // first crossing of a later rule reusing the id). A new threshold is a
    // new trigger; editing its name/action must not re-fire a still-low level.
    let previous = crate::runtime::lock(&RULES).clone();
    crate::runtime::lock(&BATTERY_FIRED).retain(|id| {
        enabled
            && runtime.iter().any(|rule| {
                &rule.id == id
                    && rule.enabled
                    && rule.trigger == auto::TRIGGER_BATTERY_BELOW
                    && previous.iter().any(|old| {
                        old.id == rule.id
                            && old.enabled
                            && old.trigger == rule.trigger
                            && old.battery_level == rule.battery_level
                    })
            })
    });
    *crate::runtime::lock(&RULES) = runtime;
    crate::log_line(&format!(
        "automation rules loaded: {} ({} issues)",
        crate::runtime::lock(&RULES).len(),
        issue_count
    ));
    // State rules whose entries were dropped above only regain effect at the
    // scanner's next wakeup (up to 5s away) — nudge it now so a rename-only
    // edit doesn't blip the panel's reason line or briefly release Stay
    // Awake. The version bump is what makes the wake effective (the wait
    // predicate re-checks "no pending events AND rules unchanged", and a
    // reload enqueues no event); bumping under the event lock keeps the
    // predicate's last evaluation and the notify from racing apart.
    {
        let _pending = crate::runtime::lock(&INCOMING_EVENTS.0);
        RULES_VERSION.fetch_add(1, Ordering::SeqCst);
    }
    wake();
}

pub fn wake() {
    // Synchronize with `wait_while` / `wait_timeout_while` on `INCOMING_EVENTS.0`
    // so an update to `RULES_VERSION` or `EXITING` can never suffer a lost wakeup.
    let _guard = crate::runtime::lock(&INCOMING_EVENTS.0);
    INCOMING_EVENTS.1.notify_one();
}

pub fn spawn(state_path: PathBuf) {
    let (state, err) = auto::load_runtime_state(&state_path);
    if let Some(err) = err {
        crate::log_line(&format!("automation state: {err}"));
        // Preserve the corrupt file for inspection instead of silently
        // resetting every occurrence checkpoint.
        let backup = state_path.with_extension(format!(
            "json.corrupt-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        ));
        if std::fs::rename(&state_path, &backup).is_ok() {
            crate::log_line(&format!(
                "automation state file preserved as {}",
                backup.display()
            ));
        }
    }
    *crate::runtime::lock(&RUNTIME_STATE) = state;
    *crate::runtime::lock(&STATE_PATH) = Some(state_path);

    std::thread::Builder::new()
        .name("automation".into())
        .spawn(|| {
            let mut first_tick = true;
            loop {
                if crate::EXITING.load(Ordering::SeqCst) {
                    return;
                }
                // Sample the version BEFORE tick: a reload during tick or
                // during the wait then changes it under us and the wait
                // predicate turns false, so the loop re-runs tick with the
                // fresh rules immediately instead of after SCAN_INTERVAL.
                let seen_version = rules_version();
                crate::runtime::catch_and_log("automation", || {
                    if let Err(err) = tick(first_tick) {
                        crate::log_line(&format!("automation tick error: {err}"));
                    }
                });
                first_tick = false;
                let automation_on = crate::cfg_map(|c| c.automation.enabled);
                let pending = crate::runtime::lock(&INCOMING_EVENTS.0);
                if automation_on {
                    let _ = INCOMING_EVENTS
                        .1
                        .wait_timeout_while(pending, SCAN_INTERVAL, |pending| {
                            !crate::EXITING.load(Ordering::SeqCst)
                                && pending.is_empty()
                                && rules_version() == seen_version
                        })
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                } else {
                    // Sleep with 0 Hz wakeups while automation is disabled;
                    // `reload_rules()` / `wake()` wakes immediately on change or exit.
                    drop(
                        INCOMING_EVENTS
                            .1
                            .wait_while(pending, |pending| {
                                !crate::EXITING.load(Ordering::SeqCst)
                                    && pending.is_empty()
                                    && rules_version() == seen_version
                            })
                            .unwrap_or_else(|poisoned| poisoned.into_inner()),
                    );
                }
            }
        })
        .expect("spawn automation thread");
}

fn tick(first_tick: bool) -> Result<(), String> {
    let observed_at = std::time::Instant::now();
    // Skip enumerating all OS processes every 5s when automation is off or
    // when no enabled rule references any process condition.
    let need_processes = crate::cfg_map(|c| c.automation.enabled)
        && crate::runtime::lock(&RULES)
            .iter()
            .any(|r| r.enabled && !r.processes.is_empty());
    let snapshot = if need_processes {
        Snapshot::take()
    } else {
        None
    };
    let res = tick_with_snapshot(
        first_tick,
        snapshot,
        local_now()?,
        std::time::Instant::now(),
        observed_at,
    );
    if !need_processes { Ok(()) } else { res }
}

fn tick_with_snapshot(
    first_tick: bool,
    snapshot: Option<Snapshot>,
    now: LocalNow,
    monotonic_now: std::time::Instant,
    observed_at: std::time::Instant,
) -> Result<(), String> {
    // Reload publishes config/rules under the same writer lock. A scan may
    // not publish obsolete overrides or queue an event after a rule edit.
    let _configuration = crate::runtime::config_writer();
    let enabled = crate::cfg_map(|c| c.automation.enabled);
    let rules = crate::runtime::lock(&RULES).clone();
    if !enabled {
        crate::runtime::lock(&WAITING_EVENTS).clear();
        crate::runtime::lock(&INCOMING_EVENTS.0).clear();
        crate::runtime::lock(&BATTERY_FIRED).clear();
        *crate::runtime::lock(&PROCESS_TRACKER) = ProcessTracker::default();
        clear_overrides();
        return Ok(());
    }
    let (observations, event_conditions) = {
        let mut tracker = crate::runtime::lock(&PROCESS_TRACKER);
        let observations = tracker.observe(&rules, snapshot.as_ref(), monotonic_now);
        let conditions: BTreeMap<_, _> = rules
            .iter()
            .filter(|rule| rule.enabled && auto::is_event_action(&rule.action))
            .map(|rule| (rule.id.clone(), tracker.event_condition(rule)))
            .collect();
        (observations, conditions)
    };
    let condition = |rule: &auto::Rule| {
        rule.processes.is_empty()
            || observations
                .as_ref()
                .is_some_and(|present| evaluate_logic(rule, present))
    };

    let mut active = Vec::new();
    let waiting = std::mem::take(&mut *crate::runtime::lock(&WAITING_EVENTS));
    for (id, pending) in waiting {
        let rule = &pending.rule;
        if !rules
            .iter()
            .any(|current| current == rule && current.enabled)
        {
            continue;
        }
        if monotonic_now >= pending.deadline {
            skip_event(rule, pending.occurrence);
        } else if event_conditions.get(id.as_str()) == Some(&true) {
            fire_event(rule, pending.occurrence);
        } else {
            crate::runtime::lock(&WAITING_EVENTS).insert(id, pending);
        }
    }
    let incoming = std::mem::take(&mut *crate::runtime::lock(&INCOMING_EVENTS.0));
    for pending in incoming {
        if pending.received_at > observed_at {
            // The event arrived during this scan. Wake again and observe
            // processes AFTER its arrival instead of using an older snapshot.
            crate::runtime::lock(&INCOMING_EVENTS.0).push(pending);
            continue;
        }
        let rule = &pending.rule;
        if rules
            .iter()
            .any(|current| current.enabled && current == rule)
        {
            consider_event(
                rule,
                None,
                event_conditions.get(&rule.id) == Some(&true),
                pending.received_at,
                monotonic_now,
            );
        }
    }
    for rule in &rules {
        if !rule.enabled {
            continue;
        }
        match rule.trigger.as_str() {
            auto::TRIGGER_PROCESS_RUNNING => {
                if condition(rule) {
                    active.push(rule);
                }
            }
            auto::TRIGGER_TIME_WINDOW => {
                if in_time_window(rule, &now) && condition(rule) {
                    active.push(rule);
                }
            }
            auto::TRIGGER_ONCE | auto::TRIGGER_DAILY | auto::TRIGGER_WEEKLY => {
                if first_tick || crate::runtime::lock(&WAITING_EVENTS).contains_key(&rule.id) {
                    continue; // Establish the first observation before scheduling events.
                }
                if day_matches(rule, &now) && schedule_due(&now, &rule.time) {
                    let occurrence = format!("{}T{}", now.date, rule.time);
                    let already = crate::runtime::lock(&RUNTIME_STATE)
                        .has_scheduled_occurrence(&rule.id, &occurrence);
                    if !already {
                        consider_event(
                            rule,
                            Some(occurrence),
                            event_conditions.get(&rule.id) == Some(&true),
                            monotonic_now,
                            monotonic_now,
                        );
                    }
                }
            }
            auto::TRIGGER_PROCESS_STARTED | auto::TRIGGER_PROCESS_EXITED => {
                if snapshot.is_none() {
                    continue;
                }
                let Some(present) = observations.as_ref() else {
                    continue;
                };
                let matched = evaluate_logic(rule, present);
                let fire = crate::runtime::lock(&PROCESS_TRACKER).edge(rule, matched);
                if fire {
                    fire_event(rule, None);
                }
            }
            _ => {}
        }
    }
    *crate::runtime::lock(&ACTIVE_RULES) = active.iter().map(|rule| (*rule).clone()).collect();
    publish_overrides(aggregate_display_state(active));
    if snapshot.is_none() {
        Err("process snapshot failed".into())
    } else {
        Ok(())
    }
}

fn clear_overrides() {
    crate::runtime::lock(&ACTIVE_RULES).clear();
    publish_overrides(auto::EffectiveState::default());
}

/// WTS events wake the scanner to evaluate their optional process conditions.
pub fn on_session_event(locked: bool) {
    let trigger = if locked {
        auto::TRIGGER_SESSION_LOCKED
    } else {
        auto::TRIGGER_SESSION_UNLOCKED
    };
    receive_events(trigger, None);
}

/// Resume events have no wall-clock occurrence checkpoint.
pub fn on_resume() {
    receive_events(auto::TRIGGER_ON_RESUME, None);
}

/// Battery transitions edge-detect per rule: a rule fires once when the
/// percentage drops below its level, then re-arms when it climbs back to the
/// level. Replaces the armed bookkeeping with a small fired set.
pub fn on_battery(ac_online: bool, percent: i32) {
    if (0..=100).contains(&percent) {
        receive_events(auto::TRIGGER_BATTERY_BELOW, Some((ac_online, percent)));
    }
}

fn receive_events(trigger: &str, battery: Option<(bool, i32)>) {
    // Match rules, merge events and reload under the same lock, so disable /
    // re-enable or an edit cannot revive an event from an earlier rule version.
    let _configuration = crate::runtime::config_writer();
    if !crate::cfg_map(|c| c.automation.enabled) {
        return;
    }
    let rules = crate::runtime::lock(&RULES).clone();
    let mut fired = crate::runtime::lock(&BATTERY_FIRED);
    let waiting = crate::runtime::lock(&WAITING_EVENTS);
    let mut incoming = crate::runtime::lock(&INCOMING_EVENTS.0);
    for rule in rules
        .iter()
        .filter(|rule| rule.enabled && rule.trigger == trigger)
    {
        if let Some((ac_online, percent)) = battery {
            // Only re-arm once the real battery percentage actually climbs back
            // above the threshold (+2% hysteresis), never on a brief AC bounce.
            if percent >= (rule.battery_level + 2).min(100) {
                fired.remove(&rule.id);
                continue;
            }
            if ac_online || percent >= rule.battery_level {
                continue;
            }
            if !fired.insert(rule.id.clone()) {
                continue;
            }
        }
        if !waiting.contains_key(&rule.id)
            && !incoming.iter().any(|pending| pending.rule.id == rule.id)
        {
            incoming.push(IncomingEvent {
                rule: rule.clone(),
                received_at: std::time::Instant::now(),
            });
        }
    }
    if !incoming.is_empty() {
        INCOMING_EVENTS.1.notify_one();
    }
}

fn consider_event(
    rule: &auto::Rule,
    occurrence: Option<String>,
    condition_met: bool,
    received_at: std::time::Instant,
    now: std::time::Instant,
) {
    if crate::runtime::lock(&WAITING_EVENTS).contains_key(&rule.id) {
        return; // Repeated events must not restart the original wait deadline.
    }
    let deadline = (rule.blocked_policy == auto::BLOCKED_WAIT && rule.max_wait_minutes > 0)
        .then(|| received_at + Duration::from_secs(rule.max_wait_minutes as u64 * 60));
    if deadline.is_some_and(|deadline| now >= deadline) {
        skip_event(rule, occurrence);
    } else if condition_met {
        fire_event(rule, occurrence);
    } else if let Some(deadline) = deadline {
        crate::runtime::lock(&WAITING_EVENTS).insert(
            rule.id.clone(),
            WaitingEvent {
                rule: rule.clone(),
                occurrence,
                deadline,
            },
        );
    } else {
        skip_event(rule, occurrence);
    }
}

fn skip_event(rule: &auto::Rule, occurrence: Option<String>) {
    if let Some(occurrence) = occurrence {
        record_occurrence(rule, occurrence);
    } else {
        crate::log_line(&format!(
            "automation event {} skipped (process condition or wait deadline)",
            rule.id
        ));
    }
}

fn publish_overrides(state: auto::EffectiveState) {
    let mut current = crate::runtime::lock(&OVERRIDES);
    let changed = *current != state;
    *current = state;
    drop(current);
    if changed {
        request_refresh();
    }
}
fn request_refresh() {
    unsafe {
        let hidden = crate::hwnd(&crate::HIDDEN);
        // Same recipient check as fire_event: a null HWND cannot deliver.
        if hidden.is_invalid() {
            return;
        }
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
            Some(hidden),
            crate::WM_REFRESH_UI,
            windows::Win32::Foundation::WPARAM(0),
            windows::Win32::Foundation::LPARAM(0),
        );
    }
}

fn fire_event(rule: &auto::Rule, occurrence: Option<String>) {
    dispatch_event(rule, occurrence, || unsafe {
        let hidden = crate::hwnd(&crate::HIDDEN);
        // A null HWND posts a thread message successfully, but no window will
        // consume it. Treat a missing recipient as a failed dispatch.
        !hidden.is_invalid()
            && windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(hidden),
                crate::WM_ACTION_SHOW,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
            )
            .is_ok()
    });
}

fn dispatch_event(rule: &auto::Rule, occurrence: Option<String>, notify: impl FnOnce() -> bool) {
    if let Some(occurrence) = occurrence
        && !record_occurrence(rule, occurrence)
    {
        return;
    }
    if ACTION_BUSY
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        crate::log_line(&format!(
            "automation event {} skipped (countdown busy)",
            rule.id
        ));
        // Surface the skip through the save-error dialog channel: dropping
        // a scheduled action silently is hard to diagnose from the tray.
        crate::runtime::lock(&SAVE_ERRORS).insert(
            format!("{}-busy", rule.id),
            crate::t_args(MsgKey::AutomationEventSkippedBusy, &[&display_name(rule)]),
        );
        request_refresh();
        return;
    }
    let seconds = rule.warning_seconds.max(auto::MIN_WARNING_SECONDS);
    let mut pending = crate::runtime::lock(&PENDING_ACTION);
    *pending = Some(PendingAction {
        rule: Some(rule.clone()),
        action: rule.action.clone(),
        seconds,
        rule_id: rule.id.clone(),
        once_date: rule_once_date(rule),
    });
    if !notify() {
        *pending = None;
        ACTION_BUSY.store(false, Ordering::SeqCst);
        drop(pending);
        crate::log_line(&format!(
            "automation event {} skipped (dispatch failed)",
            rule.id
        ));
    }
}

static SAVE_ERRORS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn record_occurrence(rule: &auto::Rule, occurrence: String) -> bool {
    // Remember cancelled occurrences in this process too: do not retry the
    // same action or show another error on every scan during its grace window.
    crate::runtime::lock(&RUNTIME_STATE).record_scheduled_occurrence(&rule.id, occurrence);
    match persist_state() {
        Ok(()) => true,
        Err(error) => {
            crate::log_line(&format!(
                "automation event {} cancelled: state save failed: {error}",
                rule.id
            ));
            crate::runtime::lock(&SAVE_ERRORS).insert(
                rule.id.clone(),
                crate::t_args(
                    MsgKey::AutomationCheckpointFailed,
                    &[&display_name(rule), &error.to_string()],
                ),
            );
            request_refresh();
            false
        }
    }
}

/// Display worker failures on the UI thread, with no scheduler locks held.
pub fn show_save_errors() {
    let errors = std::mem::take(&mut *crate::runtime::lock(&SAVE_ERRORS));
    for message in errors.into_values() {
        crate::ui::push_toast(crate::ui::state::ToastKind::Error, message);
    }
}

fn persist_state() -> std::io::Result<()> {
    let path = crate::runtime::lock(&STATE_PATH)
        .clone()
        .ok_or_else(|| std::io::Error::other("automation state path unavailable"))?;
    let state = crate::runtime::lock(&RUNTIME_STATE).clone();
    auto::save_runtime_state(&path, &state)
}

/// Cancelling a one-shot rule disables only that specific rule (identified
/// by the rule_id carried in the pending action), not every once rule.
/// Save failures surface through the async save-error channel: a blocking
/// dialog here would delay (or, unattended, stop) the action that follows.
pub fn disable_rule_after_cancel(rule_id: &str) {
    let base = crate::runtime::lock(&RULES).clone();
    let mut rules = base.clone();
    let Some(rule) = rules
        .iter_mut()
        .find(|r| r.id == rule_id && r.trigger == auto::TRIGGER_ONCE && r.enabled)
    else {
        return;
    };
    rule.enabled = false;
    let rule_name = display_name(rule);
    if let Err(err) = crate::save_automation_rules(&base, &rules) {
        crate::runtime::lock(&SAVE_ERRORS).insert(
            format!("{rule_id}-disable"),
            crate::t_args(MsgKey::AutomationOnceDisableFailed, &[&rule_name, &err]),
        );
        request_refresh();
    }
}

#[cfg(test)]
mod date_tests {
    use super::*;
    #[test]
    fn civil_dates_roundtrip_across_epoch_and_leap_boundaries() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(weekday_of(days_from_civil(2026, 9, 13)), 0);
        for date in [
            (1969, 12, 31),
            (1970, 1, 1),
            (2000, 2, 29),
            (2026, 9, 13),
            (2100, 3, 1),
        ] {
            assert_eq!(
                civil_from_days(days_from_civil(date.0, date.1, date.2)),
                date
            );
        }
        assert_eq!(
            civil_from_days(days_from_civil(2024, 2, 28) + 1),
            (2024, 2, 29)
        );
    }
}

#[cfg(test)]
mod runtime_tests {
    use super::*;
    use std::collections::BTreeSet;
    #[test]
    fn checkpoint_failure_blocks_dispatch_and_success_is_saved_before_notification() {
        let _test = crate::runtime::lock(&crate::CONFIG_TEST_LOCK);
        let old_state = std::mem::take(&mut *crate::runtime::lock(&RUNTIME_STATE));
        let old_path = crate::runtime::lock(&STATE_PATH).take();
        let old_errors = std::mem::take(&mut *crate::runtime::lock(&SAVE_ERRORS));
        let directory = std::env::temp_dir().join(format!(
            "CandyKit-checkpoint-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        let path = directory.join("CandyKit.state.json");
        // A directory at the destination makes the atomic replacement fail.
        std::fs::create_dir_all(&path).unwrap();
        *crate::runtime::lock(&STATE_PATH) = Some(path.clone());
        let rule = auto::Rule {
            id: "checkpoint-test".into(),
            name: "Checkpoint test".into(),
            action: auto::ACTION_LOCK.into(),
            trigger: auto::TRIGGER_DAILY.into(),
            ..Default::default()
        };
        let occurrence = "2026-09-13T12:00";
        dispatch_event(&rule, Some(occurrence.into()), || {
            panic!("failed save must not dispatch")
        });
        assert!(!ACTION_BUSY.load(Ordering::SeqCst));
        assert!(crate::runtime::lock(&PENDING_ACTION).is_none());
        assert!(
            crate::runtime::lock(&RUNTIME_STATE).has_scheduled_occurrence(&rule.id, occurrence)
        );
        assert!(crate::runtime::lock(&SAVE_ERRORS).contains_key(&rule.id));
        assert!(path.is_dir());

        std::fs::remove_dir(&path).unwrap();
        let next = "2026-09-14T12:00";
        let mut notified = false;
        dispatch_event(&rule, Some(next.into()), || {
            let (saved, error) = auto::load_runtime_state(&path);
            assert!(error.is_none());
            assert!(saved.has_scheduled_occurrence(&rule.id, next));
            notified = true;
            false // Do not deliver a real action to the UI.
        });
        assert!(notified);
        assert!(!ACTION_BUSY.load(Ordering::SeqCst));
        assert!(crate::runtime::lock(&PENDING_ACTION).is_none());
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&directory).unwrap();
        *crate::runtime::lock(&RUNTIME_STATE) = old_state;
        *crate::runtime::lock(&STATE_PATH) = old_path;
        *crate::runtime::lock(&SAVE_ERRORS) = old_errors;
    }

    fn test_rule(toml_body: &str) -> auto::Rule {
        let wrapped = format!(
            "schema_version = 1\n[[automation.rules]]\n{}",
            toml_body.replace("[[processes]]", "[[automation.rules.processes]]")
        );
        let cfg: candykit_core::schema::AppConfig =
            candykit_core::schema::migrate_v3::parse_v3_toml(&format!(
                "[[automation_rules]]\n{}",
                toml_body.replace("[[processes]]", "[[automation_rules.processes]]")
            ))
            .unwrap();
        let _ = wrapped;
        let (normalized, issues) = auto::prepare_rules(&cfg.automation.rules);
        auto::runtime_rules(normalized, &issues).remove(0)
    }

    #[test]
    fn scheduled_process_conditions_wait_and_expire_without_dispatch() {
        let _test = crate::runtime::lock(&crate::CONFIG_TEST_LOCK);
        let previous_config = crate::runtime::lock(&crate::CONFIG_APP).replace(
            std::sync::Arc::new(candykit_core::schema::AppConfig::default()),
        );
        crate::cfg_edit(|c| c.automation.enabled = true);
        let rule = test_rule(
            r#"
id = "condition-test"
name = "condition test"
enabled = true
action = "lock"
trigger = "daily"
time = "12:00"
process_logic = "any"
blocked_policy = "wait"
max_wait_minutes = 5
[[processes]]
match = "name"
executable = "missing.exe"
"#,
        );
        *crate::runtime::lock(&RULES) = vec![rule.clone()];
        let now = || LocalNow {
            date: "2026-09-13".into(),
            minutes: 720,
            weekday: 0,
        };
        let snapshot = || {
            Some(Snapshot {
                names: BTreeSet::new(),
                display: BTreeMap::new(),
                pids_by_name: vec![],
            })
        };
        let instant = std::time::Instant::now();
        tick_with_snapshot(false, snapshot(), now(), instant, instant).unwrap();
        assert!(crate::runtime::lock(&PENDING_ACTION).is_none());
        assert!(!ACTION_BUSY.load(Ordering::SeqCst));
        assert_eq!(crate::runtime::lock(&WAITING_EVENTS).len(), 1);
        assert!(
            crate::runtime::lock(&RUNTIME_STATE)
                .last_occurrences
                .is_empty()
        );
        tick_with_snapshot(
            false,
            snapshot(),
            now(),
            instant + Duration::from_secs(60),
            instant,
        )
        .unwrap();
        assert_eq!(
            crate::runtime::lock(&WAITING_EVENTS)["condition-test"].deadline,
            instant + Duration::from_secs(300)
        );
        // A failed scan cannot postpone an elapsed waiting deadline.
        assert!(
            tick_with_snapshot(
                false,
                None,
                now(),
                instant + Duration::from_secs(300),
                instant
            )
            .is_err()
        );
        assert!(crate::runtime::lock(&WAITING_EVENTS).is_empty());
        assert!(crate::runtime::lock(&PENDING_ACTION).is_none());
        assert_eq!(
            crate::runtime::lock(&RUNTIME_STATE).last_occurrences["condition-test"],
            "2026-09-13T12:00"
        );

        // Failed delivery releases both resources. A subsequent action can
        // reserve the slot; a busy action never overwrites its payload.
        dispatch_event(&rule, None, || false);
        assert!(!ACTION_BUSY.load(Ordering::SeqCst));
        assert!(crate::runtime::lock(&PENDING_ACTION).is_none());
        dispatch_event(&rule, None, || true);
        assert!(ACTION_BUSY.load(Ordering::SeqCst));
        let pending = crate::runtime::lock(&PENDING_ACTION).clone().unwrap();
        assert!(pending.is_current());
        crate::runtime::lock(&RULES)[0].name = "changed".into();
        assert!(!pending.is_current());
        crate::runtime::lock(&RULES)[0] = rule.clone();
        crate::cfg_edit(|c| c.automation.enabled = false);
        assert!(!pending.is_current());
        crate::cfg_edit(|c| c.automation.enabled = true);
        let mut second = rule;
        second.id = "second".into();
        dispatch_event(&second, None, || panic!("busy dispatch must not notify"));
        assert_eq!(
            crate::runtime::lock(&PENDING_ACTION)
                .as_ref()
                .unwrap()
                .rule_id,
            "condition-test"
        );
        *crate::runtime::lock(&PENDING_ACTION) = None;
        ACTION_BUSY.store(false, Ordering::SeqCst);

        // Time-only work still evaluates while the process scanner is unknown.
        second.processes.clear();
        second.action = auto::ACTION_STAY_AWAKE.into();
        second.trigger = auto::TRIGGER_TIME_WINDOW.into();
        second.time = "00:00".into();
        second.end_time = "23:59".into();
        *crate::runtime::lock(&RULES) = vec![second.clone()];
        assert!(tick_with_snapshot(false, None, now(), instant, instant).is_err());
        assert!(overrides().stay_awake);
        second.action = auto::ACTION_LOCK.into();
        second.trigger = auto::TRIGGER_DAILY.into();
        second.time = "12:00".into();
        *crate::runtime::lock(&RULES) = vec![second];
        assert!(tick_with_snapshot(false, None, now(), instant, instant).is_err());
        assert!(
            crate::runtime::lock(&RUNTIME_STATE)
                .has_scheduled_occurrence("second", "2026-09-13T12:00")
        );
        assert!(!ACTION_BUSY.load(Ordering::SeqCst)); // Null recipient is a failed dispatch.
        crate::runtime::lock(&RULES).clear();
        *crate::runtime::lock(&PROCESS_TRACKER) = ProcessTracker::default();
        clear_overrides();
        crate::runtime::lock(&RUNTIME_STATE)
            .last_occurrences
            .clear();
        crate::runtime::lock(&SAVE_ERRORS).clear();
        *crate::runtime::lock(&crate::CONFIG_APP) = previous_config;
    }

    #[test]
    fn process_baselines_grace_and_rule_changes_use_known_observations() {
        let mut rule = test_rule(
            r#"
id = "edge"
name = "edge"
enabled = true
action = "lock"
trigger = "process_started"
[[processes]]
match = "name"
executable = "app.exe"
"#,
        );
        let mut tracker = ProcessTracker::default();
        let instant = std::time::Instant::now();
        let rules = |r: &auto::Rule| vec![r.clone()];
        let snapshot = |present: bool| Snapshot {
            names: if present {
                BTreeSet::from(["app.exe".into()])
            } else {
                BTreeSet::new()
            },
            display: BTreeMap::new(),
            pids_by_name: vec![],
        };
        let key = rule.processes[0].key();
        // A failed whole snapshot still yields observations — the last known
        // presence per target (absent before the first resolvable scan), so
        // one failed Toolhelp round cannot drop stay-awake overrides.
        let failed = tracker
            .observe(&rules(&rule), None, instant)
            .expect("failed snapshots fall back to last-known presence");
        assert!(!failed[&key]);
        let known = tracker
            .observe(&rules(&rule), Some(&snapshot(true)), instant)
            .unwrap();
        assert!(!tracker.edge(&rule, known[&key])); // First successful scan is only a baseline.
        // A failed snapshot after a confirmed observation holds it.
        let held = tracker
            .observe(&rules(&rule), None, instant + Duration::from_secs(1))
            .expect("failed snapshots fall back to last-known presence");
        assert!(held[&key]);
        let update = |tracker: &mut ProcessTracker, rule: &auto::Rule, present, seconds| {
            let known = tracker
                .observe(
                    &rules(rule),
                    Some(&snapshot(present)),
                    instant + Duration::from_secs(seconds),
                )
                .unwrap();
            (known[&key], tracker.edge(rule, known[&key]))
        };
        assert_eq!(update(&mut tracker, &rule, false, 60), (true, false));
        assert_eq!(update(&mut tracker, &rule, false, 64), (true, false));
        assert_eq!(update(&mut tracker, &rule, true, 64), (true, false));
        assert_eq!(update(&mut tracker, &rule, false, 70), (true, false));
        assert_eq!(update(&mut tracker, &rule, false, 75), (false, false));
        assert_eq!(update(&mut tracker, &rule, true, 76), (true, true));
        rule.trigger = auto::TRIGGER_PROCESS_EXITED.into();
        assert_eq!(update(&mut tracker, &rule, true, 77), (true, false));
        assert_eq!(update(&mut tracker, &rule, false, 90), (true, false));
        assert_eq!(update(&mut tracker, &rule, false, 95), (false, true));
        assert_eq!(update(&mut tracker, &rule, false, 96), (false, false));
        rule.enabled = false;
        tracker.observe(&rules(&rule), None, instant);
        assert!(tracker.edges.is_empty());
        rule.enabled = true;
        assert_eq!(update(&mut tracker, &rule, true, 100), (true, false));
    }

    #[test]
    fn path_condition_checks_every_same_name_instance() {
        let snapshot = Snapshot {
            names: BTreeSet::from(["app.exe".into()]),
            display: BTreeMap::new(),
            pids_by_name: vec![
                ("app.exe".into(), 1),
                ("app.exe".into(), 2),
                ("other.exe".into(), 3),
            ],
        };
        let target = auto::ProcessTarget {
            kind: auto::MATCH_PATH.into(),
            executable: "App.EXE".into(),
            path: "D:/chosen/app.exe".into(),
        };
        assert_eq!(
            snapshot.matches_path(&target, |pid| match pid {
                1 => Some("C:\\wrong\\app.exe".into()),
                2 => Some("D:\\CHOSEN\\APP.EXE".into()),
                _ => panic!("unrelated executable must not be queried"),
            }),
            Some(true)
        );
        assert_eq!(
            snapshot.matches_path(&target, |pid| {
                (pid == 2).then(|| "D:\\chosen\\app.exe".into())
            }),
            Some(true)
        );
        // Every same-name query failing is uncertainty, not confirmed
        // absence: the caller must hold its previous state.
        assert_eq!(snapshot.matches_path(&target, |_| None), None);
    }

    #[test]
    fn unresolvable_paths_hold_presence_instead_of_exiting() {
        let mut presence = Presence::default();
        let now = std::time::Instant::now();
        // An uncertain first observation seeds an absent baseline; the next
        // resolvable scan then reads as a present edge (the target became
        // observable, which is a legitimate process-start trigger).
        assert!(!presence.update(None, now));
        assert!(presence.update(Some(true), now));
        // Query failures are not evidence of absence: hold past the grace.
        assert!(presence.update(None, now + Duration::from_secs(60)));
        // Confirmed absence still exits through the normal grace window.
        assert!(presence.update(Some(false), now + Duration::from_secs(61)));
        assert!(!presence.update(Some(false), now + Duration::from_secs(70)));
    }

    #[test]
    fn overnight_window_uses_start_day_and_schedule_grace_is_exclusive() {
        let rule = test_rule(
            r#"
id = "night"
name = "night"
enabled = true
action = "stay_awake"
trigger = "time_window"
time = "23:00"
end_time = "02:00"
days = ["sat"]
"#,
        );
        let at = |weekday, minutes| LocalNow {
            date: "2026-09-13".into(),
            weekday,
            minutes,
        };
        assert!(in_time_window(&rule, &at(6, 23 * 60)));
        assert!(in_time_window(&rule, &at(0, 60)));
        assert!(!in_time_window(&rule, &at(6, 60)));
        assert!(!in_time_window(&rule, &at(0, 120)));
        assert!(!in_time_window(&rule, &at(0, 23 * 60)));
        assert!(schedule_due(&at(0, 721), "12:00"));
        assert!(!schedule_due(&at(0, 722), "12:00"));
        let mut all_day = rule;
        all_day.end_time = all_day.time.clone();
        for minute in [0, 60, 23 * 60, 1439] {
            assert!(in_time_window(&all_day, &at(6, minute)));
            assert!(!in_time_window(&all_day, &at(0, minute)));
        }
    }

    #[test]
    fn malformed_times_never_due_and_never_match_a_window() {
        let rule = test_rule(
            r#"
id = "broken"
name = "broken"
enabled = true
action = "lock"
trigger = "time_window"
time = "ab:cd"
end_time = "99:99"
days = []
"#,
        );
        let at = |weekday: usize, minutes: i32| LocalNow {
            date: "2026-09-19".into(),
            minutes,
            weekday,
        };
        assert!(!schedule_due(&at(0, 0), "ab:cd"));
        assert!(!schedule_due(&at(0, 0), ""));
        for minute in [0, 1, 721, 1439] {
            assert!(!in_time_window(&rule, &at(6, minute)));
        }
    }

    #[test]
    fn incoming_events_wait_for_a_fresh_observation_and_keep_their_deadline() {
        let _test = crate::runtime::lock(&crate::CONFIG_TEST_LOCK);
        let previous_config = crate::runtime::lock(&crate::CONFIG_APP).replace(
            std::sync::Arc::new(candykit_core::schema::AppConfig::default()),
        );
        crate::cfg_edit(|c| c.automation.enabled = true);
        let rule = test_rule(
            r#"
id = "fresh"
name = "fresh"
enabled = true
action = "lock"
warning_seconds = 30
trigger = "session_locked"
process_logic = "any"
blocked_policy = "wait"
max_wait_minutes = 5
[[processes]]
match = "name"
executable = "missing.exe"
"#,
        );
        *crate::runtime::lock(&RULES) = vec![rule.clone()];
        let now = || LocalNow {
            date: "2026-09-13".into(),
            minutes: 720,
            weekday: 0,
        };
        let snapshot = || {
            Some(Snapshot {
                names: BTreeSet::new(),
                display: BTreeMap::new(),
                pids_by_name: vec![],
            })
        };
        let instant = std::time::Instant::now();
        // The event arrives DURING the scan: the observation predates its
        // arrival, so the scan must requeue it for judgment by a snapshot
        // taken after the triggering moment, not by the stale one.
        crate::runtime::lock(&INCOMING_EVENTS.0).push(IncomingEvent {
            rule: rule.clone(),
            received_at: instant + Duration::from_secs(30),
        });
        tick_with_snapshot(false, snapshot(), now(), instant, instant).unwrap();
        assert_eq!(crate::runtime::lock(&INCOMING_EVENTS.0).len(), 1);
        assert!(crate::runtime::lock(&WAITING_EVENTS).is_empty());
        // The next scan observes after the arrival; the wait starts and its
        // deadline is anchored at the event's receipt, not at the scan.
        tick_with_snapshot(
            false,
            snapshot(),
            now(),
            instant + Duration::from_secs(60),
            instant + Duration::from_secs(60),
        )
        .unwrap();
        assert!(crate::runtime::lock(&INCOMING_EVENTS.0).is_empty());
        assert_eq!(
            crate::runtime::lock(&WAITING_EVENTS)["fresh"].deadline,
            instant + Duration::from_secs(330)
        );
        // A repeated event is dropped at the queue...
        on_session_event(true);
        assert!(crate::runtime::lock(&INCOMING_EVENTS.0).is_empty());
        // ...and even one that raced into the queue cannot restart the wait.
        crate::runtime::lock(&INCOMING_EVENTS.0).push(IncomingEvent {
            rule: rule.clone(),
            received_at: instant + Duration::from_secs(100),
        });
        tick_with_snapshot(
            false,
            snapshot(),
            now(),
            instant + Duration::from_secs(100),
            instant + Duration::from_secs(100),
        )
        .unwrap();
        assert_eq!(
            crate::runtime::lock(&WAITING_EVENTS)["fresh"].deadline,
            instant + Duration::from_secs(330)
        );
        assert!(crate::runtime::lock(&PENDING_ACTION).is_none());
        assert!(!ACTION_BUSY.load(Ordering::SeqCst));

        crate::runtime::lock(&RULES).clear();
        crate::runtime::lock(&WAITING_EVENTS).clear();
        crate::runtime::lock(&INCOMING_EVENTS.0).clear();
        *crate::runtime::lock(&PROCESS_TRACKER) = ProcessTracker::default();
        clear_overrides();
        *crate::runtime::lock(&crate::CONFIG_APP) = previous_config;
    }

    #[test]
    fn rule_edits_invalidate_pending_work_but_unchanged_rules_wait_on() {
        let _test = crate::runtime::lock(&crate::CONFIG_TEST_LOCK);
        let previous_config = crate::runtime::lock(&crate::CONFIG_APP).replace(
            std::sync::Arc::new(candykit_core::schema::AppConfig::default()),
        );
        crate::cfg_edit(|c| c.automation.enabled = true);
        let previous_app = crate::runtime::lock(&crate::CONFIG_APP).take();
        let previous_rules = std::mem::take(&mut *crate::runtime::lock(&RULES));
        let previous_waiting = std::mem::take(&mut *crate::runtime::lock(&WAITING_EVENTS));
        let previous_incoming = std::mem::take(&mut *crate::runtime::lock(&INCOMING_EVENTS.0));
        let previous_fired = std::mem::take(&mut *crate::runtime::lock(&BATTERY_FIRED));
        let previous_active = std::mem::take(&mut *crate::runtime::lock(&ACTIVE_RULES));
        let previous_issues = std::mem::take(&mut *crate::runtime::lock(&ISSUES));
        let previous_overrides = std::mem::take(&mut *crate::runtime::lock(&OVERRIDES));

        let parse_app =
            |text: &str| candykit_core::schema::migrate_v3::parse_v3_toml(text).unwrap();
        let first = parse_app(
            r#"
[[automation_rules]]
id = "keep"
name = "keep"
enabled = true
action = "lock"
warning_seconds = 30
trigger = "daily"
time = "12:00"
process_logic = "any"
blocked_policy = "wait"
max_wait_minutes = 5
[[automation_rules.processes]]
match = "name"
executable = "missing.exe"

[[automation_rules]]
id = "edit"
name = "edit"
enabled = true
action = "lock"
warning_seconds = 30
trigger = "session_locked"

[[automation_rules]]
id = "batt"
name = "batt"
enabled = true
action = "lock"
warning_seconds = 30
trigger = "battery_below"
battery_level = 40
"#,
        );
        let (norm, iss) = auto::prepare_rules(&first.automation.rules);
        let rules = auto::runtime_rules(norm, &iss);
        assert_eq!(rules.len(), 3);
        let find = |id: &str| rules.iter().find(|rule| rule.id == id).unwrap().clone();
        *crate::runtime::lock(&crate::CONFIG_APP) = Some(std::sync::Arc::new(first));
        *crate::runtime::lock(&RULES) = rules.clone();
        let deadline = std::time::Instant::now() + Duration::from_secs(120);
        crate::runtime::lock(&WAITING_EVENTS).insert(
            "keep".into(),
            WaitingEvent {
                rule: find("keep"),
                occurrence: None,
                deadline,
            },
        );
        crate::runtime::lock(&INCOMING_EVENTS.0).push(IncomingEvent {
            rule: find("edit"),
            received_at: std::time::Instant::now(),
        });
        crate::runtime::lock(&BATTERY_FIRED).insert("batt".into());
        reload_rules();
        assert_eq!(
            crate::runtime::lock(&WAITING_EVENTS)["keep"].deadline,
            deadline
        );
        assert_eq!(crate::runtime::lock(&INCOMING_EVENTS.0).len(), 1);
        assert!(crate::runtime::lock(&BATTERY_FIRED).contains("batt"));
        let second = parse_app(
            r#"
[[automation_rules]]
id = "keep"
name = "renamed"
enabled = true
action = "lock"
warning_seconds = 30
trigger = "daily"
time = "12:00"
process_logic = "any"
blocked_policy = "wait"
max_wait_minutes = 5
[[automation_rules.processes]]
match = "name"
executable = "missing.exe"

[[automation_rules]]
id = "batt"
name = "batt"
enabled = true
action = "lock"
warning_seconds = 30
trigger = "battery_below"
battery_level = 50
"#,
        );
        *crate::runtime::lock(&crate::CONFIG_APP) = Some(std::sync::Arc::new(second));
        reload_rules();
        assert!(crate::runtime::lock(&WAITING_EVENTS).is_empty());
        assert!(crate::runtime::lock(&INCOMING_EVENTS.0).is_empty());
        assert!(crate::runtime::lock(&BATTERY_FIRED).is_empty());

        *crate::runtime::lock(&crate::CONFIG_APP) = previous_config;
        *crate::runtime::lock(&crate::CONFIG_APP) = previous_app;
        *crate::runtime::lock(&RULES) = previous_rules;
        *crate::runtime::lock(&WAITING_EVENTS) = previous_waiting;
        *crate::runtime::lock(&INCOMING_EVENTS.0) = previous_incoming;
        *crate::runtime::lock(&BATTERY_FIRED) = previous_fired;
        *crate::runtime::lock(&ACTIVE_RULES) = previous_active;
        *crate::runtime::lock(&ISSUES) = previous_issues;
        *crate::runtime::lock(&OVERRIDES) = previous_overrides;
    }
}
