//! Version comparison engine ported 1:1 from CandyTick (`VersionCompare.kt`)
//! with Windows PE 4-segment zero-padding and packaging suffix extensions.
//!
//! Core principle: **"Better incomparable than wrong."**
//!
//! Supported formats:
//! - SemVer 2.0 (`1.2.3`, `1.2.3-rc.1`, `1.2.3+build`)
//! - CalVer (`2026.12.01`, `26.11.caccb78`)
//! - Debian `~` (`1.0~ < 1.0~rc1 < 1.0`)
//! - `v`/`V` prefixes, `_` normalized to `-`, `+build` ignored in ordering
//! - `git describe` (`v1.2.3-4-gabcdef`)
//! - Windows PE 4-segment zero-padding (`1.2.0.0 == v1.2.0`)
//! - Local-only packaging suffixes (`debug`, `release`, `portable`, `x64`, `setup`, etc.)
//! - Rolling tags (`beta`, `nightly`, `canary`, `latest`, etc.) with conservative
//!   version extraction from release title or asset filenames.

/// Local-only packaging words (CandyTick Obtainium list + Windows extensions).
/// Stripped ONLY from the local/installed side so remote tags stay conservative.
const PACKAGING_WORDS: &[&str] = &[
    // CandyTick / Obtainium core list
    "strip",
    "debug",
    "release",
    "stable",
    "final",
    "standard",
    "build",
    "signed",
    "unsigned",
    "universal",
    "nogms",
    // Windows extensions
    "portable",
    "x64",
    "x86",
    "win64",
    "win32",
    "amd64",
    "setup",
    "installer",
];

const PRERELEASE_STAGES: &[&str] = &[
    "alpha", "beta", "rc", "pre", "preview", "dev", "nightly", "snapshot",
];

const ROLLING_TAG_NAMES: &[&str] = &[
    "beta",
    "nightly",
    "canary",
    "latest",
    "continuous",
    "dev",
    "edge",
    "preview",
    "snapshot",
    "prerelease",
    "alpha",
    "rolling",
    "nightly-build",
    "latest-build",
    "tip",
];

const ASSET_EXT_SUFFIXES: &[&str] = &[
    ".tar.gz", ".tar.xz", ".tar.zst", ".exe", ".msi", ".msix", ".appx", ".zip", ".7z", ".rar",
    ".apk", ".apks", ".xapk", ".apkm",
];

const ASSET_TRAILING_QUALIFIERS: &[&str] = &[
    "arm64-v8a",
    "armeabi-v7a",
    "armeabi",
    "x86_64",
    "amd64",
    "arm64",
    "win64",
    "win32",
    "x64",
    "x86",
    "mips64",
    "mips",
    "universal",
    "noarch",
    "portable",
    "setup",
    "installer",
    "windows",
    "win",
    "release",
    "debug",
    "signed",
    "unsigned",
    "foss",
    "gms",
    "nogms",
];

/// Strips a single leading `v` or `V` when followed by an ASCII digit,
/// preserving channels and build metadata.
pub fn display_version(raw: &str) -> &str {
    let name = raw.trim();
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && (bytes[0] == b'v' || bytes[0] == b'V') && bytes[1].is_ascii_digit() {
        &name[1..]
    } else {
        name
    }
}

/// Compact display version for UI: strips leading `v`/`V`, trailing `+build`
/// metadata (such as .NET SourceLink's 40-char `+9fdf4457...` commit SHA), and
/// trailing parenthesized build notes like ` (e57fb9d7d)`.
pub fn display_version_short(raw: &str) -> &str {
    let s = display_version(raw);
    let s = s.split('+').next().unwrap_or(s).trim_end();
    if let Some(open) = s.find(" (")
        && s.ends_with(')')
    {
        s[..open].trim_end()
    } else {
        s
    }
}

/// Strips a leading product/repo name from a local version string when it
/// matches `repo_name` or an auto-derived `note_name` (case-insensitive).
pub fn clean_installed_name<'a>(
    raw: &'a str,
    repo_name: &str,
    auto_note_name: Option<&str>,
) -> &'a str {
    let name = raw.trim();
    let Some((space, ch)) = name.char_indices().rev().find(|&(_, c)| c.is_whitespace()) else {
        return name;
    };
    let prefix = name[..space].trim_end();
    let matches_repo = prefix.eq_ignore_ascii_case(repo_name);
    let matches_note = auto_note_name.is_some_and(|n| prefix.eq_ignore_ascii_case(n));
    if !matches_repo && !matches_note {
        return name;
    }
    let version = &name[space + ch.len_utf8()..];
    if display_version(version)
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit())
    {
        version
    } else {
        name
    }
}

/// Checks exact tag match, allowing local SemVer `+build` metadata when the
/// remote tag has no `+build`.
pub fn matches_tag(remote: &str, local: &str) -> bool {
    let tag = display_version(remote);
    if tag.is_empty() {
        return false;
    }
    let installed = display_version(local);
    if tag == installed {
        return true;
    }
    if !tag.contains('+') {
        let local_base = installed.split('+').next().unwrap_or(installed);
        return tag == local_base;
    }
    false
}

/// Pre-comparison normalization: strip leading `v`/`V`, `_` -> `-`, drop `+build`.
fn normalize(version: &str) -> std::borrow::Cow<'_, str> {
    let base = display_version(version);
    let without_build = base.split('+').next().unwrap_or(base);
    if without_build.contains('_') {
        std::borrow::Cow::Owned(without_build.replace('_', "-"))
    } else {
        std::borrow::Cow::Borrowed(without_build)
    }
}

/// Returns true if the version has a prerelease suffix (e.g. `-alpha.1`, `-beta.2`, `-rc.5`).
pub fn is_prerelease(version: &str) -> bool {
    let normalized = normalize(version);
    let base = split_git_describe(&normalized)
        .map(|d| d.base)
        .unwrap_or(&normalized);
    parse(base, false).is_some_and(|(_, pre)| !pre.is_empty())
}

/// Returns true if the string starts with a recognizable numeric version (including `git describe`).
pub fn is_comparable_format(raw: &str) -> bool {
    let normalized = normalize(raw);
    if normalized.is_empty() {
        return false;
    }
    let base = split_git_describe(&normalized)
        .map(|d| d.base)
        .unwrap_or(&normalized);
    parse(base, false).is_some()
}

/// Returns true for non-numeric rolling tags (e.g. `beta`, `nightly`, `canary`, `latest`).
pub fn is_rolling_tag(tag_name: &str, prerelease: bool) -> bool {
    let trimmed = tag_name.trim();
    if trimmed.is_empty() || is_comparable_format(trimmed) {
        return false;
    }
    prerelease
        || ROLLING_TAG_NAMES
            .iter()
            .any(|&r| trimmed.eq_ignore_ascii_case(r))
}

/// When `tag_name` is a non-numeric rolling tag, conservatively extracts a real
/// comparable version from `release_name` or `asset_names`.
/// Returns `None` if `tag_name` is already comparable.
pub fn resolve_comparable_version(
    tag_name: &str,
    release_name: Option<&str>,
    asset_names: &[String],
) -> Option<String> {
    if is_comparable_format(tag_name) {
        return None;
    }
    if let Some(name) = release_name
        && let Some(ver) = extract_version_from_text(name)
    {
        return Some(ver);
    }
    for asset in asset_names {
        let cleaned = strip_asset_decorations(asset);
        if let Some(ver) = extract_version_from_text(cleaned) {
            return Some(ver);
        }
    }
    None
}

#[inline]
fn ends_with_ignore_ascii_case(haystack: &str, suffix: &str) -> bool {
    haystack.len() >= suffix.len()
        && haystack
            .as_bytes()
            .get(haystack.len() - suffix.len()..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix.as_bytes()))
}

fn strip_asset_decorations(asset_name: &str) -> &str {
    let mut s = asset_name.trim();
    for ext in ASSET_EXT_SUFFIXES {
        if ends_with_ignore_ascii_case(s, ext) {
            s = &s[..s.len() - ext.len()];
            break;
        }
    }
    loop {
        let mut stripped = false;
        for qual in ASSET_TRAILING_QUALIFIERS {
            let needed = qual.len() + 1;
            if s.len() > needed && ends_with_ignore_ascii_case(s, qual) {
                let sep = s.as_bytes()[s.len() - needed];
                if sep == b'-' || sep == b'_' {
                    s = &s[..s.len() - needed];
                    stripped = true;
                    break;
                }
            }
        }
        if !stripped {
            break;
        }
    }
    s
}

/// Conservatively extracts a dotted version (like `0.10`, `v2.3.4-rc.1`, `0.10-126-g376a4c9`)
/// while rejecting `#123`, `Android 16`, or `YYYY-MM-DD`.
fn extract_version_from_text(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        // Must not be preceded by #, ASCII alphanumeric, or '.'
        let prev_ok = if i == 0 {
            true
        } else {
            let p = bytes[i - 1];
            p != b'#' && p != b'.' && !p.is_ascii_alphanumeric()
        };
        if !prev_ok {
            i += 1;
            continue;
        }

        let mut start = i;
        if (bytes[start] == b'v' || bytes[start] == b'V')
            && start + 1 < len
            && bytes[start + 1].is_ascii_digit()
        {
            start += 1;
        }
        if start >= len || !bytes[start].is_ascii_digit() {
            i += 1;
            continue;
        }

        // Match \d+\.\d+(?:\.\d+)*
        let num_start = start;
        let mut pos = start;
        while pos < len && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos >= len || bytes[pos] != b'.' {
            i += 1;
            continue;
        }
        let mut dot_groups = 0usize;
        while pos < len && bytes[pos] == b'.' {
            let after_dot = pos + 1;
            if after_dot < len && bytes[after_dot].is_ascii_digit() {
                pos = after_dot;
                while pos < len && bytes[pos].is_ascii_digit() {
                    pos += 1;
                }
                dot_groups += 1;
            } else {
                break;
            }
        }
        if dot_groups == 0 {
            i += 1;
            continue;
        }

        // Optional -(?:[0-9A-Za-z]+(?:[._-][0-9A-Za-z]+)*)
        if pos < len && bytes[pos] == b'-' {
            let mut p2 = pos + 1;
            if p2 < len && bytes[p2].is_ascii_alphanumeric() {
                while p2 < len && bytes[p2].is_ascii_alphanumeric() {
                    p2 += 1;
                }
                loop {
                    if p2 + 1 < len
                        && matches!(bytes[p2], b'.' | b'_' | b'-')
                        && bytes[p2 + 1].is_ascii_alphanumeric()
                    {
                        p2 += 1;
                        while p2 < len && bytes[p2].is_ascii_alphanumeric() {
                            p2 += 1;
                        }
                    } else {
                        break;
                    }
                }
                pos = p2;
            }
        }

        // Must not be followed by ASCII alphanumeric or '.'
        let next_ok = pos >= len || (!bytes[pos].is_ascii_alphanumeric() && bytes[pos] != b'.');
        if next_ok {
            let candidate = &text[num_start..pos];
            if is_comparable_format(candidate) {
                return Some(candidate.to_string());
            }
        }
        i += 1;
    }
    None
}

/// Compares `remote` (release tag) against `local` (installed version).
///
/// Returns:
/// - `Some(1)` (positive) if `remote` is newer than `local`
/// - `Some(0)` if equal
/// - `Some(-1)` (negative) if `remote` is older than `local`
/// - `None` if incomparable
pub fn compare(remote: &str, local: &str) -> Option<i32> {
    if matches_tag(remote, local) {
        return Some(0);
    }
    let normalized_remote = normalize(remote);
    let normalized_local_raw = normalize(local);
    let normalized_local = strip_trailing_packaging_words(&normalized_local_raw);
    if normalized_remote.as_ref() == normalized_local {
        return Some(0);
    }

    let remote_describe = split_git_describe(&normalized_remote);
    let local_describe = split_git_describe(normalized_local);
    if remote_describe.is_some() || local_describe.is_some() {
        let r_base = remote_describe
            .as_ref()
            .map_or(normalized_remote.as_ref(), |d| d.base);
        let l_base = local_describe.as_ref().map_or(normalized_local, |d| d.base);
        let base_cmp = compare_core(r_base, l_base)?;
        if base_cmp != 0 {
            return Some(base_cmp);
        }
        let r_commits = remote_describe.as_ref().map_or("0", |d| d.commits);
        let l_commits = local_describe.as_ref().map_or("0", |d| d.commits);
        let commit_cmp = compare_numeric_strings(r_commits, l_commits);
        if commit_cmp != 0 {
            return Some(commit_cmp);
        }
        if let (Some(rd), Some(ld)) = (&remote_describe, &local_describe)
            && !rd.hash.eq_ignore_ascii_case(ld.hash)
        {
            return None;
        }
        return Some(0);
    }

    compare_core(&normalized_remote, normalized_local)
}

/// Compares `remote` against an installed `local` version, additionally allowing
/// leading channel labels on `remote` (e.g. `beta-1.81` vs `1.81` -> `Some(0)`).
pub fn compare_installed(remote: &str, local: &str) -> Option<i32> {
    if let Some(cmp) = compare(remote, local) {
        return Some(cmp);
    }
    let stripped = strip_leading_channel_label(remote)?;
    compare(stripped, local).filter(|&c| c == 0)
}

/// When `compare(remote, local)` returns `None` solely due to different Git
/// commit hashes on the same numeric baseline (e.g. `26.12.4c51e23` vs `26.12.7e5b766`
/// or `git describe` with identical base and commit count), returns
/// `Some((remote_hash, local_hash))` for GitHub Compare API resolution.
pub fn comparable_commit_hashes(remote: &str, local: &str) -> Option<(String, String)> {
    if matches_tag(remote, local) {
        return None;
    }
    let normalized_remote = normalize(remote);
    let normalized_local_raw = normalize(local);
    let normalized_local = strip_trailing_packaging_words(&normalized_local_raw);
    if normalized_remote.as_ref() == normalized_local {
        return None;
    }

    let remote_describe = split_git_describe(&normalized_remote);
    let local_describe = split_git_describe(normalized_local);

    if let (Some(rd), Some(ld)) = (&remote_describe, &local_describe) {
        if compare_core(rd.base, ld.base) == Some(0)
            && compare_numeric_strings(rd.commits, ld.commits) == 0
            && !rd.hash.eq_ignore_ascii_case(ld.hash)
            && is_git_sha_ignore_case(rd.hash)
            && is_git_sha_ignore_case(ld.hash)
        {
            return Some((rd.hash.to_ascii_lowercase(), ld.hash.to_ascii_lowercase()));
        }
        return None;
    }
    if remote_describe.is_some() || local_describe.is_some() {
        return None;
    }

    let (r_main, r_pre) = parse(&normalized_remote, false)?;
    let (l_main, l_pre) = parse(normalized_local, true)?;
    if !different_commit_hashes(&r_main, &l_main) {
        return None;
    }
    let r_hash = r_main.last()?.to_ascii_lowercase();
    let l_hash = l_main.last()?.to_ascii_lowercase();
    if r_hash == l_hash || !is_git_sha(&r_hash) || !is_git_sha(&l_hash) {
        return None;
    }
    if !slice_eq_ignore_ascii_case(&r_pre, &l_pre) {
        return None;
    }
    Some((r_hash, l_hash))
}

#[inline]
fn slice_eq_ignore_ascii_case(a: &[&str], b: &[&str]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(x, y)| x.eq_ignore_ascii_case(y))
}

fn compare_core(normalized_remote: &str, normalized_local: &str) -> Option<i32> {
    if normalized_remote == normalized_local {
        return Some(0);
    }
    let (r_main, r_pre) = parse(normalized_remote, false)?;
    let (l_main, l_pre) = parse(normalized_local, true)?;
    if different_commit_hashes(&r_main, &l_main) {
        return None;
    }
    let main_cmp = compare_lists(&r_main, &l_main, true);
    if main_cmp != 0 {
        return Some(main_cmp);
    }
    if (is_opaque_channel(&r_pre) || is_opaque_channel(&l_pre))
        && !slice_eq_ignore_ascii_case(&r_pre, &l_pre)
    {
        return None;
    }
    match (r_pre.is_empty(), l_pre.is_empty()) {
        (true, true) => Some(0),
        (true, false) => Some(1),
        (false, true) => Some(-1),
        (false, false) => Some(compare_lists(&r_pre, &l_pre, false)),
    }
}

struct GitDescribe<'a> {
    base: &'a str,
    commits: &'a str,
    hash: &'a str,
}

fn split_git_describe(normalized: &str) -> Option<GitDescribe<'_>> {
    // Pattern: ^(.+)-(\d+)-g([0-9a-fA-F]{7,40})$
    let g_idx = normalized.rfind("-g")?;
    let hash_raw = &normalized[g_idx + 2..];
    if hash_raw.len() < 7 || hash_raw.len() > 40 || !hash_raw.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let before_g = &normalized[..g_idx];
    let dash_idx = before_g.rfind('-')?;
    let commits_raw = &before_g[dash_idx + 1..];
    if commits_raw.is_empty() || !commits_raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let base = &before_g[..dash_idx];
    if base.is_empty() || parse(base, false).is_none() {
        return None;
    }
    let commits = commits_raw.trim_start_matches('0');
    let commits = if commits.is_empty() { "0" } else { commits };
    Some(GitDescribe {
        base,
        commits,
        hash: hash_raw,
    })
}

#[inline]
fn is_packaging_word(word: &str) -> bool {
    PACKAGING_WORDS
        .iter()
        .any(|&w| word.eq_ignore_ascii_case(w))
}

fn strip_whitespace_packaging_words(version: &str) -> &str {
    if !version.chars().any(char::is_whitespace) {
        return version;
    }
    let mut parts = version.split_whitespace();
    let Some(first) = parts.next() else {
        return version;
    };
    let mut has_tail = false;
    for p in parts {
        has_tail = true;
        if !is_packaging_word(p) {
            return version;
        }
    }
    if has_tail { first } else { version }
}

fn strip_trailing_packaging_words(version: &str) -> &str {
    // Strip trailing parenthesized build/commit notes like `2.8.5 (e57fb9d7d)` (e.g. MPC-HC).
    let version = if let Some(open) = version.find(" (")
        && version.ends_with(')')
    {
        version[..open].trim_end()
    } else {
        version
    };

    let mut token = strip_whitespace_packaging_words(version);

    while let Some(dash) = token.rfind('-') {
        if dash == 0 {
            break;
        }
        let tail = &token[dash + 1..];
        if is_packaging_word(tail) {
            token = &token[..dash];
        } else {
            break;
        }
    }
    token
}

fn strip_leading_channel_label(raw: &str) -> Option<&str> {
    let mut rest = raw.trim();
    let mut stripped_any = false;
    loop {
        let sep_pos = rest.find(['-', '_'])?;
        let head = &rest[..sep_pos];
        if !is_prerelease_stage(head) {
            break;
        }
        stripped_any = true;
        rest = &rest[sep_pos + 1..];
        if let Some(after_v) = rest.strip_prefix(['v', 'V'])
            && after_v.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            return Some(after_v);
        }
        if rest.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return Some(rest);
        }
    }
    if stripped_any && rest.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        Some(rest)
    } else {
        None
    }
}

fn is_prerelease_stage(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    for stage in PRERELEASE_STAGES {
        let sb = stage.as_bytes();
        if bytes.len() >= sb.len()
            && bytes[..sb.len()].eq_ignore_ascii_case(sb)
            && bytes[sb.len()..].iter().all(u8::is_ascii_digit)
        {
            return true;
        }
    }
    false
}

fn is_commit_hash_segment(segment: &str) -> bool {
    let len = segment.len();
    (7..=64).contains(&len)
        && segment.bytes().all(|b| b.is_ascii_hexdigit())
        && !segment.bytes().all(|b| b.is_ascii_digit())
}

fn is_git_sha(s: &str) -> bool {
    let len = s.len();
    (7..=40).contains(&len)
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_git_sha_ignore_case(s: &str) -> bool {
    let len = s.len();
    (7..=40).contains(&len) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn different_commit_hashes(remote: &[&str], local: &[&str]) -> bool {
    let r = drop_trailing_hashes(remote);
    let l = drop_trailing_hashes(local);
    if r.len() == remote.len() || l.len() == local.len() || r.is_empty() || l.is_empty() {
        return false;
    }
    if r.len() != l.len() {
        return false;
    }
    if !r
        .iter()
        .zip(l.iter())
        .all(|(a, b)| compare_segment(a, b) == 0)
    {
        return false;
    }
    let r_tail = &remote[r.len()..];
    let l_tail = &local[l.len()..];
    !slice_eq_ignore_ascii_case(r_tail, l_tail)
}

fn drop_trailing_hashes<'a>(segments: &'a [&'a str]) -> &'a [&'a str] {
    let mut end = segments.len();
    while end > 0 && is_commit_hash_segment(segments[end - 1]) {
        end -= 1;
    }
    &segments[..end]
}

fn parse(version: &str, drop_packaging: bool) -> Option<(Vec<&str>, Vec<&str>)> {
    let token: &str = if drop_packaging {
        strip_whitespace_packaging_words(version)
    } else {
        version
    };

    let (main_raw, pre_raw) = match token.split_once('-') {
        Some((m, p)) => (m, p),
        None => (token, ""),
    };
    let main = main_raw.trim_matches(|c: char| c == '.' || c == ' ');
    if !main.chars().next().is_some_and(|c| c.is_ascii_digit())
        || main.chars().any(char::is_whitespace)
    {
        return None;
    }
    let pre = pre_raw.trim_matches(|c: char| c == '.' || c == ' ');
    let main_parts: Vec<&str> = main.split('.').filter(|s| !s.is_empty()).collect();
    if main_parts.is_empty() {
        return None;
    }
    let pre_parts: Vec<&str> = if pre.is_empty() {
        Vec::new()
    } else {
        pre.split('.')
            .filter(|s| !s.is_empty())
            .filter(|s| !drop_packaging || !is_packaging_word(s))
            .collect()
    };
    Some((main_parts, pre_parts))
}

fn is_opaque_channel(pre: &[&str]) -> bool {
    let Some(first) = pre.first() else {
        return false;
    };
    !first.bytes().all(|b| b.is_ascii_digit()) && !is_prerelease_stage(first)
}

fn compare_numeric_strings(a: &str, b: &str) -> i32 {
    let an = a.trim_start_matches('0');
    let bn = b.trim_start_matches('0');
    match an.len().cmp(&bn.len()) {
        std::cmp::Ordering::Equal => match an.cmp(bn) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        },
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Greater => 1,
    }
}

fn compare_lists(a: &[&str], b: &[&str], pad_zero: bool) -> i32 {
    let size = a.len().max(b.len());
    for i in 0..size {
        let x = a.get(i).copied();
        let y = b.get(i).copied();
        if !pad_zero && (x.is_none() || y.is_none()) {
            return match a.len().cmp(&b.len()) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            };
        }
        let cmp = compare_segment(x.unwrap_or("0"), y.unwrap_or("0"));
        if cmp != 0 {
            return cmp;
        }
    }
    0
}

#[derive(Debug, PartialEq, Eq)]
enum Token<'a> {
    Num(&'a str),
    Alpha(&'a str),
}

fn tokenize(segment: &str) -> Vec<Token<'_>> {
    let bytes = segment.as_bytes();
    let mut tokens = Vec::with_capacity(2);
    let mut i = 0;
    while i < bytes.len() {
        let digit = bytes[i].is_ascii_digit();
        let mut j = i + 1;
        while bytes[i] != b'~'
            && j < bytes.len()
            && bytes[j] != b'~'
            && bytes[j].is_ascii_digit() == digit
        {
            j += 1;
        }
        if digit {
            tokens.push(Token::Num(segment[i..j].trim_start_matches('0')));
        } else {
            tokens.push(Token::Alpha(&segment[i..j]));
        }
        i = j;
    }
    tokens
}

#[inline]
fn cmp_ignore_ascii_case(a: &str, b: &str) -> std::cmp::Ordering {
    a.bytes()
        .map(|c| c.to_ascii_lowercase())
        .cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
}

fn compare_segment(x: &str, y: &str) -> i32 {
    if x.eq_ignore_ascii_case(y) {
        return 0;
    }
    // Fast path for pure ASCII numeric segments (the vast majority of SemVer/CalVer parts).
    if !x.is_empty()
        && !y.is_empty()
        && x.bytes().all(|b| b.is_ascii_digit())
        && y.bytes().all(|b| b.is_ascii_digit())
    {
        return compare_numeric_strings(x, y);
    }
    let xt = tokenize(x);
    let yt = tokenize(y);
    let size = xt.len().max(yt.len());
    for i in 0..size {
        let a = xt.get(i);
        let b = yt.get(i);
        let a_tilde = matches!(a, Some(Token::Alpha("~")));
        let b_tilde = matches!(b, Some(Token::Alpha("~")));
        if a_tilde && b_tilde {
            continue;
        }
        if a_tilde {
            return -1;
        }
        if b_tilde {
            return 1;
        }
        match (a, b) {
            (None, Some(_)) => return -1,
            (Some(_), None) => return 1,
            (None, None) => return 0,
            (Some(Token::Num(av)), Some(Token::Num(bv))) => {
                let cmp = match av.len().cmp(&bv.len()) {
                    std::cmp::Ordering::Equal => av.cmp(bv),
                    other => other,
                };
                if cmp != std::cmp::Ordering::Equal {
                    return if cmp == std::cmp::Ordering::Less {
                        -1
                    } else {
                        1
                    };
                }
            }
            (Some(Token::Alpha(av)), Some(Token::Alpha(bv))) => {
                let cmp = cmp_ignore_ascii_case(av, bv);
                if cmp != std::cmp::Ordering::Equal {
                    return if cmp == std::cmp::Ordering::Less {
                        -1
                    } else {
                        1
                    };
                }
            }
            (Some(Token::Num(_)), Some(Token::Alpha(_))) => return -1,
            (Some(Token::Alpha(_)), Some(Token::Num(_))) => return 1,
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_and_prerelease_rules() {
        assert_eq!(compare("v1.2.3", "1.2.3"), Some(0));
        assert_eq!(compare("v1.2.4", "1.2.3"), Some(1));
        assert_eq!(compare("1.2.3", "1.2.3-rc.1"), Some(1));
        assert_eq!(compare("1.2.3-beta.2", "1.2.3-beta.1"), Some(1));
        assert_eq!(compare("1.2.3-alpha.1", "1.2.3-alpha"), Some(1));
        assert_eq!(compare("1.2.3+build1", "1.2.3+build2"), Some(0));
        assert_eq!(compare("2.2.2_rc0", "2.2.2-rc0"), Some(0));
    }

    #[test]
    fn windows_pe_four_segment_and_packaging_suffixes() {
        assert_eq!(compare("v1.2.0", "1.2.0.0"), Some(0));
        assert_eq!(compare("v1.2.1", "1.2.0.0"), Some(1));
        assert_eq!(compare("1.6.15", "1.6.15-portable-x64"), Some(0));
        assert_eq!(compare("1.6.15", "1.6.15-debug"), Some(0));
        assert_eq!(compare("1.6.15", "1.6.15 setup"), Some(0));
        assert_eq!(compare("2.8.5", "2.8.5 (e57fb9d7d)"), Some(0));
        assert_eq!(compare("2.8.6", "2.8.5 (e57fb9d7d)"), Some(1));
    }

    #[test]
    fn debian_tilde_and_calver() {
        assert_eq!(compare("1.0", "1.0~rc1"), Some(1));
        assert_eq!(compare("1.0~rc1", "1.0~"), Some(1));
        assert_eq!(compare("2026.12.02", "2026.12.01"), Some(1));
    }

    #[test]
    fn git_describe_and_commit_hashes() {
        assert_eq!(compare("v1.2.3-5-gabcdef1", "v1.2.3-4-g1234567"), Some(1));
        assert_eq!(compare("v1.2.3-4-gabcdef1", "v1.2.3-4-g1234567"), None);
        assert_eq!(
            comparable_commit_hashes("v1.2.3-4-gabcdef1", "v1.2.3-4-g1234567"),
            Some(("abcdef1".into(), "1234567".into()))
        );
        assert_eq!(compare("26.12.4c51e23", "26.12.7e5b766"), None);
        assert_eq!(
            comparable_commit_hashes("26.12.4c51e23", "26.12.7e5b766"),
            Some(("4c51e23".into(), "7e5b766".into()))
        );
    }

    #[test]
    fn rolling_tag_resolution() {
        assert!(is_rolling_tag("nightly", false));
        assert!(is_rolling_tag("beta", true));
        assert!(!is_rolling_tag("v1.2.0-beta.1", true));
        assert_eq!(
            resolve_comparable_version(
                "nightly",
                Some("Nightly v2.3.4-rc.1"),
                &["app-2.3.4-x64.zip".into()]
            ),
            Some("2.3.4-rc.1".into())
        );
        assert_eq!(
            resolve_comparable_version("nightly", None, &["tool-v1.8.2-win64-portable.zip".into()]),
            Some("1.8.2".into())
        );
    }

    #[test]
    fn leading_channel_installed_comparison() {
        assert_eq!(compare_installed("beta-1.81", "1.81"), Some(0));
        assert_eq!(compare_installed("nightly-v2.3.0", "2.3.0"), Some(0));
    }
}
