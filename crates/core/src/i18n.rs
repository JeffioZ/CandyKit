//! CandyKit i18n: compile-time-verified locale loading and O(1) lookup.
//!
//! Compiles `en.json`, `zh-CN.json`, `zh-TW.json`, `ja.json`, and `ko.json` into one
//! DEFLATE-compressed blob (varint length index + UTF-8 text). Missing keys in
//! non-English locales fall back to English at build time; all message keys are
//! verified at compile time via [`MsgKey`].

use std::sync::OnceLock;

#[cfg(test)]
use std::collections::HashMap;

#[cfg(test)]
const EN: &str = include_str!("../locales/en.json");
#[cfg(test)]
const ZH_CN: &str = include_str!("../locales/zh-CN.json");
#[cfg(test)]
const ZH_TW: &str = include_str!("../locales/zh-TW.json");
#[cfg(test)]
const JA: &str = include_str!("../locales/ja.json");
#[cfg(test)]
const KO: &str = include_str!("../locales/ko.json");

const LOCALES_DEFLATE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/locales.deflate"));
include!(concat!(env!("OUT_DIR"), "/locales.rs"));

struct LocaleTable {
    entries: Vec<[u32; 6]>,
    text: String,
}

fn read_leb128(buf: &[u8], pos: &mut usize) -> u32 {
    let mut val = 0u32;
    let mut shift = 0u32;
    loop {
        let b = buf[*pos];
        *pos += 1;
        val |= u32::from(b & 0x7f) << shift;
        if (b & 0x80) == 0 {
            return val;
        }
        shift += 7;
    }
}

fn table() -> &'static LocaleTable {
    static TABLE: OnceLock<LocaleTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut raw = miniz_oxide::inflate::decompress_to_vec(LOCALES_DEFLATE)
            .expect("embedded locales DEFLATE payload is corrupt");
        let mut pos = 0usize;
        let mut entries = Vec::with_capacity(ENTRY_COUNT);
        let mut cursor = 0u32;
        for _ in 0..ENTRY_COUNT {
            let mut row = [0u32; 6];
            row[0] = cursor;
            for slot in &mut row[1..] {
                cursor += read_leb128(&raw, &mut pos);
                *slot = cursor;
            }
            entries.push(row);
        }
        let text_bytes = raw.split_off(pos);
        let text = String::from_utf8(text_bytes).expect("embedded locales UTF-8 is invalid");
        LocaleTable { entries, text }
    })
}

pub const LANG_EN: usize = 1;
pub const LANG_ZH_CN: usize = 2;
pub const LANG_ZH_TW: usize = 3;
pub const LANG_JA: usize = 4;
pub const LANG_KO: usize = 5;

/// Resolved display language for O(1) compile-time-checked i18n lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    En,
    ZhCn,
    ZhTw,
    Ja,
    Ko,
}

impl Lang {
    pub const ALL: [Self; 5] = [Self::En, Self::ZhCn, Self::ZhTw, Self::Ja, Self::Ko];

    #[inline]
    pub const fn from_code(code: usize) -> Self {
        match code {
            LANG_ZH_CN => Self::ZhCn,
            LANG_ZH_TW => Self::ZhTw,
            LANG_JA => Self::Ja,
            LANG_KO => Self::Ko,
            _ => Self::En,
        }
    }

    #[inline]
    pub const fn as_code(self) -> usize {
        match self {
            Self::En => LANG_EN,
            Self::ZhCn => LANG_ZH_CN,
            Self::ZhTw => LANG_ZH_TW,
            Self::Ja => LANG_JA,
            Self::Ko => LANG_KO,
        }
    }

    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::Ja => "ja",
            Self::Ko => "ko",
        }
    }

    #[inline]
    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "zh-CN" => Self::ZhCn,
            "zh-TW" => Self::ZhTw,
            "ja" => Self::Ja,
            "ko" => Self::Ko,
            _ => Self::En,
        }
    }

    /// BCP-47 CJK font-shaping tag for Han glyph selection, or `None` for English
    /// so Han characters in user paths/process names follow the OS locale.
    #[inline]
    pub const fn cjk_language(self) -> Option<&'static str> {
        match self {
            Self::ZhCn => Some("zh-cn"),
            Self::ZhTw => Some("zh-tw"),
            Self::Ja => Some("ja"),
            Self::Ko => Some("ko"),
            Self::En => None,
        }
    }
}

/// O(1), lock-free, zero-allocation lookup for a compile-time-verified message key.
#[inline]
pub fn get(lang: Lang, key: MsgKey) -> &'static str {
    let tbl = table();
    let entry = tbl.entries[key as usize];
    // Variant order (En=0, ZhCn=1, ZhTw=2, Ja=3, Ko=4) matches `crates/core/build.rs`.
    let col = lang as usize;
    &tbl.text[entry[col] as usize..entry[col + 1] as usize]
}

/// Formats a compile-time-verified message key with `%s` / `%d` or `{0}` / `{1}` arguments.
#[inline]
pub fn format_key(lang: Lang, key: MsgKey, arguments: &[&str]) -> String {
    format(get(lang, key), arguments)
}

#[cfg(test)]
fn parse_flat(text: &str) -> Option<(HashMap<String, String>, usize)> {
    let value: candypack::Value = candypack::json::from_str(text).ok()?;
    let object = value.as_object()?;
    let mut map = HashMap::with_capacity(object.len());
    let mut non_strings = 0usize;
    for (key, val) in object {
        if let Some(text) = val.as_str() {
            map.insert(key.clone(), text.to_string());
        } else {
            // Locale files are flat string maps; anything else would have
            // its keys silently fall back to the key name at lookup time.
            non_strings += 1;
        }
    }
    Some((map, non_strings))
}

/// Substitute ordered `%s` / `%d` slots or positional `{0}` / `{1}` slots in one
/// pass. Values are never parsed again, even when a rule name contains `%s`,
/// `%d`, or `{0}`. Literal `%` and `{`/`}` can be escaped as `%%`, `{{`, `}}`.
pub fn format(template: &str, arguments: &[&str]) -> String {
    let mut output = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    let mut seq_index = 0usize;
    while let Some(ch) = chars.next() {
        if ch == '%' {
            match chars.peek().copied() {
                Some('s' | 'd') => {
                    let kind = chars.next().unwrap();
                    if let Some(value) = arguments.get(seq_index) {
                        seq_index += 1;
                        output.push_str(value);
                    } else {
                        output.push('%');
                        output.push(kind);
                    }
                    continue;
                }
                Some('%') => {
                    chars.next();
                    output.push('%');
                    continue;
                }
                _ => {}
            }
        } else if ch == '{' {
            if chars.peek() == Some(&'{') {
                chars.next();
                output.push('{');
                continue;
            }
            let mut probe = chars.clone();
            let mut idx: Option<usize> = None;
            let mut overflow = false;
            while let Some(&d) = probe.peek() {
                if d.is_ascii_digit() {
                    let digit = (d as u8 - b'0') as usize;
                    idx = match idx
                        .unwrap_or(0)
                        .checked_mul(10)
                        .and_then(|v| v.checked_add(digit))
                    {
                        Some(v) => Some(v),
                        None => {
                            overflow = true;
                            None
                        }
                    };
                    probe.next();
                } else {
                    break;
                }
            }
            if !overflow
                && let Some(idx) = idx
                && probe.peek() == Some(&'}')
                && let Some(value) = arguments.get(idx)
            {
                probe.next(); // consume '}'
                chars = probe;
                output.push_str(value);
                continue;
            }
        } else if ch == '}' && chars.peek() == Some(&'}') {
            chars.next();
            output.push('}');
            continue;
        }
        output.push(ch);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count_slots(text: &str) -> (usize, Option<usize>) {
        let mut seq = 0usize;
        let mut max_pos: Option<usize> = None;
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '%' {
                match chars.peek().copied() {
                    Some('s' | 'd') => {
                        chars.next();
                        seq += 1;
                    }
                    Some('%') => {
                        chars.next();
                    }
                    _ => {}
                }
            } else if ch == '{' {
                if chars.peek() == Some(&'{') {
                    chars.next();
                    continue;
                }
                let mut probe = chars.clone();
                let mut digits = String::new();
                while let Some(&d) = probe.peek() {
                    if d.is_ascii_digit() {
                        digits.push(d);
                        probe.next();
                    } else {
                        break;
                    }
                }
                if !digits.is_empty()
                    && probe.peek() == Some(&'}')
                    && let Ok(idx) = digits.parse::<usize>()
                {
                    probe.next();
                    chars = probe;
                    max_pos = Some(max_pos.map_or(idx, |m| m.max(idx)));
                }
            } else if ch == '}' && chars.peek() == Some(&'}') {
                chars.next();
            }
        }
        (seq, max_pos)
    }

    #[test]
    fn substitutions_preserve_literal_percent_in_arguments() {
        assert_eq!(
            format("%s: %s / %d / %%", &["name %s", "动作 %d", "3"]),
            "name %s: 动作 %d / 3 / %"
        );
    }

    #[test]
    fn positional_substitutions_reorder_arguments() {
        assert_eq!(
            format("{1} の {0} ({{ok}})", &["A {1}", "B %s"]),
            "B %s の A {1} ({ok})"
        );
    }

    #[test]
    fn locale_keys_and_placeholders_are_valid() {
        let (en, en_non_strings) = parse_flat(EN).unwrap();
        assert_eq!(en_non_strings, 0, "en.json must be a flat string map");
        assert_eq!(ENTRY_COUNT, en.len());

        let fallback = Lang::from_str_lossy("unknown");
        let compiled_en = Lang::from_str_lossy("en");
        assert_eq!(Lang::from_code(0), Lang::En);
        assert!(from_key_str("missing-locale-key").is_none());

        let extras = [("zh-CN", ZH_CN), ("zh-TW", ZH_TW), ("ja", JA), ("ko", KO)];

        for (code, raw) in extras {
            let (map, non_strings) = parse_flat(raw).unwrap();
            assert_eq!(non_strings, 0, "{code}.json must be a flat string map");
            assert_eq!(
                map.len(),
                en.len(),
                "{code}.json should cover all {} keys in en.json",
                en.len()
            );
            let compiled = Lang::from_str_lossy(code);
            for (key, en_val) in &en {
                let msg_key =
                    from_key_str(key).unwrap_or_else(|| panic!("missing MsgKey for {key}"));
                let val = map.get(key).unwrap_or(en_val);
                assert_eq!(get(fallback, msg_key), en_val.as_str(), "{key}");
                assert_eq!(get(compiled_en, msg_key), en_val.as_str(), "{key}");
                assert_eq!(get(compiled, msg_key), val.as_str(), "{code}:{key}");

                let (en_seq, en_max_pos) = count_slots(en_val);
                let en_arity = en_max_pos.map_or(en_seq, |m| en_seq.max(m + 1));
                let (loc_seq, loc_max_pos) = count_slots(val);
                let loc_arity = loc_max_pos.map_or(loc_seq, |m| loc_seq.max(m + 1));
                assert_eq!(
                    loc_arity, en_arity,
                    "placeholder arity mismatch in {code}:{key} (en={en_val:?}, {code}={val:?})"
                );
            }
        }
    }

    #[test]
    fn all_msg_keys_are_referenced_in_workspace() {
        use std::collections::HashSet;
        use std::path::{Path, PathBuf};

        fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    collect_rs(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }

        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let Some(ws_root) = manifest_dir.parent().and_then(Path::parent) else {
            return;
        };
        let apps_dir = ws_root.join("apps");
        if !apps_dir.is_dir() {
            return;
        }

        let mut rs_files = Vec::new();
        collect_rs(&apps_dir, &mut rs_files);
        collect_rs(&ws_root.join("crates"), &mut rs_files);

        let mut referenced = HashSet::with_capacity(ALL_VARIANTS.len());
        for path in rs_files {
            if path.ends_with(Path::new("crates").join("core").join("src").join("i18n.rs")) {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("read workspace rust file");
            let mut rest = text.as_str();
            while let Some(pos) = rest.find("MsgKey::") {
                rest = &rest[pos + "MsgKey::".len()..];
                let len = rest
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count();
                if len > 0 {
                    referenced.insert(rest[..len].to_string());
                    rest = &rest[len..];
                }
            }
        }

        let dead: Vec<&str> = ALL_VARIANTS
            .iter()
            .filter(|(_, variant)| !referenced.contains(*variant))
            .map(|(key, _)| *key)
            .collect();
        assert!(
            dead.is_empty(),
            "unreferenced locale keys in locales/en.json ({}): {:?}",
            dead.len(),
            dead
        );
    }
}
