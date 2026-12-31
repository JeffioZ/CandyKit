//! Explorer context-menu rule model, validation, and pure helpers.
//!
//! Menu entries themselves live in the registry (static verbs owned by the
//! tray app); this module owns the `[[ctx_rules]]` document section and the
//! pure translations the registry sync consumes: pattern lists to
//! `AppliesTo` filters, scopes to verb roots, and copy-path formatting.

/// Registry verb names are prefixed so the sync engine can find and clean
/// every key it owns by prefix alone.
pub const VERB_PREFIX: &str = "CandyKit";

pub const MAX_CTX_RULES: usize = 32;
/// Registry key-name fragment cap for rule ids.
const MAX_ID_LEN: usize = 40;

pub const SCOPE_FILE: &str = "file";
pub const SCOPE_DIR: &str = "dir";
pub const SCOPE_FILE_DIR: &str = "file_dir";
pub const SCOPE_BACKGROUND: &str = "background";
pub const SCOPE_ALL: &str = "all";

/// Missing fields keep the historical one-invocation-per-item behavior.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, candypack::CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum SelectionMode {
    Single,
    #[default]
    Each,
    Together,
}

pub const QUOTE_AUTO: &str = "auto";
pub const QUOTE_ALWAYS: &str = "always";
pub const QUOTE_NONE: &str = "none";

pub const SEPARATOR_NEWLINE: &str = "newline";
pub const SEPARATOR_SPACE: &str = "space";

pub const COPY_FORMAT_FULL: &str = "full";
pub const COPY_FORMAT_NAME: &str = "name";
pub const COPY_FORMAT_DIR: &str = "dir";
/// File name without its extension ("report" for "report.pdf").
pub const COPY_FORMAT_STEM: &str = "stem";
/// Extension with the leading dot (".pdf").
pub const COPY_FORMAT_EXT: &str = "ext";
/// For .lnk selections: the resolved target path (falls back to the full
/// path for regular files — static verbs cannot hide items per type).
pub const COPY_FORMAT_TARGET: &str = "target";

/// One custom "open with" menu rule.
#[derive(Debug, Clone, PartialEq, candypack::CandyPack)]
#[pack(default)]
pub struct CtxRule {
    pub id: String,
    pub title: String,
    pub enabled: bool,
    pub scope: String,
    /// Extension patterns such as `*.exe`; empty = every item.
    pub patterns: Vec<String>,
    pub command: String,
    /// Argument template; `%1`/`%L`/`%V` substitute the selected path.
    pub args: String,
    /// Custom icon file; empty = derive from the target program.
    pub icon: String,
    pub hidden_console: bool,
    /// Separator row (only renders inside the rules submenu; top-level
    /// static verbs cannot draw separator lines).
    pub separator: bool,
    pub working_dir: String,
    pub selection_mode: SelectionMode,
}

impl CtxRule {
    pub fn to_json(&self) -> String {
        candypack::json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        candypack::json::from_str(text).map_err(|err| err.to_string())
    }
}

impl Default for CtxRule {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            enabled: true,
            scope: SCOPE_FILE.to_string(),
            patterns: Vec::new(),
            command: String::new(),
            args: String::new(),
            icon: String::new(),
            hidden_console: false,
            separator: false,
            working_dir: String::new(),
            selection_mode: SelectionMode::Each,
        }
    }
}

/// Why one configured rule cannot be registered as-is. `code` drives the
/// UI's localized line; `message` stays English for the log.
#[derive(Debug, Clone, PartialEq)]
pub struct CtxIssue {
    pub index: usize,
    pub code: IssueCode,
    pub message: String,
}

/// Stable classification so the manager can translate issues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueCode {
    TitleRequired,
    CommandRequired,
    PatternInvalid,
    ArgumentsInvalid,
    TooMany,
    /// A malformed [[ctx_rules]] entry (the message carries the decode error).
    Parse,
}

pub fn valid_scope(scope: &str) -> bool {
    matches!(
        scope,
        SCOPE_FILE | SCOPE_DIR | SCOPE_FILE_DIR | SCOPE_BACKGROUND | SCOPE_ALL
    )
}

/// HKCR roots (minus the `Software\Classes` prefix) a scope registers under.
pub fn scope_roots(scope: &str) -> &'static [&'static str] {
    match scope {
        SCOPE_DIR => &["Directory"],
        SCOPE_FILE_DIR => &["*", "Directory"],
        SCOPE_BACKGROUND => &["Directory\\Background"],
        SCOPE_ALL => &["*", "Directory", "Directory\\Background"],
        // Unknown scopes were sanitized to file-only before this point.
        _ => &["*"],
    }
}

/// Splits a user-typed pattern field ("*.exe; *.dll") into trimmed tokens.
pub fn patterns_from_text(text: &str) -> Vec<String> {
    text.split([';', ',', ' ', '\t'])
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

/// `*.exe`/`.exe`/`exe` → normalized extension `exe`; anything the property
/// system cannot express (other wildcards, path fragments) yields `None`.
fn extension_token(token: &str) -> Option<String> {
    let token = token.trim();
    if token.eq_ignore_ascii_case("*") || token.eq_ignore_ascii_case("*.*") {
        // "Everything" collapses the whole filter to "always visible".
        return Some(String::new());
    }
    let stripped = token
        .strip_prefix('*')
        .map(|rest| rest.strip_prefix('.').unwrap_or(rest))
        .or_else(|| token.strip_prefix('.'))
        .unwrap_or(token);
    if stripped.is_empty()
        || !stripped
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    Some(stripped.to_ascii_lowercase())
}

/// Translates pattern tokens into an `AppliesTo` AQS expression. `None`
/// means "show the verb unfiltered" for an empty list or `*`. Unsupported
/// tokens are rejected by validation and fail closed at invocation time.
pub fn applies_to_aqs(patterns: &[String]) -> Option<String> {
    let mut extensions: Vec<String> = Vec::new();
    for token in patterns {
        match extension_token(token) {
            Some(ext) if ext.is_empty() => return None,
            Some(ext) => {
                if !extensions.contains(&ext) {
                    extensions.push(ext);
                }
            }
            None => return None,
        }
    }
    if extensions.is_empty() {
        return None;
    }
    Some(
        extensions
            .iter()
            .map(|ext| format!("System.FileExtension:=\".{ext}\""))
            .collect::<Vec<_>>()
            .join(" OR "),
    )
}

/// Invoke-time check mirroring [`applies_to_aqs`]: does the selection match
/// the rule's extension patterns? Empty patterns match everything.
pub fn extension_matches(patterns: &[String], path: &std::path::Path) -> bool {
    if patterns.is_empty() {
        return true;
    }
    let actual = path
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    patterns.iter().any(|token| match extension_token(token) {
        Some(ext) => ext.is_empty() || ext == actual,
        None => false,
    })
}

/// Wraps one path per the copy-path quote policy.
fn quoted(path: &str, quote: &str) -> String {
    match quote {
        QUOTE_ALWAYS => format!("\"{path}\""),
        QUOTE_NONE => path.to_string(),
        // auto: quotes only where a shell would need them.
        _ => {
            if path.contains([' ', '\t']) {
                format!("\"{path}\"")
            } else {
                path.to_string()
            }
        }
    }
}

/// Joins aggregated multi-selection paths for one clipboard write.
pub fn format_paths(paths: &[String], quote: &str, separator: &str) -> String {
    let joiner = if separator == SEPARATOR_SPACE {
        " "
    } else {
        "\r\n"
    };
    paths
        .iter()
        .map(|path| quoted(path, quote))
        .collect::<Vec<_>>()
        .join(joiner)
}

/// Replaces `%1`/`%L`/`%V` in an argument template with the raw selected
/// path; the template supplies its own quoting (`"%1"`).
pub fn substitute_args(args: &str, path: &str) -> String {
    let mut output = String::new();
    let mut chars = args.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '%' && matches!(chars.peek(), Some('1' | 'L' | 'V')) {
            chars.next();
            output.push_str(path);
            // A quoted drive root must not escape its closing quote in
            // CommandLineToArgvW / the Microsoft CRT argument parser.
            if chars.peek() == Some(&'"') {
                output.extend(path.chars().rev().take_while(|c| *c == '\\'));
            }
        } else {
            output.push(ch);
        }
    }
    output
}

/// Expand a complete selection once, without interpreting tokens in paths.
/// `%*` must occupy a whole argument; optional surrounding quotes are accepted.
fn selection_args(args: &str, paths: &[String]) -> Option<String> {
    let first = paths.first()?;
    let mut all_cache: Option<String> = None;
    let mut output = String::with_capacity(args.len() + first.len());
    let mut rest = args;
    let mut boundary = true;
    let mut in_quotes = false;
    let mut slashes = 0;
    while !rest.is_empty() {
        let token_len = if rest.starts_with("\"%*\"") {
            4
        } else if rest.starts_with("%*") {
            2
        } else {
            0
        };
        if token_len > 0 {
            let tail = &rest[token_len..];
            if in_quotes || !boundary || tail.chars().next().is_some_and(|ch| !ch.is_whitespace()) {
                return None;
            }
            let all = all_cache.get_or_insert_with(|| {
                let mut joined = String::new();
                for (i, path) in paths.iter().enumerate() {
                    if i > 0 {
                        joined.push(' ');
                    }
                    joined.push('"');
                    let mut bs = 0usize;
                    for ch in path.chars() {
                        if ch == '\\' {
                            bs += 1;
                            continue;
                        }
                        joined.extend(std::iter::repeat_n(
                            '\\',
                            if ch == '"' { bs * 2 + 1 } else { bs },
                        ));
                        joined.push(ch);
                        bs = 0;
                    }
                    joined.extend(std::iter::repeat_n('\\', bs * 2));
                    joined.push('"');
                }
                joined
            });
            output.push_str(all);
            rest = tail;
            boundary = false;
            slashes = 0;
        } else if ["%1", "%L", "%V"]
            .iter()
            .any(|token| rest.starts_with(token))
        {
            output.push_str(first);
            rest = &rest[2..];
            if rest.starts_with('"') {
                output.extend(first.chars().rev().take_while(|ch| *ch == '\\'));
            }
            boundary = false;
            slashes = 0;
        } else {
            let ch = rest.chars().next()?;
            output.push(ch);
            rest = &rest[ch.len_utf8()..];
            if ch == '"' && slashes % 2 == 0 {
                in_quotes = !in_quotes;
            }
            slashes = if ch == '\\' { slashes + 1 } else { 0 };
            boundary = !in_quotes && ch.is_whitespace();
        }
    }
    Some(output)
}

/// Use the same selection contract for validation, preview and execution.
pub fn rule_selection_args(rule: &CtxRule, paths: &[String]) -> Option<String> {
    if rule.selection_mode == SelectionMode::Together
        && rule.scope != SCOPE_BACKGROUND
        && !rule.args.contains("%*")
    {
        return None;
    }
    selection_args(&rule.args, paths)
}

/// Slugs a rule id into a registry-key-safe ASCII fragment capped at `MAX_ID_LEN`.
fn slug(id: &str) -> String {
    let mut out = String::with_capacity(id.len().min(MAX_ID_LEN));
    let mut pending_dashes = 0usize;
    for c in id.chars() {
        let mapped = if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            c
        } else {
            '-'
        };
        if mapped == '-' {
            if !out.is_empty() {
                pending_dashes += 1;
            }
            continue;
        }
        if pending_dashes > 0 {
            let take = pending_dashes.min(MAX_ID_LEN.saturating_sub(out.len()));
            for _ in 0..take {
                out.push('-');
            }
            pending_dashes = 0;
        }
        if out.len() >= MAX_ID_LEN {
            break;
        }
        out.push(mapped);
    }
    out
}

/// Truncates `seed` so `format!("{seed}-{suffix}")` never exceeds `MAX_ID_LEN`.
fn suffixed_id(seed: &str, suffix: usize) -> String {
    let suffix_str = format!("-{suffix}");
    let max_seed = MAX_ID_LEN.saturating_sub(suffix_str.len());
    let truncated = if seed.len() > max_seed {
        seed[..max_seed].trim_end_matches('-')
    } else {
        seed
    };
    format!("{truncated}{suffix_str}")
}

/// Trims fields, repairs scopes and ids, and enforces the rule cap and
/// uniqueness. Returns the rules plus issues for entries missing a title or
/// command (the UI blocks saving those).
pub fn prepare_rules(rules: Vec<CtxRule>) -> (Vec<CtxRule>, Vec<CtxIssue>) {
    let mut issues = Vec::new();
    let mut prepared = Vec::with_capacity(rules.len());
    let reserved_ids: std::collections::HashSet<String> = rules
        .iter()
        .map(|r| slug(&r.id).to_ascii_lowercase())
        .filter(|id| !id.is_empty())
        .collect();
    let mut used_ids: std::collections::HashSet<String> =
        std::collections::HashSet::with_capacity(rules.len());
    for (index, mut rule) in rules.into_iter().enumerate() {
        rule.title = rule.title.trim().to_string();
        rule.command = rule.command.trim().to_string();
        rule.args = rule.args.trim().to_string();
        rule.icon = rule.icon.trim().to_string();
        rule.working_dir = rule.working_dir.trim().to_string();
        rule.patterns = patterns_from_text(&rule.patterns.join(";"));
        if !valid_scope(&rule.scope) {
            rule.scope = SCOPE_FILE.to_string();
        }
        let base = slug(&rule.id);
        let mut id = if base.is_empty() {
            format!("rule{}", index + 1)
        } else {
            base.clone()
        };
        let collides = |candidate: &str, used: &std::collections::HashSet<String>| {
            let low = candidate.to_ascii_lowercase();
            used.contains(&low) || reserved_ids.contains(&low)
        };
        let id_low = id.to_ascii_lowercase();
        if (base.is_empty() && (used_ids.contains(&id_low) || reserved_ids.contains(&id_low)))
            || (!base.is_empty() && used_ids.contains(&id_low))
        {
            let seed = if base.is_empty() {
                format!("rule{}", index + 1)
            } else {
                base.clone()
            };
            let mut suffix = 2usize;
            id = suffixed_id(&seed, suffix);
            while collides(&id, &used_ids) {
                suffix += 1;
                id = suffixed_id(&seed, suffix);
            }
        }
        used_ids.insert(id.to_ascii_lowercase());
        rule.id = id;
        if !rule.separator {
            if rule_selection_args(&rule, &[String::from("sample")]).is_none() {
                issues.push(CtxIssue {
                    index,
                    code: IssueCode::ArgumentsInvalid,
                    message: format!("ctx_rules[{index}]: batch arguments require a standalone %*"),
                });
            }
            if rule
                .patterns
                .iter()
                .any(|pattern| extension_token(pattern).is_none())
            {
                issues.push(CtxIssue {
                    index,
                    code: IssueCode::PatternInvalid,
                    message: format!("ctx_rules[{index}]: use simple extensions such as *.txt"),
                });
            }
            if rule.title.is_empty() {
                issues.push(CtxIssue {
                    index,
                    code: IssueCode::TitleRequired,
                    message: format!("ctx_rules[{index}]: title is required"),
                });
            }
            if rule.command.is_empty() {
                issues.push(CtxIssue {
                    index,
                    code: IssueCode::CommandRequired,
                    message: format!("ctx_rules[{index}]: command is required"),
                });
            }
        }
        prepared.push(rule);
    }
    if prepared.len() > MAX_CTX_RULES {
        let overflow = prepared.len() - MAX_CTX_RULES;
        issues.push(CtxIssue {
            index: MAX_CTX_RULES,
            code: IssueCode::TooMany,
            message: format!("ctx_rules: at most {MAX_CTX_RULES} rules ({overflow} extra)"),
        });
    }
    (prepared, issues)
}

// ---- Document layer ------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserted_paths_are_not_reparsed_and_quoted_roots_are_escaped() {
        assert_eq!(
            substitute_args("\"%L\"", r"C:\temp\%1.txt"),
            "\"C:\\temp\\%1.txt\""
        );
        assert_eq!(substitute_args("\"%1\"", "C:\\"), "\"C:\\\\\"");
        assert_eq!(substitute_args("%V", "C:\\"), "C:\\");
    }

    #[test]
    fn invalid_patterns_fail_closed_and_ids_match_registry_case_rules() {
        assert!(!extension_matches(
            &["*.tar.gz".into()],
            std::path::Path::new("x.exe")
        ));
        assert!(extension_matches(
            &["*.my_ext".into()],
            std::path::Path::new("x.my_ext")
        ));
        let rule = CtxRule {
            id: "Tool".into(),
            title: "Tool".into(),
            command: "tool.exe".into(),
            ..Default::default()
        };
        let second = CtxRule {
            id: "tool".into(),
            patterns: vec!["*.tar.gz".into()],
            ..rule.clone()
        };
        let (rules, issues) = prepare_rules(vec![rule, second]);
        assert!(!rules[0].id.eq_ignore_ascii_case(&rules[1].id));
        assert!(
            issues
                .iter()
                .any(|issue| issue.code == IssueCode::PatternInvalid)
        );
    }

    #[test]
    fn aqs_translates_extension_lists() {
        assert_eq!(
            applies_to_aqs(&["*.exe".into(), ".dll".into()]),
            Some("System.FileExtension:=\".exe\" OR System.FileExtension:=\".dll\"".into())
        );
        assert_eq!(applies_to_aqs(&[]), None);
        assert_eq!(applies_to_aqs(&["*".into()]), None);
        assert_eq!(applies_to_aqs(&["C:\\tools".into()]), None);
    }

    #[test]
    fn extension_matching_is_case_insensitive_and_dotted() {
        let patterns = vec!["*.exe".to_string(), "ocx".to_string()];
        assert!(extension_matches(
            &patterns,
            std::path::Path::new("C:\\A B\\t.EXE")
        ));
        assert!(extension_matches(&patterns, std::path::Path::new("x.ocx")));
        assert!(!extension_matches(&patterns, std::path::Path::new("x.dll")));
        assert!(!extension_matches(&patterns, std::path::Path::new("noext")));
        assert!(extension_matches(&[], std::path::Path::new("anything")));
    }

    #[test]
    fn quote_policies_and_separators() {
        assert_eq!(
            format_paths(
                &["C:\\a b\\c.txt".into(), "C:\\d.txt".into()],
                QUOTE_AUTO,
                SEPARATOR_NEWLINE
            ),
            "\"C:\\a b\\c.txt\"\r\nC:\\d.txt"
        );
        assert_eq!(
            format_paths(&["C:\\d.txt".into()], QUOTE_ALWAYS, SEPARATOR_SPACE),
            "\"C:\\d.txt\""
        );
        assert_eq!(
            format_paths(&["C:\\a b.txt".into()], QUOTE_NONE, SEPARATOR_NEWLINE),
            "C:\\a b.txt"
        );
    }

    #[test]
    fn args_substitution_covers_all_placeholders() {
        assert_eq!(substitute_args("\"%1\"", "C:\\x y.exe"), "\"C:\\x y.exe\"");
        assert_eq!(substitute_args("%L --tag", "C:\\z"), "C:\\z --tag");
        assert_eq!(substitute_args("%V", "D:\\dir"), "D:\\dir");
    }

    #[test]
    fn prepare_slugifies_ids_and_repairs_scopes() {
        let (rules, issues) = prepare_rules(vec![CtxRule {
            id: "我的 工具!".into(),
            title: "T".into(),
            scope: "weird".into(),
            command: "cmd.exe".into(),
            ..Default::default()
        }]);
        assert!(issues.is_empty());
        // Non-ASCII ids slug to nothing, so a stable fallback is generated.
        assert_eq!(rules[0].id, "rule1");
        assert_eq!(rules[0].scope, SCOPE_FILE);
    }

    #[test]
    fn prepare_flags_missing_title_and_command() {
        let (_, issues) = prepare_rules(vec![CtxRule {
            id: "a".into(),
            ..Default::default()
        }]);
        assert!(issues.iter().any(|issue| issue.message.contains("title")));
        assert!(issues.iter().any(|issue| issue.message.contains("command")));
    }
}
