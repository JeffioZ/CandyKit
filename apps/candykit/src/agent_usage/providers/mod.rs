//! Modular AI provider fetchers with unified dispatch, retry backoff helpers,
//! and explicit `fetch_source` attribution on every snapshot.

pub(crate) mod antigravity;
mod claude;
mod codex;
mod copilot;
mod deepseek;
mod openrouter;

use std::path::Path;
use std::process::Command;

use candykit_core::agent_usage::{
    AgentProviderId, DEFAULT_RATE_LIMIT_BACKOFF_SECS, ProviderSnapshot,
};
use candykit_platform::net::{HttpResponse, Timeouts};
use candypack::Value;

pub(super) const MAX_RESP_BYTES: usize = 512 * 1024;

pub(super) fn http_timeouts() -> Timeouts {
    (5_000, 5_000, 5_000, 8_000)
}

pub(super) fn retry_after_secs(resp: &HttpResponse) -> i64 {
    resp.header("retry-after")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|&s| s > 0)
        .unwrap_or(DEFAULT_RATE_LIMIT_BACKOFF_SECS)
}

pub(super) fn json_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

pub(super) fn path_display(p: Option<&Path>) -> String {
    p.map(|x| x.display().to_string()).unwrap_or_default()
}

/// Runs `cmd` with a hard wall-clock timeout, draining stdout/stderr on helper
/// threads so full pipe buffers never deadlock the child process.
pub(super) fn run_command_with_timeout(
    cmd: &mut Command,
    timeout: std::time::Duration,
) -> Result<std::process::Output, String> {
    use std::io::Read;

    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut p) = out_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut p) = err_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });

    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(st) => break st,
            None if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(format!("agy usage timed out after {}s", timeout.as_secs()));
            }
            None => std::thread::sleep(std::time::Duration::from_millis(25)),
        }
    };
    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

pub(crate) fn fetch(
    id: AgentProviderId,
    prev: Option<ProviderSnapshot>,
    skip_remote: bool,
    now: i64,
) -> Option<ProviderSnapshot> {
    match id {
        AgentProviderId::Antigravity => Some(antigravity::fetch(prev, skip_remote, now)),
        AgentProviderId::ClaudeCode => Some(claude::fetch(prev, skip_remote, now)),
        AgentProviderId::CodexCli => Some(codex::fetch(prev, skip_remote, now)),
        AgentProviderId::GitHubCopilot => Some(copilot::fetch(prev, skip_remote, now)),
        AgentProviderId::OpenRouter => Some(openrouter::fetch(prev, skip_remote, now)),
        AgentProviderId::DeepSeek => Some(deepseek::fetch(prev, skip_remote, now)),
        AgentProviderId::GeminiCli => None,
    }
}

pub(crate) fn verify_api_key(
    id: AgentProviderId,
    key: &str,
    now: i64,
) -> Result<ProviderSnapshot, String> {
    match id {
        AgentProviderId::OpenRouter => openrouter::fetch_with_key(key, None, now),
        AgentProviderId::DeepSeek => deepseek::fetch_with_key(key, None, now),
        _ => Err("unsupported API key provider".to_string()),
    }
}
