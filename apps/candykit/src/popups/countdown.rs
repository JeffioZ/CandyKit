use super::*;
use candykit_core::i18n::MsgKey;

#[derive(Clone)]
struct Countdown {
    pending: automation::PendingAction,
    deadline: std::time::Instant,
    last_secs: u64,
}
static CURRENT: Mutex<Option<Countdown>> = Mutex::new(None);

pub fn is_action_active() -> bool {
    crate::runtime::lock(&CURRENT).is_some()
}

pub fn show_pending() {
    let Some(pending) = crate::runtime::lock(&PENDING_ACTION).take() else {
        return;
    };
    if !pending.is_current() {
        ACTION_BUSY.store(false, Ordering::SeqCst);
        return;
    }
    *crate::runtime::lock(&CURRENT) = Some(Countdown {
        pending: pending.clone(),
        deadline: std::time::Instant::now()
            + std::time::Duration::from_secs(pending.seconds as u64),
        last_secs: pending.seconds as u64,
    });
    ACTION_BUSY.store(true, Ordering::SeqCst);
    unsafe {
        let _ = SetTimer(
            Some(crate::hwnd(&crate::HIDDEN)),
            crate::ACTION_WARN_TIMER,
            1000,
            None,
        );
    }
    crate::ui::open_countdown(CountdownKind::Action);
    crate::log_line(&format!(
        "action countdown started: {} in {}s (rule {})",
        pending.action, pending.seconds, pending.rule_id
    ));
}

pub(crate) fn action_snapshot() -> Option<CountdownSnapshot> {
    let current = crate::runtime::lock(&CURRENT).clone()?;
    let action_key = current.pending.action.clone();
    let action_label = crate::menu_action_label(&action_key);
    let name = current
        .pending
        .rule
        .as_ref()
        .map_or_else(|| current.pending.rule_id.clone(), automation::display_name);
    let rem_ms = current
        .deadline
        .saturating_duration_since(std::time::Instant::now())
        .as_millis();
    let total_ms = (current.pending.seconds.max(1) as f64) * 1000.0;
    let secs = rem_ms.div_ceil(1000).clamp(1, u128::from(u32::MAX)) as u32;
    let progress = (rem_ms as f64 / total_ms).clamp(0.0, 1.0);
    Some(CountdownSnapshot {
        action: action_key,
        title: crate::t_args(MsgKey::CountdownTitle, &[&action_label]),
        subtitle: crate::t_args(MsgKey::CountdownActionSub, &[&name]),
        remaining_pill: crate::ui::countdown::format_remaining_pill(secs),
        progress,
        cancel_label: crate::t_pub(MsgKey::AutomationCancelOnce),
        snooze_label: Some(crate::t_pub(MsgKey::BtnSnooze5m)),
        execute_label: Some(crate::t_args(MsgKey::CountdownRunNamed, &[&action_label])),
    })
}

pub fn tick_action() {
    let current = crate::runtime::lock(&CURRENT).clone();
    let Some(current) = current else {
        return;
    };
    if !current.pending.is_current() {
        close_action(false);
        return;
    }
    let left = current
        .deadline
        .saturating_duration_since(std::time::Instant::now());
    let seconds = left.as_secs() + u64::from(left.subsec_nanos() != 0);
    if seconds == 0 && current.last_secs > 3 {
        restart(current);
    } else if seconds == 0 {
        execute_action_now();
    } else {
        let mut slot = crate::runtime::lock(&CURRENT);
        if let Some(active) = slot.as_mut()
            && active.deadline == current.deadline
        {
            active.last_secs = seconds;
        }
        drop(slot);
        crate::ui::notify_refresh();
    }
}

fn restart(current: Countdown) {
    let seconds = current.pending.seconds as u64;
    let mut slot = crate::runtime::lock(&CURRENT);
    let Some(active) = slot.as_mut() else {
        return;
    };
    active.deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
    active.last_secs = seconds;
    drop(slot);
    crate::ui::notify_refresh();
    crate::log_line("action countdown restarted after a time jump or resume");
}

pub fn restart_after_resume() {
    let current = crate::runtime::lock(&CURRENT).clone();
    if let Some(current) = current {
        restart(current);
    }
}

pub fn cancel_action() {
    close_action(true);
}

/// Extends an active action countdown by `extra_secs` (e.g. +5 minutes) so the
/// user can finish saving work without abandoning the scheduled action.
pub fn snooze_action(extra_secs: u64) {
    let mut slot = crate::runtime::lock(&CURRENT);
    let Some(current) = slot.as_mut() else {
        return;
    };
    let now = std::time::Instant::now();
    let remaining = current.deadline.saturating_duration_since(now).as_secs();
    let next_secs = remaining.saturating_add(extra_secs).clamp(extra_secs, 3600);
    current.deadline = now + std::time::Duration::from_secs(next_secs);
    current.last_secs = next_secs;
    current.pending.seconds = (next_secs as i32).max(current.pending.seconds);
    drop(slot);
    crate::ui::notify_refresh();
    crate::log_line(&format!("action countdown snoozed by {extra_secs}s"));
}

fn close_action(cancelled: bool) {
    let current = crate::runtime::lock(&CURRENT).take();
    if current.is_none() {
        return;
    }
    unsafe {
        let _ = KillTimer(Some(crate::hwnd(&crate::HIDDEN)), crate::ACTION_WARN_TIMER);
    }
    crate::ui::close_countdown(CountdownKind::Action);
    if cancelled {
        if let Some(current) = &current
            && current.pending.is_current()
            && current.pending.once_date.is_some()
        {
            automation::disable_rule_after_cancel(&current.pending.rule_id);
        }
        crate::log_line("action countdown cancelled");
    }
    ACTION_BUSY.store(false, Ordering::SeqCst);
}

pub fn execute_action_now() {
    let current = crate::runtime::lock(&CURRENT).clone();
    let Some(current) = current else {
        return;
    };
    let valid = current.pending.is_current();
    close_action(false);
    if valid {
        if current.pending.once_date.is_some() {
            automation::disable_rule_after_cancel(&current.pending.rule_id);
        }
        crate::log_line(&format!("action executing: {}", current.pending.action));
        crate::execute_system_action(&current.pending.action);
    }
}
