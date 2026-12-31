//! Regression tests for every latent bug fixed in `candykit-core`.

use std::collections::BTreeMap;

use candykit_core::{
    agent_usage::{
        AgentProviderId, AgentUsageStore, ProviderSnapshot, ProviderStatus, TokenUsageSummary,
        format_countdown, parse_deepseek_balance_json,
    },
    ctx_menu::{CtxRule, prepare_rules},
    hosts::{
        BLOCK_START, HostsGroupKind, HostsPreset, HostsPresetMeta, HostsRefreshInterval,
        HostsSourceKind, merge_presets, strip_managed_block,
    },
    key_hud::parse_hotkey_spec,
    repo_monitor::{
        MonitorStatus, RepoSnapshot, TargetKind, TrackedRepo, compute_status,
        normalize_accel_node_url, parse_github_repo_slug,
    },
    schema::load_config,
    version_compare,
};

#[test]
fn clean_installed_name_handles_multibyte_unicode_whitespace() {
    // Non-breaking space U+00A0 and ideographic space U+3000 must never panic.
    assert_eq!(
        version_compare::clean_installed_name("CandyKit\u{00A0}4.2.0", "CandyKit", None),
        "4.2.0"
    );
    assert_eq!(
        version_compare::clean_installed_name("CandyKit\u{3000}4.2.0", "CandyKit", None),
        "4.2.0"
    );
}

#[test]
fn identical_commit_hashes_and_case_insensitive_channels_are_comparable() {
    assert_eq!(
        version_compare::compare("26.12.4c51e23", "26.12.4C51E23"),
        Some(0)
    );
    assert_eq!(
        version_compare::compare("26.12.4c51e23", "26.12.4c51e23-rc.1"),
        Some(1)
    );
    assert_eq!(
        version_compare::compare("1.0.0-Canary", "1.0.0-canary"),
        Some(0)
    );
}

#[test]
fn strip_managed_block_preserves_trailing_lines_when_unclosed() {
    let raw = format!("127.0.0.1 localhost\n{BLOCK_START}\n1.2.3.4 important.internal\n");
    let stripped = strip_managed_block(&raw);
    assert!(stripped.contains("127.0.0.1 localhost"));
    assert!(stripped.contains("1.2.3.4 important.internal"));
}

#[test]
fn merge_presets_counts_and_indexes_active_duplicates_when_keep_enabled() {
    let mk = |id: &str, content: &str| HostsPreset {
        meta: HostsPresetMeta {
            id: id.to_string(),
            title: id.to_string(),
            enabled: true,
            group: HostsGroupKind::Addon,
            source: HostsSourceKind::Local,
            url: String::new(),
            refresh_interval: HostsRefreshInterval::Manual,
            domains: Vec::new(),
            updated_at_ms: None,
            last_error: None,
        },
        content: content.to_string(),
    };
    let presets = vec![
        mk("p1", "127.0.0.1 api.example.com"),
        mk("p2", "127.0.0.2 api.example.com"),
    ];
    let merged = merge_presets(&presets, false);
    assert_eq!(merged.duplicate_count, 1);
    assert_eq!(merged.total_mappings, 2);
    assert_eq!(merged.parsed_index.len(), 2);
}

#[test]
fn parse_github_repo_slug_handles_query_fragment_and_rejects_spoofed_hosts() {
    assert_eq!(
        parse_github_repo_slug("https://github.com/JeffioZ/CandyKit?tab=readme#top"),
        Some(("JeffioZ".into(), "CandyKit".into()))
    );
    assert_eq!(
        parse_github_repo_slug("https://github.com/JeffioZ/CandyKit.git?ref=main"),
        Some(("JeffioZ".into(), "CandyKit".into()))
    );
    assert_eq!(
        parse_github_repo_slug("https://notgithub.com/JeffioZ/CandyKit"),
        None
    );
}

#[test]
fn normalize_accel_node_url_rejects_private_ips_and_malformed_hosts() {
    assert!(normalize_accel_node_url("https://172.16.0.1/").is_none());
    assert!(normalize_accel_node_url("https://169.254.169.254/").is_none());
    assert!(normalize_accel_node_url("https://0.0.0.0/").is_none());
    assert!(normalize_accel_node_url("https://../").is_none());
    assert!(normalize_accel_node_url("https://.example.com/").is_none());
    assert_eq!(
        normalize_accel_node_url("https://gh-proxy.org"),
        Some("https://gh-proxy.org/".to_string())
    );
}

#[test]
fn compute_status_does_not_treat_empty_sha_as_up_to_date() {
    let repo = TrackedRepo {
        id: "r1".into(),
        owner: "o".into(),
        repo: "r".into(),
        target_kind: TargetKind::Directory,
        track_commits_fallback: true,
        detected_commit: Some(String::new()),
        ..TrackedRepo::default()
    };
    let snap = RepoSnapshot {
        last_sync_at: Some(1_700_000_000),
        last_commit_sha: Some("abcdef1234567".into()),
        ..RepoSnapshot::default()
    };
    assert_ne!(compute_status(&repo, Some(&snap)), MonitorStatus::UpToDate);
}

#[test]
fn agent_usage_nan_balance_overflow_and_multi_account_usd() {
    let nan_json = r#"{"balance_infos":[{"currency":"USD","total_balance":"NaN"}]}"#;
    let windows = parse_deepseek_balance_json(nan_json).unwrap();
    assert_eq!(windows[0].remain_pct, 0);

    // Extreme i64 values must never overflow.
    assert!(!format_countdown(i64::MAX, i64::MIN).is_empty());
    assert_eq!(format_countdown(i64::MIN, i64::MAX), "0m");

    let mut store = AgentUsageStore::default();
    let mk_snap = |acct: &str, tokens: u64, cost: f64| ProviderSnapshot {
        id: AgentProviderId::CodexCli,
        account: acct.into(),
        status: ProviderStatus::Ok,
        currency_usd: true,
        usage: Some(TokenUsageSummary {
            today_tokens: tokens,
            today_cost_usd: cost,
            week_tokens: tokens * 2,
            week_cost_usd: cost * 2.0,
            today_requests: None,
            week_requests: None,
        }),
        ..ProviderSnapshot::default()
    };
    store.upsert(mk_snap("a@x.com", 1000, 1.5));
    store.upsert(mk_snap("b@x.com", 2000, 2.5));
    let (tok, usd) = store.aggregate_usd_usage(&[AgentProviderId::CodexCli], false);
    assert_eq!(tok, 3000);
    assert!((usd - 4.0).abs() < 1e-9);
}

#[test]
fn v4_config_with_only_hosts_or_agent_usage_does_not_trigger_v3_migration() {
    let dir = std::env::temp_dir().join(format!("candykit-v4-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("hosts_only.toml");
    std::fs::write(&path, "[hosts]\nremove_duplicate = false\n").unwrap();
    let loaded = load_config(&path).unwrap();
    assert!(!loaded.migrated_from_v3);
    assert!(!loaded.config.hosts.remove_duplicate);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ctx_menu_prepare_rules_enforces_max_id_len_on_collision() {
    const MAX_LEN: usize = 40;
    let long_id = "a".repeat(MAX_LEN);
    let mk = || CtxRule {
        id: long_id.clone(),
        title: "Open".into(),
        command: "notepad.exe".into(),
        ..CtxRule::default()
    };
    let (rules, _) = prepare_rules(vec![mk(), mk(), mk()]);
    for r in &rules {
        assert!(
            r.id.len() <= MAX_LEN,
            "id '{}' exceeded MAX_ID_LEN {}",
            r.id,
            MAX_LEN
        );
    }
    assert_ne!(rules[0].id, rules[1].id);
    assert_ne!(rules[1].id, rules[2].id);
}

#[test]
fn key_hud_supports_f13_through_f24() {
    assert!(parse_hotkey_spec("Ctrl+F13").is_some());
    assert!(parse_hotkey_spec("Ctrl+Shift+F24").is_some());
    assert!(parse_hotkey_spec("Ctrl+F25").is_none());
}

#[test]
fn repo_monitor_group_and_sort_smoke_on_large_dataset() {
    let mut repos = Vec::new();
    let mut snapshots = BTreeMap::new();
    for i in 0..500 {
        let id = format!("repo-{i:04}");
        repos.push(TrackedRepo {
            id: id.clone(),
            owner: "owner".into(),
            repo: format!("project-{i:04}"),
            target_kind: TargetKind::Exe,
            detected_version: Some("1.0.0".into()),
            ..TrackedRepo::default()
        });
        snapshots.insert(
            id,
            RepoSnapshot {
                last_sync_at: Some(1_700_000_000),
                ..RepoSnapshot::default()
            },
        );
    }
    let indices: Vec<usize> = (0..repos.len()).collect();
    let groups =
        candykit_core::repo_monitor::group_and_sort(&repos, &snapshots, &indices, &|a, b| a.cmp(b));
    let total: usize = groups.iter().map(|(_, v)| v.len()).sum();
    assert_eq!(total, 500);
}
