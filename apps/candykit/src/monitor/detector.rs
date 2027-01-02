//! Pure local version detection chain (zero external process spawning).
//!
//! Priority:
//! 1. `.exe` / `.dll` via `candykit_platform::file_version` (PE StringFileInfo / VS_FIXEDFILEINFO)
//! 2. Directory `plugin.json` (Antigravity / AGY plugins)
//! 3. Directory `package.json` (npm / Electron / CLI)
//! 4. Directory `.git/` (pure file parsing: HEAD, refs/heads, refs/tags, packed-refs, config)
//! 5. Other manifests (`manifest.json`, `Cargo.toml`, `pyproject.toml`)
//!
//! Also detects mis-selected `\.gemini\antigravity\plugin_data\<name>` paths and
//! provides one-click scanning of `\.gemini\config\plugins\*`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use candykit_core::repo_monitor::{
    SkillProtocol, SourceKind, TargetKind, VersionSource, is_valid_npm_package_name,
    parse_github_repo_slug,
};

#[derive(Debug, Clone, Default)]
pub struct DetectedLocalInfo {
    pub version: Option<String>,
    pub source: VersionSource,
    pub display_name: Option<String>,
    /// Preferred slug/package name for GitHub repository search (e.g. `name` over `displayName`).
    pub search_hint: Option<String>,
    pub github_slug: Option<(String, String)>,
    pub git_branch: Option<String>,
    pub git_commit: Option<String>,
    /// Optional local tree hash (`skillFolderHash`) when refreshing a tracked Skill item.
    pub skill_digest: Option<String>,
    /// Populated when the user accidentally picked `\.gemini\antigravity\plugin_data\<name>`
    /// and a matching installed plugin exists in `\.gemini\config\plugins\<name>`.
    pub plugin_data_correction: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct AiToolAddonCandidate {
    pub tool_name: &'static str,
    pub display_name: String,
    pub version: Option<String>,
    pub install_dir: PathBuf,
    pub github_slug: Option<(String, String)>,
    pub source_kind: SourceKind,
    pub skill_protocol: SkillProtocol,
    pub skill_name: Option<String>,
    pub skill_path: Option<String>,
    pub skill_source_url: Option<String>,
    pub skill_digest: Option<String>,
    pub skill_commit: Option<String>,
    pub suite_count: usize,
}

#[derive(Debug, Clone)]
pub struct NpmPackageCandidate {
    pub package_name: String,
    pub version: String,
    pub install_dir: PathBuf,
    pub manager: &'static str,
}

#[derive(Debug, Clone)]
pub struct SkillLockEntry {
    pub name: String,
    pub source: String,
    pub source_type: String,
    pub source_base_url: Option<String>,
    pub skill_path: Option<String>,
    pub skill_folder_hash: Option<String>,
    pub commit: Option<String>,
    pub well_known_digest: Option<String>,
}

#[derive(Debug, Clone)]
pub struct InstalledAppCandidate {
    pub display_name: String,
    pub version: Option<String>,
    pub exe_path: Option<String>,
    pub install_dir: Option<String>,
    pub github_slug: Option<(String, String)>,
}

/// Runs the local detection chain for a target path.
pub fn detect_local_target(kind: TargetKind, raw_path: &str) -> DetectedLocalInfo {
    let trimmed = raw_path.trim().trim_matches('"');
    if trimmed.is_empty() || kind == TargetKind::WatchOnly {
        return DetectedLocalInfo::default();
    }
    let path = Path::new(trimmed);
    let mut info = DetectedLocalInfo {
        plugin_data_correction: detect_plugin_data_correction(path),
        ..Default::default()
    };

    if !path.exists() {
        return info;
    }

    // Priority 1: EXE / DLL
    if path.is_file() {
        if let Some(fv) = candykit_platform::file_version::read_file_version(path) {
            if let Some(v) = fv.preferred_version() {
                info.version = Some(v.to_string());
                info.source = VersionSource::PeVersion;
            }
            if let Some(name) = fv.preferred_name() {
                info.display_name = Some(name.to_string());
            }
        }
        // Fallback for Go/Rust/NSIS binaries (e.g. winc.exe) that omit PE version resources
        // but record `DisplayVersion` in Windows Uninstall registry.
        if info.version.is_none()
            && let Some(parent) = path.parent()
            && let Some((reg_name, reg_ver)) = lookup_uninstall_version_for_dir(parent)
        {
            info.version = Some(reg_ver);
            info.source = VersionSource::PeVersion;
            if info.display_name.is_none() {
                info.display_name = reg_name;
            }
        }
        if info.display_name.is_none()
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            info.display_name = Some(stem.to_string());
        }
        return info;
    }

    // Directory targets
    if !path.is_dir() {
        return info;
    }

    // Priority 2: plugin.json (AGY plugins)
    let plugin_json = path.join("plugin.json");
    if plugin_json.is_file()
        && let Some(parsed) = parse_json_manifest(&plugin_json)
    {
        if let Some(v) = parsed.version {
            info.version = Some(v);
            info.source = VersionSource::PluginJson;
        }
        if info.display_name.is_none() {
            info.display_name = parsed.name;
        }
        if info.search_hint.is_none() {
            info.search_hint = parsed.search_hint;
        }
        if info.github_slug.is_none() {
            info.github_slug = parsed.github_slug;
        }
    }

    // Priority 3: package.json
    let package_json = path.join("package.json");
    if package_json.is_file()
        && let Some(parsed) = parse_json_manifest(&package_json)
    {
        if info.version.is_none()
            && let Some(v) = parsed.version
        {
            info.version = Some(v);
            info.source = VersionSource::PackageJson;
        }
        if info.display_name.is_none() {
            info.display_name = parsed.name;
        }
        if info.search_hint.is_none() {
            info.search_hint = parsed.search_hint;
        }
        if info.github_slug.is_none() {
            info.github_slug = parsed.github_slug;
        }
    }

    // Priority 4: .git directory (pure file parsing, no git.exe)
    if let Some(git) = parse_git_dir(path) {
        info.git_branch = git.branch;
        info.git_commit = git.commit.clone();
        if info.github_slug.is_none() {
            info.github_slug = git.origin_slug;
        }
        if info.version.is_none() {
            if let Some(tag) = git.head_tag {
                info.version = Some(tag);
                info.source = VersionSource::GitHead;
            } else if git.commit.is_some() {
                info.source = VersionSource::GitHead;
            }
        }
    }

    // Priority 5: Other common manifests
    if info.version.is_none() {
        let manifest_json = path.join("manifest.json");
        if manifest_json.is_file()
            && let Some(parsed) = parse_json_manifest(&manifest_json)
            && let Some(v) = parsed.version
        {
            info.version = Some(v);
            info.source = VersionSource::ManifestJson;
            if info.display_name.is_none() {
                info.display_name = parsed.name;
            }
            if info.github_slug.is_none() {
                info.github_slug = parsed.github_slug;
            }
        }
    }
    if info.version.is_none() {
        let cargo_toml = path.join("Cargo.toml");
        if cargo_toml.is_file()
            && let Some(parsed) = parse_toml_manifest(&cargo_toml, "package")
        {
            if let Some(v) = parsed.version {
                info.version = Some(v);
                info.source = VersionSource::CargoToml;
            }
            if info.display_name.is_none() {
                info.display_name = parsed.name;
            }
            if info.github_slug.is_none() {
                info.github_slug = parsed.github_slug;
            }
        }
    }
    if info.version.is_none() {
        let pyproject = path.join("pyproject.toml");
        if pyproject.is_file()
            && let Some(parsed) = parse_toml_manifest(&pyproject, "project")
        {
            if let Some(v) = parsed.version {
                info.version = Some(v);
                info.source = VersionSource::PyprojectToml;
            }
            if info.display_name.is_none() {
                info.display_name = parsed.name;
            }
            if info.github_slug.is_none() {
                info.github_slug = parsed.github_slug;
            }
        }
    }
    if info.version.is_none() {
        let skill_md = path.join("SKILL.md");
        if skill_md.is_file()
            && let Some(parsed) = parse_skill_md_frontmatter(&skill_md)
        {
            if let Some(v) = parsed.version {
                info.version = Some(v);
                info.source = VersionSource::ManifestJson;
            }
            if info.display_name.is_none() {
                info.display_name = parsed.name;
            }
            if info.github_slug.is_none() {
                info.github_slug = parsed.github_slug;
            }
        }
    }

    if info.version.is_none()
        && let Some((reg_name, reg_ver)) = lookup_uninstall_version_for_dir(path)
    {
        info.version = Some(reg_ver);
        info.source = VersionSource::ManifestJson;
        if info.display_name.is_none() {
            info.display_name = reg_name;
        }
    }

    if info.display_name.is_none()
        && let Some(folder) = path.file_name().and_then(|s| s.to_str())
    {
        info.display_name = Some(folder.to_string());
    }

    info
}

/// Detects if `path` points inside `\.gemini\antigravity\plugin_data\<name>`
/// and returns the corresponding `\.gemini\config\plugins\<name>` folder if
/// `plugin.json` exists there.
pub fn detect_plugin_data_correction(path: &Path) -> Option<PathBuf> {
    let raw = path.to_string_lossy();
    let normalized = raw.replace('/', "\\");
    let lower = normalized.to_ascii_lowercase();
    let marker = r"\.gemini\antigravity\plugin_data\";
    let idx = lower.find(marker)?;
    let prefix = &normalized[..idx];
    let after = &normalized[idx + marker.len()..];
    let plugin_name = after.split('\\').next()?.trim();
    if plugin_name.is_empty() {
        return None;
    }
    let candidate = PathBuf::from(prefix)
        .join(".gemini")
        .join("config")
        .join("plugins")
        .join(plugin_name);
    if candidate.join("plugin.json").is_file() || candidate.join("package.json").is_file() {
        Some(candidate)
    } else {
        None
    }
}

/// Loads `%USERPROFILE%\.agents\.skill-lock.json` (zero subprocess).
pub fn load_skill_lock() -> BTreeMap<String, SkillLockEntry> {
    let mut out = BTreeMap::new();
    let Some(profile) = std::env::var_os("USERPROFILE") else {
        return out;
    };
    let lock_path = PathBuf::from(profile)
        .join(".agents")
        .join(".skill-lock.json");
    let Ok(raw) = std::fs::read_to_string(&lock_path) else {
        return out;
    };
    let Ok(val) = candypack::json::from_str::<candypack::Value>(raw.trim_start_matches('\u{feff}'))
    else {
        return out;
    };
    let Some(skills_obj) = val
        .as_object()
        .and_then(|o| o.get("skills"))
        .and_then(|v| v.as_object())
    else {
        return out;
    };
    for (name, entry_val) in skills_obj {
        if !candykit_core::repo_monitor::is_valid_skill_name(name) {
            continue;
        }
        let Some(obj) = entry_val.as_object() else {
            continue;
        };
        let get_str = |k: &str| -> Option<String> {
            obj.get(k)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        };
        let Some(source_type) = get_str("sourceType") else {
            continue;
        };
        let source = get_str("source").unwrap_or_default();
        let source_base_url = get_str("sourceBaseUrl")
            .and_then(|u| candykit_core::repo_monitor::normalize_accel_node_url(&u));
        out.insert(
            name.clone(),
            SkillLockEntry {
                name: name.clone(),
                source,
                source_type,
                source_base_url,
                skill_path: get_str("skillPath"),
                skill_folder_hash: get_str("skillFolderHash"),
                commit: get_str("commit"),
                well_known_digest: get_str("wellKnownDigest"),
            },
        );
    }
    out
}

/// Reads optional `registry=` or `prefix=` from `%USERPROFILE%\.npmrc`.
fn read_npmrc_key(target_key: &str) -> Option<String> {
    let profile = std::env::var_os("USERPROFILE")?;
    let npmrc = PathBuf::from(profile).join(".npmrc");
    let raw = std::fs::read_to_string(npmrc).ok()?;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        if k.trim().eq_ignore_ascii_case(target_key) {
            let val = v.trim().trim_matches(|c| c == '"' || c == '\'');
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

/// Returns a custom HTTPS npm registry from `%USERPROFILE%\.npmrc` for `pkg`
/// (preferring `@scope:registry` for scoped packages, then global `registry`).
pub fn read_npmrc_registry_for(pkg: &str) -> Option<String> {
    if let Some((scope, _)) = pkg.split_once('/')
        && scope.starts_with('@')
    {
        let scoped_key = format!("{scope}:registry");
        if let Some(raw) = read_npmrc_key(&scoped_key)
            && let Some(norm) = candykit_core::repo_monitor::normalize_accel_node_url(&raw)
        {
            return Some(norm.trim_end_matches('/').to_string());
        }
    }
    let raw = read_npmrc_key("registry")?;
    let norm = candykit_core::repo_monitor::normalize_accel_node_url(&raw)?;
    Some(norm.trim_end_matches('/').to_string())
}

/// Scans global npm / pnpm `node_modules` directories (zero subprocess).
pub fn scan_npm_global_packages() -> Vec<NpmPackageCandidate> {
    let mut roots: Vec<(&'static str, PathBuf)> = Vec::new();
    if let Some(prefix) = read_npmrc_key("prefix") {
        let p = PathBuf::from(prefix);
        roots.push(("npm", p.join("node_modules")));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        roots.push((
            "npm",
            PathBuf::from(appdata).join("npm").join("node_modules"),
        ));
    }
    if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
        let pnpm_global = PathBuf::from(local_appdata).join("pnpm").join("global");
        if let Ok(entries) = std::fs::read_dir(&pnpm_global) {
            for e in entries.flatten() {
                let nm = e.path().join("node_modules");
                if nm.is_dir() {
                    roots.push(("pnpm", nm));
                }
            }
        }
    }
    if let Some(volta) = std::env::var_os("VOLTA_HOME") {
        let pkgs = PathBuf::from(volta)
            .join("tools")
            .join("image")
            .join("packages");
        if let Ok(entries) = std::fs::read_dir(&pkgs) {
            for e in entries.flatten() {
                let nm = e.path().join("node_modules");
                if nm.is_dir() {
                    roots.push(("npm", nm));
                }
            }
        }
    }

    let mut out = Vec::new();
    let mut seen_pkgs = std::collections::HashSet::new();
    let mut seen_roots = std::collections::HashSet::new();

    let mut try_pkg_dir = |manager: &'static str, dir: PathBuf| {
        let pj = dir.join("package.json");
        if !pj.is_file() {
            return;
        }
        let Ok(raw) = std::fs::read_to_string(&pj) else {
            return;
        };
        let Ok(val) =
            candypack::json::from_str::<candypack::Value>(raw.trim_start_matches('\u{feff}'))
        else {
            return;
        };
        let Some(obj) = val.as_object() else {
            return;
        };
        let Some(name) = obj
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| is_valid_npm_package_name(s))
        else {
            return;
        };
        if matches!(name, "npm" | "corepack") {
            return;
        }
        let Some(version) = obj
            .get("version")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        if !seen_pkgs.insert(name.to_ascii_lowercase()) {
            return;
        }
        out.push(NpmPackageCandidate {
            package_name: name.to_string(),
            version: version.to_string(),
            install_dir: dir,
            manager,
        });
    };

    for (manager, root) in roots {
        if !root.is_dir() {
            continue;
        }
        let root_key = std::fs::canonicalize(&root)
            .unwrap_or_else(|_| root.clone())
            .to_string_lossy()
            .to_ascii_lowercase();
        if !seen_roots.insert(root_key) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            if name.starts_with('@') {
                if let Ok(scoped) = std::fs::read_dir(&path) {
                    for sub in scoped.flatten() {
                        if sub.path().is_dir() {
                            try_pkg_dir(manager, sub.path());
                        }
                    }
                }
            } else {
                try_pkg_dir(manager, path);
            }
        }
    }

    out.sort_by(|a, b| {
        a.package_name
            .to_ascii_lowercase()
            .cmp(&b.package_name.to_ascii_lowercase())
    });
    out
}

/// Scans common local AI tool plugin & skill directories under `%USERPROFILE%`:
/// - `.agents\.skill-lock.json` (GitHub skills + aggregated Well-Known suites)
/// - Antigravity / Gemini (`.gemini\config\plugins`, `.gemini\config\skills`, `.gemini\skills`)
/// - Claude Code, OpenCode, Codex, Shared Agents Skills, Cursor
pub fn scan_ai_tool_addons() -> Vec<AiToolAddonCandidate> {
    let Some(profile) = std::env::var_os("USERPROFILE") else {
        return Vec::new();
    };
    let home = PathBuf::from(profile);
    let agents_skills_dir = home.join(".agents").join("skills");
    let lock = load_skill_lock();

    let mut results = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();
    let mut lock_skill_names = std::collections::HashSet::new();
    let mut well_known_groups: BTreeMap<String, Vec<SkillLockEntry>> = BTreeMap::new();

    for entry in lock.values() {
        lock_skill_names.insert(entry.name.to_ascii_lowercase());
        if entry.source_type.eq_ignore_ascii_case("github") {
            let Some(slug) = parse_github_repo_slug(&entry.source) else {
                continue;
            };
            let dir = agents_skills_dir.join(&entry.name);
            if !dir.is_dir() {
                continue;
            }
            let canon = std::fs::canonicalize(&dir)
                .unwrap_or_else(|_| dir.clone())
                .to_string_lossy()
                .to_ascii_lowercase();
            seen_paths.insert(canon);
            let detected = detect_local_target(TargetKind::Directory, &dir.to_string_lossy());
            let ver = detected.version.or_else(|| {
                entry
                    .skill_folder_hash
                    .as_deref()
                    .or(entry.commit.as_deref())
                    .map(|h| h.chars().take(7).collect())
            });
            results.push(AiToolAddonCandidate {
                tool_name: "Skill · GitHub",
                display_name: entry.name.clone(),
                version: ver,
                install_dir: dir,
                github_slug: Some(slug),
                source_kind: SourceKind::Skill,
                skill_protocol: SkillProtocol::GitHubPath,
                skill_name: Some(entry.name.clone()),
                skill_path: entry.skill_path.clone(),
                skill_source_url: None,
                skill_digest: entry.skill_folder_hash.clone(),
                skill_commit: entry.commit.clone(),
                suite_count: 0,
            });
        } else if entry.source_type.eq_ignore_ascii_case("well-known")
            && let Some(base) = &entry.source_base_url
        {
            let dir = agents_skills_dir.join(&entry.name);
            if dir.is_dir() {
                let canon = std::fs::canonicalize(&dir)
                    .unwrap_or_else(|_| dir.clone())
                    .to_string_lossy()
                    .to_ascii_lowercase();
                seen_paths.insert(canon);
            }
            well_known_groups
                .entry(base.trim_end_matches('/').to_string())
                .or_default()
                .push(entry.clone());
        }
    }

    for (base_url, group) in well_known_groups {
        let host = base_url
            .strip_prefix("https://")
            .or_else(|| base_url.strip_prefix("http://"))
            .unwrap_or(&base_url)
            .split('/')
            .next()
            .unwrap_or(&base_url)
            .to_string();
        let count = group.len();
        results.push(AiToolAddonCandidate {
            tool_name: "Well-Known",
            display_name: crate::t_args(
                candykit_core::i18n::MsgKey::MonitorSkillSuiteName,
                &[&host, &count.to_string()],
            ),
            version: Some(crate::t_args(
                candykit_core::i18n::MsgKey::MonitorSkillCount,
                &[&count.to_string()],
            )),
            install_dir: agents_skills_dir.clone(),
            github_slug: None,
            source_kind: SourceKind::Skill,
            skill_protocol: SkillProtocol::WellKnownSuite,
            skill_name: None,
            skill_path: None,
            skill_source_url: Some(base_url),
            skill_digest: None,
            skill_commit: None,
            suite_count: count,
        });
    }

    let roots: [(&'static str, PathBuf, bool); 14] = [
        (
            "Antigravity",
            home.join(".gemini").join("config").join("plugins"),
            false,
        ),
        (
            "Antigravity",
            home.join(".gemini").join("config").join("skills"),
            false,
        ),
        ("Antigravity", home.join(".gemini").join("skills"), false),
        ("Claude Code", home.join(".claude").join("plugins"), false),
        ("Claude Code", home.join(".claude").join("skills"), false),
        (
            "OpenCode",
            home.join(".config").join("opencode").join("plugins"),
            false,
        ),
        (
            "OpenCode",
            home.join(".config").join("opencode").join("skills"),
            false,
        ),
        ("OpenCode", home.join(".opencode").join("plugins"), false),
        ("OpenCode", home.join(".opencode").join("skills"), false),
        ("Codex", home.join(".codex").join("plugins"), false),
        ("Codex", home.join(".codex").join("skills"), false),
        ("Agents", home.join(".agents").join("skills"), false),
        ("Cursor", home.join(".cursor").join("extensions"), true),
        ("Cursor", home.join(".cursor").join("skills"), false),
    ];

    for (tool_name, root, require_github_slug) in roots {
        if !root.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let Some(folder_name) = dir
                .file_name()
                .and_then(|s| s.to_str())
                .map(ToString::to_string)
            else {
                continue;
            };
            if folder_name.starts_with('.') {
                continue;
            }
            let dir_key = std::fs::canonicalize(&dir)
                .unwrap_or_else(|_| dir.clone())
                .to_string_lossy()
                .to_ascii_lowercase();
            if !seen_paths.insert(dir_key) {
                continue;
            }
            // Avoid duplicating skills already indexed from `.agents/.skill-lock.json`
            if dir.join("SKILL.md").is_file()
                && lock_skill_names.contains(&folder_name.to_ascii_lowercase())
            {
                continue;
            }
            let has_manifest = dir.join("plugin.json").is_file()
                || dir.join("package.json").is_file()
                || dir.join("manifest.json").is_file()
                || dir.join("SKILL.md").is_file()
                || dir.join(".git").exists();
            if !has_manifest {
                continue;
            }
            let detected = detect_local_target(TargetKind::Directory, &dir.to_string_lossy());
            // Skip directories with no valid version or Git commit info.
            if detected.version.is_none() && detected.git_commit.is_none() {
                continue;
            }
            if require_github_slug && detected.github_slug.is_none() {
                continue;
            }
            let display_name = detected.display_name.unwrap_or_else(|| folder_name.clone());
            let version_display = detected.version.or_else(|| {
                detected
                    .git_commit
                    .as_deref()
                    .map(|sha| sha.chars().take(7).collect())
            });
            results.push(AiToolAddonCandidate {
                tool_name,
                display_name,
                version: version_display,
                install_dir: dir,
                github_slug: detected.github_slug,
                source_kind: SourceKind::GitHub,
                skill_protocol: SkillProtocol::GitHubPath,
                skill_name: None,
                skill_path: None,
                skill_source_url: None,
                skill_digest: None,
                skill_commit: None,
                suite_count: 0,
            });
        }
    }

    results.sort_by(|a, b| {
        let rank = |c: &AiToolAddonCandidate| match c.source_kind {
            SourceKind::Skill => 0u8,
            _ => 1u8,
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.tool_name.cmp(b.tool_name))
            .then_with(|| {
                a.display_name
                    .to_ascii_lowercase()
                    .cmp(&b.display_name.to_ascii_lowercase())
            })
    });
    results
}

/// Scans Windows Uninstall registry hives (HKLM 64-bit, HKLM WOW6432, HKCU) for
/// user-installed programs. Programs with a `github.com` link in `URLInfoAbout` /
/// `HelpLink` / `URLUpdateInfo` are marked as matched for one-click batch import;
/// other regular programs (excluding system components and runtimes) are also listed
/// so users can click "Use" to auto-locate their EXE without digging through folders.
pub fn scan_installed_github_apps() -> Vec<InstalledAppCandidate> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
        REG_SAM_FLAGS, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::{PCWSTR, PWSTR};

    const UNINSTALL_PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

    let hives: [(HKEY, REG_SAM_FLAGS); 3] = [
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_32KEY),
        (HKEY_CURRENT_USER, KEY_READ),
    ];

    let read_sz = |hkey: HKEY, name: &str| -> Option<String> {
        candykit_platform::reg::read_sz_open(hkey, Some(name))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };

    let read_dword = |hkey: HKEY, name: &str| -> Option<u32> {
        let w_name = candykit_platform::wide(name);
        let mut val = 0u32;
        let mut bytes = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(w_name.as_ptr()),
                None,
                None,
                Some((&mut val as *mut u32).cast()),
                Some(&mut bytes),
            )
        };
        if status.is_ok() && bytes == 4 {
            Some(val)
        } else {
            None
        }
    };

    let mut out = Vec::new();
    let mut seen_keys = std::collections::HashSet::new();
    let w_root = candykit_platform::wide(UNINSTALL_PATH);

    for (root_hive, flags) in hives {
        let mut parent = HKEY::default();
        if unsafe {
            RegOpenKeyExW(
                root_hive,
                PCWSTR(w_root.as_ptr()),
                Some(0),
                flags,
                &mut parent,
            )
        }
        .is_err()
        {
            continue;
        }

        let mut idx = 0u32;
        let mut sub_buf = [0u16; 260];
        loop {
            let mut sub_len = sub_buf.len() as u32;
            let res = unsafe {
                RegEnumKeyExW(
                    parent,
                    idx,
                    Some(PWSTR(sub_buf.as_mut_ptr())),
                    &mut sub_len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            idx += 1;
            if res.is_err() {
                break;
            }
            let sub_name = String::from_utf16_lossy(&sub_buf[..sub_len as usize]);
            let w_sub = candykit_platform::wide(&sub_name);
            let mut sub_key = HKEY::default();
            if unsafe {
                RegOpenKeyExW(parent, PCWSTR(w_sub.as_ptr()), Some(0), flags, &mut sub_key)
            }
            .is_err()
            {
                continue;
            }

            let is_sys = read_dword(sub_key, "SystemComponent") == Some(1)
                || read_sz(sub_key, "ParentKeyName").is_some();

            if !is_sys
                && let Some(display_name) = read_sz(sub_key, "DisplayName")
                && !is_noise_installed_app(&display_name)
            {
                let gh_slug = read_sz(sub_key, "URLInfoAbout")
                    .and_then(|u| parse_github_repo_slug(&u))
                    .or_else(|| {
                        read_sz(sub_key, "HelpLink").and_then(|u| parse_github_repo_slug(&u))
                    })
                    .or_else(|| {
                        read_sz(sub_key, "URLUpdateInfo").and_then(|u| parse_github_repo_slug(&u))
                    });

                let reg_version = read_sz(sub_key, "DisplayVersion");
                let install_dir = read_sz(sub_key, "InstallLocation")
                    .map(|s| s.trim_matches('"').to_string())
                    .filter(|s| Path::new(s).is_dir());
                let display_icon = read_sz(sub_key, "DisplayIcon");
                let exe_path = resolve_installed_app_exe(
                    display_icon.as_deref(),
                    install_dir.as_deref(),
                    &display_name,
                );

                if gh_slug.is_some() || exe_path.is_some() || install_dir.is_some() {
                    let dedup_key = if let Some((o, r)) = &gh_slug {
                        format!("gh:{}/{}", o.to_ascii_lowercase(), r.to_ascii_lowercase())
                    } else {
                        format!("name:{}", display_name.to_ascii_lowercase())
                    };
                    if seen_keys.insert(dedup_key) {
                        let version = exe_path
                            .as_deref()
                            .and_then(|p| {
                                candykit_platform::file_version::read_file_version(Path::new(p))
                            })
                            .and_then(|fv| fv.preferred_version().map(ToString::to_string))
                            .or(reg_version);

                        out.push(InstalledAppCandidate {
                            display_name,
                            version,
                            exe_path,
                            install_dir,
                            github_slug: gh_slug,
                        });
                    }
                }
            }

            unsafe {
                let _ = RegCloseKey(sub_key);
            }
        }

        unsafe {
            let _ = RegCloseKey(parent);
        }
    }

    out.sort_by(|a, b| {
        b.github_slug
            .is_some()
            .cmp(&a.github_slug.is_some())
            .then_with(|| {
                a.display_name
                    .to_ascii_lowercase()
                    .cmp(&b.display_name.to_ascii_lowercase())
            })
    });
    out
}

fn is_noise_installed_app(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low.starts_with("microsoft visual c++")
        || low.starts_with("microsoft .net ")
        || low.starts_with("microsoft windows desktop runtime")
        || low.starts_with("windows sdk")
        || low.starts_with("windows software development kit")
        || low.starts_with("update for ")
        || low.starts_with("security update for ")
        || low.starts_with("hotfix for ")
        || low.contains("redistributable")
        || low.contains("webview2 runtime")
}

/// Resolves the main `.exe` for an installed program from `DisplayIcon` (including
/// `.ico` sibling lookup such as `winc.ico` -> `winc.exe`) or `InstallLocation`.
fn resolve_installed_app_exe(
    display_icon: Option<&str>,
    install_dir: Option<&str>,
    display_name: &str,
) -> Option<String> {
    if let Some(raw) = display_icon
        && let Some(p) = clean_icon_spec_path(raw)
    {
        if p.is_file()
            && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            && !is_uninstaller_exe(&p)
        {
            return Some(p.to_string_lossy().to_string());
        }
        if let Some(parent) = p.parent()
            && parent.is_dir()
        {
            let stem = p.file_stem().and_then(|s| s.to_str());
            if let Some(found) = find_main_exe_in_dir(parent, stem, display_name) {
                return Some(found);
            }
        }
    }
    if let Some(dir) = install_dir {
        let p = Path::new(dir);
        if p.is_dir() {
            let folder = p.file_name().and_then(|s| s.to_str());
            if let Some(found) = find_main_exe_in_dir(p, folder, display_name) {
                return Some(found);
            }
        }
    }
    None
}

fn clean_icon_spec_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    let path_part = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else {
        trimmed.split(',').next().unwrap_or(trimmed)
    }
    .trim();
    if path_part.is_empty() {
        None
    } else {
        Some(PathBuf::from(path_part))
    }
}

fn is_uninstaller_exe(path: &Path) -> bool {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    stem.starts_with("unins")
        || stem.contains("uninstall")
        || stem.contains("updater")
        || stem == "update"
        || stem == "crashreporter"
}

fn find_main_exe_in_dir(dir: &Path, hint_stem: Option<&str>, display_name: &str) -> Option<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return None;
    };
    let mut exes: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                && !is_uninstaller_exe(p)
        })
        .collect();
    if exes.is_empty() {
        return None;
    }
    let dn_compact: String = display_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    if let Some(stem) = hint_stem
        && let Some(hit) = exes.iter().find(|p| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case(stem))
        })
    {
        return Some(hit.to_string_lossy().to_string());
    }
    if !dn_compact.is_empty()
        && let Some(hit) = exes.iter().find(|p| {
            let s: String = p
                .file_stem()
                .and_then(|x| x.to_str())
                .unwrap_or("")
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase();
            !s.is_empty() && (s == dn_compact || dn_compact.starts_with(&s))
        })
    {
        return Some(hit.to_string_lossy().to_string());
    }
    exes.sort();
    exes.first().map(|p| p.to_string_lossy().to_string())
}

/// Looks up `DisplayVersion` (and `DisplayName`) from Windows Uninstall registry
/// for an installation directory when the target EXE lacks embedded PE version info.
fn lookup_uninstall_version_for_dir(target_dir: &Path) -> Option<(Option<String>, String)> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
        REG_SAM_FLAGS, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::{PCWSTR, PWSTR};

    let target_norm = target_dir
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase();
    if target_norm.is_empty() {
        return None;
    }

    const UNINSTALL_PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    let hives: [(HKEY, REG_SAM_FLAGS); 3] = [
        (HKEY_CURRENT_USER, KEY_READ),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_32KEY),
    ];

    let read_sz = |hkey: HKEY, name: &str| -> Option<String> {
        let w_name = candykit_platform::wide(name);
        let mut buf = vec![0u16; 512];
        let mut bytes = (buf.len() * 2) as u32;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(w_name.as_ptr()),
                None,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        if status.is_err() || bytes < 2 {
            return None;
        }
        let units = (bytes as usize / 2).min(buf.len());
        let nul = buf[..units].iter().position(|&c| c == 0).unwrap_or(units);
        let s = String::from_utf16_lossy(&buf[..nul]);
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    };

    let matches_dir = |candidate: &str| -> bool {
        let norm = candidate
            .trim()
            .trim_matches('"')
            .trim_end_matches(['\\', '/'])
            .to_ascii_lowercase();
        norm == target_norm
    };

    let w_root = candykit_platform::wide(UNINSTALL_PATH);
    for (root_hive, flags) in hives {
        let mut parent = HKEY::default();
        if unsafe {
            RegOpenKeyExW(
                root_hive,
                PCWSTR(w_root.as_ptr()),
                Some(0),
                flags,
                &mut parent,
            )
        }
        .is_err()
        {
            continue;
        }
        let mut idx = 0u32;
        let mut sub_buf = [0u16; 260];
        let mut found = None;
        loop {
            let mut sub_len = sub_buf.len() as u32;
            let res = unsafe {
                RegEnumKeyExW(
                    parent,
                    idx,
                    Some(PWSTR(sub_buf.as_mut_ptr())),
                    &mut sub_len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            idx += 1;
            if res.is_err() {
                break;
            }
            let sub_name = String::from_utf16_lossy(&sub_buf[..sub_len as usize]);
            let w_sub = candykit_platform::wide(&sub_name);
            let mut sub_key = HKEY::default();
            if unsafe {
                RegOpenKeyExW(parent, PCWSTR(w_sub.as_ptr()), Some(0), flags, &mut sub_key)
            }
            .is_err()
            {
                continue;
            }

            let dir_hit = read_sz(sub_key, "InstallLocation").is_some_and(|d| matches_dir(&d))
                || read_sz(sub_key, "DisplayIcon")
                    .and_then(|raw| clean_icon_spec_path(&raw))
                    .and_then(|p| p.parent().map(|d| d.to_string_lossy().to_string()))
                    .is_some_and(|d| matches_dir(&d))
                || read_sz(sub_key, "UninstallString")
                    .and_then(|raw| clean_icon_spec_path(&raw))
                    .and_then(|p| p.parent().map(|d| d.to_string_lossy().to_string()))
                    .is_some_and(|d| matches_dir(&d));

            if dir_hit && let Some(ver) = read_sz(sub_key, "DisplayVersion") {
                let name = read_sz(sub_key, "DisplayName");
                found = Some((name, ver));
            }
            unsafe {
                let _ = RegCloseKey(sub_key);
            }
            if found.is_some() {
                break;
            }
        }
        unsafe {
            let _ = RegCloseKey(parent);
        }
        if found.is_some() {
            return found;
        }
    }
    None
}

/// Parses optional YAML frontmatter (`--- ... ---`) from a `SKILL.md` file for
/// `name`, `version`, and `repository` / `homepage`.
fn parse_skill_md_frontmatter(path: &Path) -> Option<ParsedManifest> {
    let raw = std::fs::read_to_string(path).ok()?;
    let trimmed = raw.trim_start_matches('\u{feff}').trim_start();
    let rest = trimmed.strip_prefix("---")?;
    let rest = rest
        .strip_prefix("\r\n")
        .or_else(|| rest.strip_prefix('\n'))?;
    let end = rest.find("\n---")?;
    let header = &rest[..end];

    let mut name = None;
    let mut version = None;
    let mut github_slug = None;

    for line in header.lines() {
        let line = line.trim();
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().trim_matches(|c| c == '"' || c == '\'');
        if val.is_empty() {
            continue;
        }
        match key {
            "name" if name.is_none() => name = Some(val.to_string()),
            "version" if version.is_none() => version = Some(val.to_string()),
            "repository" | "homepage" | "source" | "url" if github_slug.is_none() => {
                github_slug = parse_github_repo_slug(val);
            }
            _ => {}
        }
    }

    if version.is_some() || name.is_some() || github_slug.is_some() {
        Some(ParsedManifest {
            search_hint: name.clone(),
            name,
            version,
            github_slug,
        })
    } else {
        None
    }
}

// ============================================================================
// Manifest & .git parsers
// ============================================================================

struct ParsedManifest {
    name: Option<String>,
    search_hint: Option<String>,
    version: Option<String>,
    github_slug: Option<(String, String)>,
}

fn parse_json_manifest(path: &Path) -> Option<ParsedManifest> {
    let raw = std::fs::read_to_string(path).ok()?;
    let val: candypack::Value =
        candypack::json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
    let obj = val.as_object()?;

    let raw_pkg_name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let name = obj
        .get("displayName")
        .or_else(|| obj.get("display_name"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| raw_pkg_name.clone());

    let author_str = obj
        .get("author")
        .and_then(|v| match v {
            candypack::Value::Str(s) => Some(s.as_str()),
            candypack::Value::Table(m) => m.get("name").and_then(|n| n.as_str()),
            _ => None,
        })
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let search_hint = match (author_str, raw_pkg_name.as_deref()) {
        (Some(a), Some(p))
            if !a.contains(' ')
                && !p.contains(' ')
                && a.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') =>
        {
            Some(format!("{a}/{p}"))
        }
        (_, Some(p)) => Some(p.to_string()),
        _ => name.clone(),
    };

    let version = obj
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let mut github_slug = None;
    if let Some(repo_val) = obj.get("repository") {
        let url_str = match repo_val {
            candypack::Value::Str(s) => Some(s.as_str()),
            candypack::Value::Table(map) => map.get("url").and_then(|u| u.as_str()),
            _ => None,
        };
        if let Some(u) = url_str {
            github_slug = parse_github_repo_slug(u);
        }
    }
    if github_slug.is_none()
        && let Some(hp) = obj.get("homepage").and_then(|v| v.as_str())
    {
        github_slug = parse_github_repo_slug(hp);
    }
    if github_slug.is_none()
        && let Some(bugs) = obj.get("bugs")
    {
        let u = match bugs {
            candypack::Value::Str(s) => Some(s.as_str()),
            candypack::Value::Table(m) => m.get("url").and_then(|v| v.as_str()),
            _ => None,
        };
        if let Some(u) = u {
            github_slug = parse_github_repo_slug(u);
        }
    }

    Some(ParsedManifest {
        name,
        search_hint,
        version,
        github_slug,
    })
}

fn parse_toml_manifest(path: &Path, table_name: &str) -> Option<ParsedManifest> {
    let raw = std::fs::read_to_string(path).ok()?;
    let target_header = format!("[{table_name}]");
    let mut in_table = false;
    let mut name = None;
    let mut version = None;
    let mut github_slug = None;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_table = trimmed.eq_ignore_ascii_case(&target_header);
            continue;
        }
        if !in_table {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v
            .split('#')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches(|c| c == '"' || c == '\'');
        if val.is_empty() {
            continue;
        }
        match key {
            "name" if name.is_none() => name = Some(val.to_string()),
            "version" if version.is_none() => version = Some(val.to_string()),
            "repository" | "homepage" if github_slug.is_none() => {
                github_slug = parse_github_repo_slug(val);
            }
            _ => {}
        }
    }

    if name.is_some() || version.is_some() || github_slug.is_some() {
        Some(ParsedManifest {
            search_hint: name.clone(),
            name,
            version,
            github_slug,
        })
    } else {
        None
    }
}

struct ParsedGit {
    branch: Option<String>,
    commit: Option<String>,
    head_tag: Option<String>,
    origin_slug: Option<(String, String)>,
}

fn resolve_git_dir(repo_dir: &Path) -> Option<PathBuf> {
    let dot_git = repo_dir.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    // Support git worktrees / submodules where `.git` is a file containing `gitdir: <path>`
    if dot_git.is_file() {
        let text = std::fs::read_to_string(&dot_git).ok()?;
        let line = text.lines().next()?.trim();
        let target = line.strip_prefix("gitdir:")?.trim();
        let p = PathBuf::from(target);
        let resolved = if p.is_absolute() { p } else { repo_dir.join(p) };
        if resolved.is_dir() {
            return Some(resolved);
        }
    }
    None
}

fn parse_git_dir(repo_dir: &Path) -> Option<ParsedGit> {
    let git_dir = resolve_git_dir(repo_dir)?;
    let head_raw = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head_line = head_raw.lines().next()?.trim();

    let (branch, commit) = if let Some(ref_path) = head_line.strip_prefix("ref:") {
        let ref_path = ref_path.trim();
        let branch = ref_path
            .strip_prefix("refs/heads/")
            .map(ToString::to_string);
        let sha = resolve_git_ref(&git_dir, ref_path);
        (branch, sha)
    } else if head_line.len() >= 7 && head_line.bytes().all(|b| b.is_ascii_hexdigit()) {
        (None, Some(head_line.to_ascii_lowercase()))
    } else {
        (None, None)
    };

    let head_tag = commit
        .as_deref()
        .and_then(|sha| find_tag_for_commit(&git_dir, sha));

    let origin_slug = parse_git_origin_slug(&git_dir.join("config"));

    Some(ParsedGit {
        branch,
        commit,
        head_tag,
        origin_slug,
    })
}

fn resolve_git_ref(git_dir: &Path, ref_name: &str) -> Option<String> {
    let loose = git_dir.join(ref_name.replace('/', "\\"));
    if let Ok(content) = std::fs::read_to_string(&loose) {
        let sha = content.trim();
        if sha.len() >= 7 && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(sha.to_ascii_lowercase());
        }
    }
    // Check packed-refs
    if let Ok(packed) = std::fs::read_to_string(git_dir.join("packed-refs")) {
        for line in packed.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('^') {
                continue;
            }
            if let Some((sha, name)) = line.split_once(' ')
                && name.trim() == ref_name
            {
                return Some(sha.trim().to_ascii_lowercase());
            }
        }
    }
    None
}

fn find_tag_for_commit(git_dir: &Path, target_sha: &str) -> Option<String> {
    let tags_dir = git_dir.join("refs").join("tags");
    if let Ok(entries) = std::fs::read_dir(&tags_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file()
                && let Ok(content) = std::fs::read_to_string(&p)
                && content.trim().eq_ignore_ascii_case(target_sha)
                && let Some(name) = p.file_name().and_then(|s| s.to_str())
            {
                return Some(name.to_string());
            }
        }
    }
    if let Ok(packed) = std::fs::read_to_string(git_dir.join("packed-refs")) {
        let mut last_tag: Option<String> = None;
        for line in packed.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(peeled) = line.strip_prefix('^') {
                if peeled.trim().eq_ignore_ascii_case(target_sha)
                    && let Some(tag) = last_tag.take()
                {
                    return Some(tag);
                }
                continue;
            }
            if let Some((sha, name)) = line.split_once(' ') {
                if let Some(tag) = name.trim().strip_prefix("refs/tags/") {
                    if sha.trim().eq_ignore_ascii_case(target_sha) {
                        return Some(tag.to_string());
                    }
                    last_tag = Some(tag.to_string());
                } else {
                    last_tag = None;
                }
            }
        }
    }
    None
}

fn parse_git_origin_slug(config_path: &Path) -> Option<(String, String)> {
    let content = std::fs::read_to_string(config_path).ok()?;
    let mut in_origin = false;
    let mut fallback_slug = None;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let header = trimmed[1..trimmed.len() - 1].trim();
            in_origin = header.eq_ignore_ascii_case(r#"remote "origin""#);
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim().eq_ignore_ascii_case("url")
            && let Some(slug) = parse_github_repo_slug(v.trim())
        {
            if in_origin {
                return Some(slug);
            }
            if fallback_slug.is_none() {
                fallback_slug = Some(slug);
            }
        }
    }
    fallback_slug
}
