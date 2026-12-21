//! Unified `EventBus` drain and generation-checked background task routing.

use crate::ui::pages::table::PAGES;
use crate::ui::state::{UiCmd, UiState};

/// Drains `AppRuntime::global().bus()`, routing task completions to their
/// owning page via [`PAGES`] (dropping stale generations) and returning folded
/// shell commands (`Toast`, `ThemeChanged`, `Refresh`).
pub(crate) fn drain_event_bus(state: &mut UiState) -> Vec<UiCmd> {
    let mut bus_cmds: Vec<UiCmd> = Vec::new();
    let tasks = crate::app::AppRuntime::global().tasks();
    for event in crate::app::AppRuntime::global().bus().drain() {
        match event {
            crate::app::AppEvent::Toast { kind, message } => {
                bus_cmds.push(UiCmd::Toast { kind, message });
            }
            crate::app::AppEvent::ThemeUpdated => {
                bus_cmds.push(UiCmd::ThemeChanged);
            }
            crate::app::AppEvent::UiRefresh => {
                if !matches!(bus_cmds.last(), Some(UiCmd::Refresh)) {
                    bus_cmds.push(UiCmd::Refresh);
                }
            }
            crate::app::AppEvent::HostsReloaded => {
                crate::ui::pages::hosts::reload_from_disk(state);
                if !matches!(bus_cmds.last(), Some(UiCmd::Refresh)) {
                    bus_cmds.push(UiCmd::Refresh);
                }
            }
            crate::app::AppEvent::TaskFinished {
                slot,
                generation,
                payload,
            } if generation == tasks.current_generation(&slot) => {
                let mut remaining = Some(payload);
                for spec in &PAGES {
                    let Some(handler) = spec.on_task else {
                        continue;
                    };
                    if let Some(p) = remaining.take() {
                        remaining = handler(state, slot.as_str(), p);
                        if remaining.is_none() {
                            break;
                        }
                    }
                }
            }
            // Stale task generation (superseded or cancelled): drop silently.
            crate::app::AppEvent::TaskFinished { .. } => {}
        }
    }
    bus_cmds
}
