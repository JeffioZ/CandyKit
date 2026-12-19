//! Pure date, weekday, time-window, and schedule evaluation helpers.

use super::*;

/// A schedule is "due" when now is within the 2-minute grace past the
/// scheduled minute. The occurrence key prevents refiring within the same
/// day. This window also applies after startup or resume; older times are skipped.
pub(super) fn schedule_due(now: &LocalNow, scheduled: &str) -> bool {
    let Some(sched) = auto::parse_hhmm(scheduled) else {
        return false;
    };
    let diff = now.minutes - sched;
    (0..2).contains(&diff)
}

pub(super) fn rule_once_date(rule: &auto::Rule) -> Option<String> {
    if rule.trigger == auto::TRIGGER_ONCE {
        Some(rule.date.clone())
    } else {
        None
    }
}

pub struct LocalNow {
    pub date: String,
    pub minutes: i32,
    pub weekday: usize, // 0 = Sunday
}

pub(super) fn local_now() -> Result<LocalNow, String> {
    unsafe {
        let st = windows::Win32::System::SystemInformation::GetLocalTime();
        Ok(LocalNow {
            date: format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay),
            minutes: st.wHour as i32 * 60 + st.wMinute as i32,
            weekday: st.wDayOfWeek as usize,
        })
    }
}

// Days-civil conversions (Howard Hinnant) for date + offset arithmetic.
pub(super) fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(super) fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y } as i32, m, d)
}

pub(super) fn weekday_of(days: i64) -> usize {
    // 1970-01-01 was a Thursday (weekday 4 with Sunday = 0).
    (days + 4).rem_euclid(7) as usize
}

/// Next upcoming wall-clock action across enabled rules (Go nextScheduled),
/// formatted "YYYY-MM-DD HH:MM". Only once/daily/weekly triggers schedule.
pub fn next_scheduled() -> Option<String> {
    let now = local_now().ok()?;
    let today_days = days_from_civil(
        now.date
            .get(..4)
            .and_then(|v| v.parse().ok())
            .unwrap_or(2000),
        now.date.get(5..7).and_then(|v| v.parse().ok()).unwrap_or(1),
        now.date
            .get(8..10)
            .and_then(|v| v.parse().ok())
            .unwrap_or(1),
    );
    let mut best: Option<(i64, i32)> = None; // (days, minutes)
    let rules = crate::runtime::lock(&RULES);
    for rule in rules.iter() {
        if !rule.enabled
            || !auto::is_event_action(&rule.action)
            || !matches!(
                rule.trigger.as_str(),
                auto::TRIGGER_ONCE | auto::TRIGGER_DAILY | auto::TRIGGER_WEEKLY
            )
        {
            continue;
        }
        let Some(minutes) = auto::parse_hhmm(&rule.time) else {
            continue;
        };
        let mut consider = |days: i64| {
            let better = match best {
                None => true,
                Some((bdays, bminutes)) => (days, minutes) < (bdays, bminutes),
            };
            if better {
                best = Some((days, minutes));
            }
        };
        if rule.trigger == auto::TRIGGER_ONCE {
            let Some(day_days) = (|| {
                let days = days_from_civil(
                    rule.date.get(..4)?.parse().ok()?,
                    rule.date.get(5..7)?.parse().ok()?,
                    rule.date.get(8..10)?.parse().ok()?,
                );
                Some(days)
            })() else {
                continue;
            };
            if day_days < today_days || (day_days == today_days && minutes <= now.minutes) {
                continue;
            }
            consider(day_days);
            continue;
        }
        for offset in 0..=7i64 {
            let day_days = today_days + offset;
            if offset == 0 && minutes <= now.minutes {
                continue;
            }
            if rule.trigger == auto::TRIGGER_WEEKLY {
                let key = auto::weekday_key(weekday_of(day_days));
                if !rule.days.iter().any(|d| d.eq_ignore_ascii_case(key)) {
                    continue;
                }
            }
            consider(day_days);
        }
    }
    let (days, minutes) = best?;
    let (dy, dm, dd) = civil_from_days(days);
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        dy,
        dm,
        dd,
        minutes / 60,
        minutes % 60
    ))
}

pub(super) fn day_matches(rule: &auto::Rule, now: &LocalNow) -> bool {
    match rule.trigger.as_str() {
        auto::TRIGGER_ONCE => now.date == rule.date,
        auto::TRIGGER_DAILY => true,
        auto::TRIGGER_WEEKLY => rule
            .days
            .iter()
            .any(|d| d.eq_ignore_ascii_case(auto::weekday_key(now.weekday))),
        _ => false,
    }
}

pub(super) fn in_time_window(rule: &auto::Rule, now: &LocalNow) -> bool {
    let (Some(start), Some(end)) = (
        auto::parse_hhmm(&rule.time),
        auto::parse_hhmm(&rule.end_time),
    ) else {
        return false;
    };
    let day_matches = |weekday| {
        rule.days.is_empty()
            || rule
                .days
                .iter()
                .any(|day| day == auto::weekday_key(weekday))
    };
    if start == end {
        day_matches(now.weekday)
    } else if start < end {
        day_matches(now.weekday) && now.minutes >= start && now.minutes < end
    } else {
        // The after-midnight segment belongs to the day the window started.
        (now.minutes >= start && day_matches(now.weekday))
            || (now.minutes < end && day_matches((now.weekday + 6) % 7))
    }
}

/// `Some(true)` when a same-name instance resolved to the expected path and
/// `Some(false)` when absence is confirmed (no same-name instances at all,
/// or every one resolved and none matched). `None` when at least one
/// same-name instance could not be queried: a failed query is not evidence
/// of absence, so the caller holds the last state.
pub(super) fn target_present(target: &auto::ProcessTarget, snapshot: &Snapshot) -> Option<bool> {
    match target.kind.as_str() {
        auto::MATCH_PATH => snapshot.matches_path(target, query_process_path),
        _ => Some(snapshot.names().contains(&target.executable.to_lowercase())),
    }
}

pub(super) fn evaluate_logic(rule: &auto::Rule, present: &BTreeMap<String, bool>) -> bool {
    let hits: Vec<bool> = rule
        .processes
        .iter()
        .map(|t| present.get(&t.key()) == Some(&true))
        .collect();
    match rule.process_logic.as_str() {
        auto::LOGIC_ALL => !hits.is_empty() && hits.iter().all(|h| *h),
        auto::LOGIC_NONE => hits.iter().all(|h| !*h),
        _ => hits.iter().any(|h| *h),
    }
}
