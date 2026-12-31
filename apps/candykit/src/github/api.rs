//! GitHub REST v3 client built on `candykit_platform::net::http_get_with_headers`.
//!
//! Implements CandyTick's core safeguards:
//! - ETag conditional requests (`If-None-Match` -> HTTP 304 zero quota cost)
//! - Rate-limit header tracking (`x-ratelimit-*`)
//! - Automatic 401 token downgrade to anonymous access
//! - Anonymous low-quota protection (`remaining <= 5` skips Compare API)

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use candykit_core::repo_monitor::{CommitRecord, ReleaseAsset, ReleaseRecord};
use candykit_platform::net::{HttpResponse, NetError, Timeouts, http_get_with_headers};
use candypack::Value;

const API_BASE: &str = "https://api.github.com";
const API_TIMEOUTS: Timeouts = (8_000, 8_000, 10_000, 15_000);
const MAX_API_BYTES: usize = 2 * 1024 * 1024;
const RELEASES_PER_PAGE: usize = 15;
const COMMITS_PER_PAGE: usize = 10;

static TOKEN_REJECTED: AtomicBool = AtomicBool::new(false);
static RATE_LIMIT: Mutex<Option<RateLimitInfo>> = Mutex::new(None);

#[derive(Debug, Clone)]
pub struct RateLimitInfo {
    pub limit: u32,
    pub remaining: u32,
    pub authenticated: bool,
}

#[derive(Debug, Clone)]
pub enum GitHubError {
    RateLimited,
    NotFound,
    Network(String),
    Parse(String),
    Http(u16),
}

impl std::fmt::Display for GitHubError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RateLimited => f.write_str("GitHub API rate limit exceeded"),
            Self::NotFound => f.write_str("Repository or resource not found (404)"),
            Self::Network(detail) => write!(f, "Network error: {detail}"),
            Self::Parse(detail) => write!(f, "Parse error: {detail}"),
            Self::Http(code) => write!(f, "GitHub API HTTP {code}"),
        }
    }
}

pub fn is_token_rejected() -> bool {
    TOKEN_REJECTED.load(Ordering::Relaxed)
}

pub fn clear_token_rejected() {
    TOKEN_REJECTED.store(false, Ordering::Relaxed);
}

pub fn rate_limit_snapshot() -> Option<RateLimitInfo> {
    RATE_LIMIT.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

fn has_usable_token() -> bool {
    !TOKEN_REJECTED.load(Ordering::Relaxed) && super::load_token().is_some()
}

fn update_rate_limit(resp: &HttpResponse, authenticated: bool) {
    let limit = resp
        .header("x-ratelimit-limit")
        .and_then(|v| v.parse::<u32>().ok());
    let remaining = resp
        .header("x-ratelimit-remaining")
        .and_then(|v| v.parse::<u32>().ok());

    if let (Some(limit), Some(remaining)) = (limit, remaining) {
        let info = RateLimitInfo {
            limit,
            remaining,
            authenticated,
        };
        *RATE_LIMIT.lock().unwrap_or_else(|p| p.into_inner()) = Some(info);
    }
}

#[derive(Debug, Clone)]
pub enum TokenValidation {
    Valid { username: Option<String> },
    Invalid,
    Network(String),
}

/// Validates a candidate GitHub PAT against `/user` (never logged, never proxied).
/// On success, clears `TOKEN_REJECTED` and refreshes the global rate-limit snapshot.
pub fn verify_token(candidate: &str) -> TokenValidation {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return TokenValidation::Invalid;
    }
    let auth = format!("Bearer {trimmed}");
    let headers = [
        ("Accept", "application/vnd.github+json"),
        ("X-GitHub-Api-Version", "2022-11-28"),
        ("Authorization", auth.as_str()),
    ];
    let resp = match http_get_with_headers(
        &format!("{API_BASE}/user"),
        &headers,
        API_TIMEOUTS,
        256 * 1024,
    ) {
        Ok(r) => r,
        Err(e) => return TokenValidation::Network(e.to_string()),
    };
    if resp.status == 401 || resp.status == 403 {
        return TokenValidation::Invalid;
    }
    if resp.status != 200 {
        return TokenValidation::Network(format!("HTTP {}", resp.status));
    }
    clear_token_rejected();
    update_rate_limit(&resp, true);
    let username = candypack::json::from_slice::<Value>(&resp.body)
        .ok()
        .and_then(|v| {
            v.get("login")
                .and_then(Value::as_str)
                .map(ToString::to_string)
        });
    TokenValidation::Valid { username }
}

/// Public wrapper for raw authenticated GET against `api.github.com`
/// (reused by `selfupdate/discover.rs` so self-update shares the global PAT & 401 downgrade).
pub fn api_get_raw(url: &str, etag: Option<&str>) -> Result<HttpResponse, GitHubError> {
    api_get(url, etag)
}

/// Executes a GET request against `api.github.com` with optional PAT & ETag.
/// Automatically downgrades to anonymous on HTTP 401 and sets `TOKEN_REJECTED`.
fn api_get(url: &str, etag: Option<&str>) -> Result<HttpResponse, GitHubError> {
    let token = if TOKEN_REJECTED.load(Ordering::Relaxed) {
        None
    } else {
        super::load_token()
    };

    let run = |tok: Option<&str>| -> Result<HttpResponse, GitHubError> {
        let mut headers: Vec<(&str, String)> = vec![
            ("Accept", "application/vnd.github+json".to_string()),
            ("X-GitHub-Api-Version", "2022-11-28".to_string()),
        ];
        if let Some(et) = etag
            && !et.is_empty()
        {
            headers.push(("If-None-Match", et.to_string()));
        }
        if let Some(t) = tok {
            headers.push(("Authorization", format!("Bearer {t}")));
        }
        let header_refs: Vec<(&str, &str)> =
            headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        http_get_with_headers(url, &header_refs, API_TIMEOUTS, MAX_API_BYTES).map_err(|e| match e {
            NetError::Status(code) => GitHubError::Http(code),
            other => GitHubError::Network(other.to_string()),
        })
    };

    let resp = run(token.as_deref())?;
    if resp.status == 401 && token.is_some() {
        TOKEN_REJECTED.store(true, Ordering::Relaxed);
        let fallback = run(None)?;
        update_rate_limit(&fallback, false);
        return Ok(fallback);
    }
    update_rate_limit(&resp, token.is_some());
    Ok(resp)
}

fn check_status(resp: &HttpResponse) -> Result<(), GitHubError> {
    match resp.status {
        200..=299 | 304 => Ok(()),
        404 => Err(GitHubError::NotFound),
        403 => {
            let remaining_zero = resp
                .header("x-ratelimit-remaining")
                .is_some_and(|v| v.trim() == "0");
            if remaining_zero {
                Err(GitHubError::RateLimited)
            } else {
                Err(GitHubError::Http(403))
            }
        }
        429 => Err(GitHubError::RateLimited),
        code => Err(GitHubError::Http(code)),
    }
}

// ============================================================================
// Repo metadata
// ============================================================================

#[derive(Debug, Clone)]
pub struct RepoMeta {
    pub github_id: u64,
    pub owner: String,
    pub repo: String,
    pub stars: u64,
    pub archived: bool,
    pub description: Option<String>,
    pub default_branch: Option<String>,
    pub html_url: String,
}

pub enum RepoInfoResult {
    NotModified,
    Fetched {
        meta: RepoMeta,
        etag: Option<String>,
    },
}

pub fn fetch_repo_info(
    owner: &str,
    repo: &str,
    etag: Option<&str>,
) -> Result<RepoInfoResult, GitHubError> {
    let url = format!("{API_BASE}/repos/{owner}/{repo}");
    let resp = api_get(&url, etag)?;
    check_status(&resp)?;
    if resp.status == 304 {
        return Ok(RepoInfoResult::NotModified);
    }
    let val: Value =
        candypack::json::from_slice(&resp.body).map_err(|e| GitHubError::Parse(e.to_string()))?;
    let obj = val
        .as_object()
        .ok_or_else(|| GitHubError::Parse("expected repo JSON object".into()))?;
    let github_id = obj
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| GitHubError::Parse("missing repo id".into()))?;
    let resolved_owner = obj
        .get("owner")
        .and_then(|o| o.get("login"))
        .and_then(Value::as_str)
        .unwrap_or(owner)
        .to_string();
    let resolved_repo = obj
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(repo)
        .to_string();
    let next_etag = resp.header("etag");
    Ok(RepoInfoResult::Fetched {
        meta: RepoMeta {
            github_id,
            owner: resolved_owner,
            repo: resolved_repo,
            stars: obj
                .get("stargazers_count")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            archived: obj
                .get("archived")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            description: obj
                .get("description")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            default_branch: obj
                .get("default_branch")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            html_url: obj
                .get("html_url")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        },
        etag: next_etag,
    })
}

// ============================================================================
// Releases
// ============================================================================

pub enum ReleasesResult {
    NotModified,
    Page {
        releases: Vec<ReleaseRecord>,
        etag: Option<String>,
    },
}

pub fn fetch_releases(
    owner: &str,
    repo: &str,
    etag: Option<&str>,
) -> Result<ReleasesResult, GitHubError> {
    let url =
        format!("{API_BASE}/repos/{owner}/{repo}/releases?per_page={RELEASES_PER_PAGE}&page=1");
    let resp = api_get(&url, etag)?;
    if resp.status == 304 {
        return Ok(ReleasesResult::NotModified);
    }
    if resp.status == 404 {
        return Ok(ReleasesResult::Page {
            releases: Vec::new(),
            etag: resp.header("etag"),
        });
    }
    check_status(&resp)?;
    let val: Value =
        candypack::json::from_slice(&resp.body).map_err(|e| GitHubError::Parse(e.to_string()))?;
    let arr = val
        .as_array()
        .ok_or_else(|| GitHubError::Parse("expected releases JSON array".into()))?;
    let mut releases = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let draft = obj.get("draft").and_then(Value::as_bool).unwrap_or(false);
        let tag_name = obj
            .get("tag_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if draft || tag_name.trim().is_empty() {
            continue;
        }
        let assets = obj
            .get("assets")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|a| {
                        let ao = a.as_object()?;
                        Some(ReleaseAsset {
                            name: ao.get("name")?.as_str()?.to_string(),
                            download_url: ao.get("browser_download_url")?.as_str()?.to_string(),
                            size: ao.get("size").and_then(Value::as_u64).unwrap_or(0),
                            updated_at: ao
                                .get("updated_at")
                                .and_then(Value::as_str)
                                .map(ToString::to_string),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        releases.push(ReleaseRecord {
            tag_name,
            name: obj
                .get("name")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            published_at: obj
                .get("published_at")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            body: obj
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            prerelease: obj
                .get("prerelease")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            draft,
            html_url: obj
                .get("html_url")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            assets,
        });
    }
    Ok(ReleasesResult::Page {
        releases,
        etag: resp.header("etag"),
    })
}

// ============================================================================
// Commits
// ============================================================================

pub enum CommitsResult {
    NotModified,
    Page {
        commits: Vec<CommitRecord>,
        etag: Option<String>,
    },
}

pub fn fetch_commits(
    owner: &str,
    repo: &str,
    branch: Option<&str>,
    etag: Option<&str>,
) -> Result<CommitsResult, GitHubError> {
    let mut url =
        format!("{API_BASE}/repos/{owner}/{repo}/commits?per_page={COMMITS_PER_PAGE}&page=1");
    if let Some(b) = branch
        && !b.trim().is_empty()
    {
        url.push_str("&sha=");
        url.push_str(&percent_encode_query(b.trim()));
    }
    let resp = api_get(&url, etag)?;
    if resp.status == 304 {
        return Ok(CommitsResult::NotModified);
    }
    // 409 Conflict = empty Git repository on GitHub
    if resp.status == 409 || resp.status == 404 {
        return Ok(CommitsResult::Page {
            commits: Vec::new(),
            etag: resp.header("etag"),
        });
    }
    check_status(&resp)?;
    let val: Value =
        candypack::json::from_slice(&resp.body).map_err(|e| GitHubError::Parse(e.to_string()))?;
    let arr = val
        .as_array()
        .ok_or_else(|| GitHubError::Parse("expected commits JSON array".into()))?;
    let mut commits = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(sha) = obj.get("sha").and_then(Value::as_str) else {
            continue;
        };
        let commit_obj = obj.get("commit").and_then(Value::as_object);
        let message = commit_obj
            .and_then(|c| c.get("message"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let author = commit_obj
            .and_then(|c| c.get("author"))
            .and_then(|a| a.get("name"))
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let date = commit_obj
            .and_then(|c| c.get("committer"))
            .and_then(|a| a.get("date"))
            .and_then(Value::as_str)
            .or_else(|| {
                commit_obj
                    .and_then(|c| c.get("author"))
                    .and_then(|a| a.get("date"))
                    .and_then(Value::as_str)
            })
            .map(ToString::to_string);
        commits.push(CommitRecord {
            sha: sha.to_string(),
            message,
            author,
            date,
        });
    }
    Ok(CommitsResult::Page {
        commits,
        etag: resp.header("etag"),
    })
}

// ============================================================================
// Compare API (same-baseline different Git hashes)
// ============================================================================

pub enum DirEntryShaResult {
    NotModified,
    Found { sha: String, etag: Option<String> },
    NotFound,
}

/// Fetches the Git tree/blob `sha` for `entry_name` inside `parent_dir` via
/// GitHub Contents API (`GET /repos/{owner}/{repo}/contents/{parent_dir}`).
pub fn fetch_dir_entry_sha(
    owner: &str,
    repo: &str,
    parent_dir: &str,
    entry_name: &str,
    etag: Option<&str>,
) -> Result<DirEntryShaResult, GitHubError> {
    let clean_parent = parent_dir.trim_matches('/');
    let url = if clean_parent.is_empty() {
        format!("{API_BASE}/repos/{owner}/{repo}/contents")
    } else {
        let encoded_path: String = clean_parent
            .split('/')
            .map(percent_encode_query)
            .collect::<Vec<_>>()
            .join("/");
        format!("{API_BASE}/repos/{owner}/{repo}/contents/{encoded_path}")
    };
    let resp = api_get(&url, etag)?;
    if resp.status == 304 {
        return Ok(DirEntryShaResult::NotModified);
    }
    if resp.status == 404 {
        return Ok(DirEntryShaResult::NotFound);
    }
    check_status(&resp)?;
    let val: Value =
        candypack::json::from_slice(&resp.body).map_err(|e| GitHubError::Parse(e.to_string()))?;
    let arr = val
        .as_array()
        .ok_or_else(|| GitHubError::Parse("expected contents JSON array".into()))?;
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(name) = obj.get("name").and_then(Value::as_str) else {
            continue;
        };
        if name.eq_ignore_ascii_case(entry_name)
            && let Some(sha) = obj.get("sha").and_then(Value::as_str)
        {
            return Ok(DirEntryShaResult::Found {
                sha: sha.to_string(),
                etag: resp.header("etag"),
            });
        }
    }
    Ok(DirEntryShaResult::NotFound)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitCompareResult {
    Ordered(i32),
    Incomparable,
    Failed,
}

pub fn compare_commits(
    owner: &str,
    repo: &str,
    base_sha: &str,
    head_sha: &str,
) -> CommitCompareResult {
    if !has_usable_token() && rate_limit_snapshot().is_some_and(|rl| rl.remaining <= 5) {
        return CommitCompareResult::Failed;
    }
    let url = format!(
        "{API_BASE}/repos/{owner}/{repo}/compare/{}...{}?per_page=1",
        percent_encode_query(base_sha),
        percent_encode_query(head_sha)
    );
    let Ok(resp) = api_get(&url, None) else {
        return CommitCompareResult::Failed;
    };
    if resp.status == 404 || resp.status == 422 {
        return CommitCompareResult::Incomparable;
    }
    if resp.status != 200 {
        return CommitCompareResult::Failed;
    }
    let Ok(val) = candypack::json::from_slice::<Value>(&resp.body) else {
        return CommitCompareResult::Failed;
    };
    match val.get("status").and_then(Value::as_str).unwrap_or("") {
        "ahead" => CommitCompareResult::Ordered(1),
        "behind" => CommitCompareResult::Ordered(-1),
        "identical" => CommitCompareResult::Ordered(0),
        _ => CommitCompareResult::Incomparable,
    }
}

// ============================================================================
// Repository Search (EXE / Folder Name Recommendation)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSuggestion {
    pub full_name: String,
    pub stars: u64,
    pub description: Option<String>,
}

/// Searches GitHub repositories matching a local executable or product name.
/// Returns up to 3 top-starred non-archived repositories. Skips when anonymous
/// quota is critically low (`remaining <= 5`).
pub fn search_repositories(raw_query: &str) -> Vec<RepoSuggestion> {
    let trimmed = raw_query.trim();
    if trimmed.len() < 2 {
        return Vec::new();
    }
    if !has_usable_token() && rate_limit_snapshot().is_some_and(|rl| rl.remaining <= 5) {
        return Vec::new();
    }
    // Fast exact lookup when `search_hint` is already `owner/repo` (e.g. from `author` + `name` in plugin.json).
    if let Some((owner, repo)) = candykit_core::repo_monitor::parse_github_repo_slug(trimmed)
        && trimmed.contains('/')
        && let Ok(RepoInfoResult::Fetched { meta, .. }) = fetch_repo_info(&owner, &repo, None)
        && !meta.archived
    {
        return vec![RepoSuggestion {
            full_name: format!("{}/{}", meta.owner, meta.repo),
            stars: meta.stars,
            description: meta.description,
        }];
    }
    let cleaned = sanitize_search_query(trimmed);
    if cleaned.len() < 2 {
        return Vec::new();
    }
    let encoded = percent_encode_query(&cleaned);
    // Include forks (`fork:true`) because many active Windows community forks
    // (e.g. `clsid2/mpc-hc`) are forks of archived upstream repos. Search `in:name`
    // first for precision, falling back to `in:name,description` if empty.
    let primary = run_repo_search(&format!(
        "{API_BASE}/search/repositories?q={encoded}+in:name+fork:true&sort=stars&order=desc&per_page=6"
    ));
    if !primary.is_empty() {
        return primary;
    }
    run_repo_search(&format!(
        "{API_BASE}/search/repositories?q={encoded}+in:name,description+fork:true&sort=stars&order=desc&per_page=6"
    ))
}

fn run_repo_search(url: &str) -> Vec<RepoSuggestion> {
    let Ok(resp) = api_get(url, None) else {
        return Vec::new();
    };
    if resp.status != 200 {
        return Vec::new();
    }
    let Ok(val) = candypack::json::from_slice::<Value>(&resp.body) else {
        return Vec::new();
    };
    let Some(items) = val.get("items").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            if obj
                .get("archived")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return None;
            }
            let full_name = obj.get("full_name")?.as_str()?.to_string();
            let stars = obj
                .get("stargazers_count")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let description = obj
                .get("description")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            Some(RepoSuggestion {
                full_name,
                stars,
                description,
            })
        })
        .take(3)
        .collect()
}

fn sanitize_search_query(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_ext = trimmed
        .strip_suffix(".exe")
        .or_else(|| trimmed.strip_suffix(".EXE"))
        .unwrap_or(trimmed);
    let noise = [
        "setup",
        "installer",
        "portable",
        "x64",
        "x86",
        "win64",
        "win32",
        "amd64",
        "windows",
        "app",
        "desktop",
    ];
    let tokens: Vec<&str> = without_ext
        .split(|c: char| c.is_whitespace() || c == '_')
        .filter(|t| !t.is_empty())
        .filter(|t| {
            let low = t.to_ascii_lowercase();
            !noise.contains(&low.as_str())
        })
        .collect();
    if tokens.is_empty() {
        without_ext.to_string()
    } else {
        tokens.join(" ")
    }
}

fn percent_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
