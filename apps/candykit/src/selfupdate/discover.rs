use super::*;
use candykit_core::i18n::MsgKey;

// ---- Release metadata ------------------------------------------------------

pub(super) struct ReleaseMeta {
    pub(super) url: String,
    pub(super) sha256: String,
}

/// Digest lookup: SHA256SUMS.txt first (github.com host, no API quota), API
/// metadata as the fallback for releases published before the sums file.
/// Every URL and name stays on the channel that won discovery.
pub(super) fn fetch_release_meta(version: &str, channel: &Channel) -> Result<ReleaseMeta, String> {
    match fetch_sums_meta(version, channel) {
        Ok(meta) => Ok(meta),
        Err(sidecar_error) => {
            crate::log_line(&format!(
                "self-update: SHA256SUMS unavailable, falling back to the GitHub API ({sidecar_error})"
            ));
            fetch_api_meta(version, channel)
        }
    }
}

pub(super) fn candidate_assets(channel: &Channel) -> &[&'static str] {
    std::slice::from_ref(&channel.asset)
}

pub(super) fn fetch_sums_meta(version: &str, channel: &Channel) -> Result<ReleaseMeta, String> {
    let base = format!(
        "https://github.com/{}/releases/download/v{version}",
        channel.repo
    );
    let sums_url = format!("{base}/SHA256SUMS.txt");
    // Security: SHA256SUMS.txt is the sole integrity trust anchor for self-update.
    // Never fetch it through third-party acceleration mirrors — always hit github.com directly.
    let response = candykit_platform::net::http_get(&sums_url, CHECK_TIMEOUTS, 64 * 1024)
        .map_err(net_error)?;
    if response.status != 200 {
        return Err(t_http_error(response.status));
    }
    let text = String::from_utf8_lossy(&response.body).into_owned();
    let (asset_name, sha256) = candidate_assets(channel)
        .iter()
        .find_map(|&name| parse_sha256sums(&text, name).map(|digest| (name, digest)))
        .ok_or_else(|| crate::t_pub(MsgKey::UpdateErrDigestMismatch))?;
    Ok(ReleaseMeta {
        url: format!("{base}/{asset_name}"),
        sha256,
    })
}

/// Finds this build's digest inside SHA256SUMS.txt (`<hex> *<name>` per line,
/// binary marker and CRLF tolerated; the digest binds to the exact asset
/// name, so a mismatched line is rejected).
pub(super) fn parse_sha256sums(text: &str, expected_name: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let Some((hex, name)) = line.split_once(' ') else {
            continue;
        };
        let name = name.trim_start_matches([' ', '*']);
        if name == expected_name
            && hex.len() == 64
            && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Some(hex.to_ascii_lowercase());
        }
    }
    None
}

pub(super) enum ApiRejection {
    RateLimit { minutes: u64 },
    RetryAfter { minutes: u64 },
    Status(u16),
}

/// Only 403/429 classify as rejections: the primary rate limit carries a
/// reset countdown, the secondary a retry-after; anything else keeps its
/// status code. `minutes == 0` means the reset is missing or already passed.
pub(super) fn classify_api_rejection(
    status: u16,
    remaining: Option<&str>,
    reset: Option<&str>,
    retry_after: Option<&str>,
    now_unix: u64,
) -> ApiRejection {
    if matches!(status, 403 | 429) {
        if remaining == Some("0") {
            let minutes = reset
                .and_then(|value| value.parse::<u64>().ok())
                .map(|reset| reset.saturating_sub(now_unix))
                .map(|until| until.div_ceil(60))
                .unwrap_or(0);
            return ApiRejection::RateLimit { minutes };
        }
        if let Some(minutes) = retry_after
            .and_then(|value| value.parse::<u64>().ok())
            .map(|secs| secs.div_ceil(60))
        {
            return ApiRejection::RetryAfter { minutes };
        }
    }
    ApiRejection::Status(status)
}

pub(super) fn describe_api_rejection(status: u16, rejection: &ApiRejection) -> String {
    // Both limit tiers share one wording (primary reset and secondary
    // retry-after read identically to the user).
    let minutes = match rejection {
        ApiRejection::RateLimit { minutes } | ApiRejection::RetryAfter { minutes } => *minutes,
        ApiRejection::Status(_) => 0,
    };
    if minutes > 0 {
        return crate::t_args(MsgKey::UpdateErrRateLimit, &[&minutes.to_string()]);
    }
    // A reset that already passed reads as a plain rejection with the
    // original status code.
    t_http_error(match rejection {
        ApiRejection::Status(code) => *code,
        _ => status,
    })
}

pub(super) fn t_http_error(status: u16) -> String {
    crate::t_args(MsgKey::UpdateErrHttp, &[&status.to_string()])
}

pub(super) fn fetch_api_meta(version: &str, channel: &Channel) -> Result<ReleaseMeta, String> {
    let url = format!(
        "https://api.github.com/repos/{}/releases/tags/v{version}",
        channel.repo
    );
    let response = crate::github::api::api_get_raw(&url, None)
        .map_err(|e| format!("{}: {e}", crate::t_pub(MsgKey::UpdateErrNetwork)))?;
    if response.status != 200 {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or(0);
        let header = |name: &str| response.header(name);
        let rejection = classify_api_rejection(
            response.status,
            header("x-ratelimit-remaining").as_deref(),
            header("x-ratelimit-reset").as_deref(),
            header("retry-after").as_deref(),
            now,
        );
        return Err(describe_api_rejection(response.status, &rejection));
    }
    // Share the string reader with IPC/state/IP lookup instead of linking
    // another monomorphized JSON parser. Invalid UTF-8 is still rejected.
    let text =
        std::str::from_utf8(&response.body).map_err(|_| crate::t_pub(MsgKey::UpdateErrRead))?;
    let json: Json = serde_json::from_str(text).map_err(|_| crate::t_pub(MsgKey::UpdateErrRead))?;
    let (asset_url, sha256) = parse_api_asset(&json, version, channel)?;
    Ok(ReleaseMeta {
        url: asset_url,
        sha256,
    })
}

/// Validates the API release payload against the check result: exact tag,
/// published state, exactly one uploaded Windows asset, a deterministic
/// github.com download URL, and a GitHub-computed SHA-256 digest. The
/// expected asset and URL path come from the channel that won discovery —
/// the anti-hijack exact-match stays as strict as the single-channel era.
pub(super) fn parse_api_asset(
    json: &Json,
    expected_version: &str,
    channel: &Channel,
) -> Result<(String, String), String> {
    let expected_tag = format!("v{expected_version}");
    let matches_str =
        |value: Option<&Json>, expected: &str| value.and_then(Json::as_str) == Some(expected);
    let api_prerelease = json
        .get("prerelease")
        .and_then(Json::as_bool)
        .unwrap_or(true);
    let prerelease_allowed = is_prerelease_tag(expected_version);
    if !matches_str(json.get("tag_name"), &expected_tag)
        || json.get("draft").and_then(Json::as_bool).unwrap_or(true)
        || (api_prerelease && !prerelease_allowed)
    {
        return Err(crate::t_pub(MsgKey::UpdateErrVersionMismatch));
    }
    let assets = json
        .get("assets")
        .and_then(Json::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut matched: Option<(&str, &Json)> = None;
    for &expected_name in candidate_assets(channel) {
        let matching: Vec<&Json> = assets
            .iter()
            .filter(|asset| {
                asset.get("name").and_then(Json::as_str) == Some(expected_name)
                    && asset.get("state").and_then(Json::as_str) == Some("uploaded")
            })
            .collect();
        if matching.len() > 1 {
            return Err(crate::t_pub(MsgKey::UpdateErrAssetMissing));
        }
        if matching.len() == 1 {
            matched = Some((expected_name, matching[0]));
            break;
        }
    }
    let (asset_name, asset) = matched.ok_or_else(|| crate::t_pub(MsgKey::UpdateErrAssetMissing))?;
    let asset_url = asset
        .get("browser_download_url")
        .and_then(Json::as_str)
        .ok_or_else(|| crate::t_pub(MsgKey::UpdateErrUnexpectedUrl))?;
    // Stripping the scheme+host also removes the leading path slash, so the
    // expected tail starts at the repository segment.
    let expected_path = format!(
        "{}/releases/download/{expected_tag}/{asset_name}",
        channel.repo
    );
    let valid_url = asset_url
        .strip_prefix("https://github.com/")
        .is_some_and(|rest| {
            let (host_path, query_fragment) = rest
                .split_once(['?', '#'])
                .map_or((rest, ""), |(path, tail)| (path, tail));
            host_path == expected_path && query_fragment.is_empty()
        });
    if !valid_url {
        return Err(crate::t_pub(MsgKey::UpdateErrUnexpectedUrl));
    }
    let sha256 = asset
        .get("digest")
        .and_then(Json::as_str)
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|digest| digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or_else(|| crate::t_pub(MsgKey::UpdateErrDigestInvalid))?;
    Ok((asset_url.to_string(), sha256.to_ascii_lowercase()))
}

// ---- Version discovery -----------------------------------------------------

/// Compares two versions with SemVer 2.0 precedence (prerelease identifiers
/// included, build metadata ignored). Unparseable input degrades to a stable
/// string comparison instead of failing the check.
pub(super) fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    fn normalize(value: &str) -> &str {
        value.trim().trim_start_matches('v')
    }
    let (a, b) = (normalize(a), normalize(b));
    match (parse_semver(a), parse_semver(b)) {
        (Some(a), Some(b)) => cmp_semver(&a, &b),
        _ => a.cmp(b),
    }
}

#[derive(PartialEq, Eq)]
pub(super) enum PreId {
    Num(u64),
    Alnum(String),
}

pub(super) struct SemVer {
    core: [u64; 3],
    pre: Vec<PreId>,
}

pub(super) fn parse_semver(value: &str) -> Option<SemVer> {
    let (main, _build) = value.split_once('+').unwrap_or((value, ""));
    let (core, pre_opt) = match main.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (main, None),
    };
    let mut parts = core.split('.');
    let mut numbers = [0u64; 3];
    for slot in numbers.iter_mut() {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    let pre = match pre_opt {
        None => Vec::new(),
        Some(pre) => {
            if pre.is_empty() || pre.split('.').any(|id| id.is_empty()) {
                return None;
            }
            pre.split('.')
                .map(|id| match id.parse::<u64>() {
                    Ok(number) if !id.starts_with('0') || number == 0 && id.len() == 1 => {
                        PreId::Num(number)
                    }
                    _ => PreId::Alnum(id.to_string()),
                })
                .collect()
        }
    };
    Some(SemVer { core: numbers, pre })
}

pub(super) fn cmp_semver(a: &SemVer, b: &SemVer) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let core = a.core.cmp(&b.core);
    if core != Ordering::Equal {
        return core;
    }
    match (a.pre.is_empty(), b.pre.is_empty()) {
        (true, true) => Ordering::Equal,
        // A release outranks any prerelease of the same core version.
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            for (a_id, b_id) in a.pre.iter().zip(b.pre.iter()) {
                let ordering = match (a_id, b_id) {
                    (PreId::Num(a), PreId::Num(b)) => a.cmp(b),
                    // Numeric identifiers always rank below alphanumeric ones.
                    (PreId::Num(_), PreId::Alnum(_)) => Ordering::Less,
                    (PreId::Alnum(_), PreId::Num(_)) => Ordering::Greater,
                    (PreId::Alnum(a), PreId::Alnum(b)) => a.cmp(b),
                };
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
            a.pre.len().cmp(&b.pre.len())
        }
    }
}

/// Semver prerelease marker: any hyphen after the core version (rc, preview,
/// beta, alpha, nightly, …). The release workflow enforces strict semver
/// tags, so a hyphen always means prerelease; such releases never surface as
/// updates. GitHub's own prerelease flag is not carried by releases.atom, so
/// the tag itself is the contract — mark previews through the tag.
pub(super) fn is_prerelease_tag(tag: &str) -> bool {
    let core = tag.trim_start_matches('v');
    let main = core.split_once('+').map_or(core, |(main, _)| main);
    main.contains('-')
}

/// Highest version in the feed. Publishing a maintenance release for an older
/// branch later must not hide a newer release. Auto checks filter out
/// prereleases; manual checks include prereleases and let SemVer 2.0 decide.
pub(super) fn latest_tag(tags: &[String], include_prerelease: bool) -> Option<String> {
    tags.iter()
        .map(|tag| tag.trim_start_matches('v').to_string())
        .filter(|tag| {
            parse_semver(tag).is_some() && (include_prerelease || !is_prerelease_tag(tag))
        })
        .max_by(|a, b| compare_versions(a, b))
}

#[cfg(test)]
pub(super) fn latest_stable_tag(tags: &[String]) -> Option<String> {
    latest_tag(tags, false)
}

/// Parses the tag list from a GitHub releases.atom page (newest first). Tags
/// come from each entry's `<link rel="alternate">` href tail; the title can
/// be a custom release name and is not trustworthy.
pub(super) fn parse_releases_atom(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    for entry in xml.split("<entry>").skip(1) {
        let end = entry.find("</entry>").unwrap_or(entry.len());
        let entry = &entry[..end];
        let mut tag = None;
        for link in entry.split("<link").skip(1) {
            let seg = &link[..link.find('>').unwrap_or(link.len())];
            if !seg.contains("releases/tag/") {
                continue;
            }
            let Some(start) = seg.find("href=\"") else {
                continue;
            };
            let rest = &seg[start + 6..];
            let Some(quote) = rest.find('"') else {
                continue;
            };
            let href = &rest[..quote];
            if let Some(last) = href.rsplit('/').next() {
                tag = Some(last.to_string());
                break;
            }
        }
        if let Some(tag) = tag {
            out.push(tag);
        }
    }
    out
}

/// Atom discovery + compare: `Some(version)` for a newer stable release,
/// `Ok(None)` when current, errors for feed/transport problems. An unusable
/// feed (transport error, non-200, or no stable tags at all) counts as a
/// failure so channel fallback stays possible.
pub(super) fn discover(
    channel: &Channel,
    include_prerelease: bool,
) -> Result<Option<String>, String> {
    let url = format!("https://github.com/{}/releases.atom", channel.repo);
    let text = http_get_text(&url, 256 * 1024)?;
    let tags = parse_releases_atom(&text);
    let Some(latest) = latest_tag(&tags, include_prerelease) else {
        return Err(crate::t_pub(MsgKey::UpdateErrNoStable));
    };
    let update_available =
        compare_versions(&latest, crate::APP_VERSION) == std::cmp::Ordering::Greater;
    Ok(update_available.then_some(latest))
}

/// Channel selection (pure, for tests): the primary result wins whenever it
/// answered at all — an "up to date" primary is final (after the rename both
/// URLs serve the same content, so the legacy feed cannot know better) — and
/// only a primary failure tries the legacy feed. When both fail, the primary
/// error is reported: it names the channel this build actually targets.
pub(super) fn fetch_latest(
    include_prerelease: bool,
) -> Result<(Option<String>, &'static Channel), String> {
    discover(&PRIMARY, include_prerelease).map(|latest| (latest, &PRIMARY))
}
