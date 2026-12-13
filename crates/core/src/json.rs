//! Compact, zero-dependency RFC 8259 JSON parser and serializer.
//!
//! Provides strict UTF-8 / UTF-16 surrogate-pair handling, nesting-depth
//! protection, and deterministic key ordering (`BTreeMap`) for runtime state,
//! IPC rules, IP geolocation, update metadata, and build-time locale tables.

use std::collections::BTreeMap;
use std::fmt::Write as _;

const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(BTreeMap<String, Value>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(map) => map.get(key),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(arr) => Some(arr.as_slice()),
            _ => None,
        }
    }

    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Value>> {
        match self {
            Value::Array(arr) => Some(arr),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Value::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_object_mut(&mut self) -> Option<&mut BTreeMap<String, Value>> {
        match self {
            Value::Object(map) => Some(map),
            _ => None,
        }
    }
}

pub fn parse(input: &str) -> Result<Value, String> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!("trailing characters at byte {}", parser.pos));
    }
    Ok(value)
}

pub fn to_string(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out, None, 0);
    out
}

pub fn to_string_pretty(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out, Some(2), 0);
    out
}

fn write_value(value: &Value, out: &mut String, indent: Option<usize>, depth: usize) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => {
            if n.is_finite() {
                let _ = write!(out, "{n}");
            } else {
                out.push_str("null");
            }
        }
        Value::String(s) => write_escaped_str(s, out),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if let Some(step) = indent {
                    out.push('\n');
                    push_spaces(out, (depth + 1) * step);
                }
                write_value(item, out, indent, depth + 1);
            }
            if let Some(step) = indent {
                out.push('\n');
                push_spaces(out, depth * step);
            }
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if let Some(step) = indent {
                    out.push('\n');
                    push_spaces(out, (depth + 1) * step);
                }
                write_escaped_str(k, out);
                out.push(':');
                if indent.is_some() {
                    out.push(' ');
                }
                write_value(v, out, indent, depth + 1);
            }
            if let Some(step) = indent {
                out.push('\n');
                push_spaces(out, depth * step);
            }
            out.push('}');
        }
    }
}

fn push_spaces(out: &mut String, count: usize) {
    for _ in 0..count {
        out.push(' ');
    }
}

fn write_escaped_str(s: &str, out: &mut String) {
    out.push('"');
    let bytes = s.as_bytes();
    let mut start = 0;
    for (i, &b) in bytes.iter().enumerate() {
        let esc = match b {
            b'"' => Some("\\\""),
            b'\\' => Some("\\\\"),
            0x08 => Some("\\b"),
            0x0C => Some("\\f"),
            b'\n' => Some("\\n"),
            b'\r' => Some("\\r"),
            b'\t' => Some("\\t"),
            0x00..=0x1F => None,
            _ => continue,
        };
        if start < i {
            out.push_str(&s[start..i]);
        }
        if let Some(seq) = esc {
            out.push_str(seq);
        } else {
            let _ = write!(out, "\\u{b:04x}");
        }
        start = i + 1;
    }
    if start < bytes.len() {
        out.push_str(&s[start..]);
    }
    out.push('"');
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect_bytes(&mut self, expected: &[u8]) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(expected) {
            self.pos += expected.len();
            Ok(())
        } else {
            Err(format!("unexpected token at byte {}", self.pos))
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, String> {
        self.skip_ws();
        let b = self
            .peek()
            .ok_or_else(|| "unexpected end of JSON".to_string())?;
        match b {
            b'n' => {
                self.expect_bytes(b"null")?;
                Ok(Value::Null)
            }
            b't' => {
                self.expect_bytes(b"true")?;
                Ok(Value::Bool(true))
            }
            b'f' => {
                self.expect_bytes(b"false")?;
                Ok(Value::Bool(false))
            }
            b'"' => self.parse_string().map(Value::String),
            b'[' => self.parse_array(depth + 1),
            b'{' => self.parse_object(depth + 1),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(format!("unexpected byte 0x{b:02x} at byte {}", self.pos)),
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("JSON nesting depth exceeded".into());
        }
        self.pos += 1; // '['
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                _ => return Err(format!("expected ',' or ']' at byte {}", self.pos)),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("JSON nesting depth exceeded".into());
        }
        self.pos += 1; // '{'
        self.skip_ws();
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Object(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(format!("expected string key at byte {}", self.pos));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at byte {}", self.pos));
            }
            self.pos += 1;
            let value = self.parse_value(depth)?;
            map.insert(key, value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Object(map));
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.pos)),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.pos += 1; // opening '"'
        let mut out = String::new();
        let mut chunk_start = self.pos;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                if chunk_start < self.pos {
                    let slice = std::str::from_utf8(&self.bytes[chunk_start..self.pos])
                        .map_err(|_| "invalid UTF-8 in JSON string".to_string())?;
                    out.push_str(slice);
                }
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                if chunk_start < self.pos {
                    let slice = std::str::from_utf8(&self.bytes[chunk_start..self.pos])
                        .map_err(|_| "invalid UTF-8 in JSON string".to_string())?;
                    out.push_str(slice);
                }
                self.pos += 1;
                let esc = self
                    .peek()
                    .ok_or_else(|| "unterminated escape in JSON string".to_string())?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{08}'),
                    b'f' => out.push('\u{0C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            // High surrogate must be followed by \uXXXX low surrogate.
                            self.expect_bytes(b"\\u")?;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("invalid UTF-16 surrogate pair".into());
                            }
                            let combined =
                                0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            let ch = char::from_u32(combined)
                                .ok_or_else(|| "invalid Unicode scalar".to_string())?;
                            out.push(ch);
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return Err("unpaired UTF-16 low surrogate".into());
                        } else {
                            let ch = char::from_u32(u32::from(code))
                                .ok_or_else(|| "invalid Unicode scalar".to_string())?;
                            out.push(ch);
                        }
                    }
                    _ => return Err(format!("invalid escape byte 0x{esc:02x}")),
                }
                chunk_start = self.pos;
            } else if b < 0x20 {
                return Err(format!(
                    "unescaped control byte 0x{b:02x} at byte {}",
                    self.pos
                ));
            } else {
                self.pos += 1;
            }
        }
        Err("unterminated JSON string".into())
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        if self.pos + 4 > self.bytes.len() {
            return Err("truncated \\uXXXX escape".into());
        }
        let raw = &self.bytes[self.pos..self.pos + 4];
        if !raw.iter().all(u8::is_ascii_hexdigit) {
            return Err("invalid hex escape".into());
        }
        let hex = std::str::from_utf8(raw).map_err(|_| "invalid \\uXXXX escape".to_string())?;
        let value =
            u16::from_str_radix(hex, 16).map_err(|_| format!("invalid hex escape '\\u{hex}'"))?;
        self.pos += 4;
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<Value, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err("leading zero in JSON number".into());
                }
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("invalid number at byte {start}")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("expected digit after '.' at byte {}", self.pos));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("expected exponent digit at byte {}", self.pos));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let slice = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid UTF-8 in number".to_string())?;
        let n: f64 = slice
            .parse()
            .map_err(|_| format!("invalid number '{slice}'"))?;
        if !n.is_finite() {
            return Err(format!("number out of range '{slice}'"));
        }
        Ok(Value::Number(n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_complex_escapes_surrogates_and_nested_containers() {
        let input = r#"{
            "ok": true,
            "lat": -22.28e0,
            "lon": 114.17,
            "null": null,
            "text": "line1\nline2\t\"quoted\"\\slash\/\u4E2D\u6587\uD83D\uDE00",
            "arr": [1, false, {"k": "v"}]
        }"#;
        let val = parse(input).expect("valid JSON");
        assert_eq!(val.get("ok").and_then(Value::as_bool), Some(true));
        assert_eq!(val.get("lat").and_then(Value::as_f64), Some(-22.28));
        assert_eq!(
            val.get("text").and_then(Value::as_str),
            Some("line1\nline2\t\"quoted\"\\slash/中文😀")
        );
        let serialized = to_string(&val);
        let reparsed = parse(&serialized).expect("reparse compact");
        assert_eq!(val, reparsed);
        let pretty = to_string_pretty(&val);
        assert_eq!(val, parse(&pretty).expect("reparse pretty"));
    }

    #[test]
    fn rejects_malformed_json_and_excessive_nesting() {
        for bad in [
            "",
            "   \t\r\n  ",
            "{",
            "}",
            "[",
            "]",
            "[1,]",
            "{\"a\":1,}",
            "{1:2}",
            "{\"a\" 1}",
            "01",
            "-01",
            "+1",
            ".5",
            "1.",
            "1e",
            "1e+",
            "NaN",
            "Infinity",
            "1e9999",
            "tru",
            "fals",
            "nul",
            "\"unterminated",
            "\"bad\\xescape\"",
            "\"\\u123\"",
            "\"\\u+041\"",
            "\"\\uZZZZ\"",
            "\"raw\nnewline\"",
            "\"raw\ttab\"",
            "\"\\uD800\"",
            "\"\\uD800abc\"",
            "\"\\uD800\\u0041\"",
            "\"\\uDC00\"",
            "{\"a\":1} trailing",
            "\u{FEFF}{\"bom\":true}",
        ] {
            assert!(parse(bad).is_err(), "expected error for {bad:?}");
        }
        let ok_depth = "[".repeat(MAX_DEPTH) + "1" + &"]".repeat(MAX_DEPTH);
        assert!(parse(&ok_depth).is_ok());
        let deep = "[".repeat(MAX_DEPTH + 1) + &"]".repeat(MAX_DEPTH + 1);
        assert!(parse(&deep).is_err());

        // RFC 8259 / JSONTestSuite edge cases: DEL (0x7F), -0, underflow to 0.0.
        assert_eq!(parse("\"\x7f\"").unwrap(), Value::String("\x7f".into()));
        assert_eq!(parse("-0").unwrap(), Value::Number(-0.0));
        assert_eq!(parse("1e-400").unwrap(), Value::Number(0.0));
    }

    #[test]
    fn parses_real_world_github_release_and_ipwho_payloads() {
        let gh = r#"{
            "tag_name": "v3.0.0",
            "draft": false,
            "prerelease": false,
            "body": "Release notes with \"quotes\", \\backslash\\ and \u4E2D\u6587\r\nLine 2",
            "assets": [
                {
                    "name": "CandyKit-x64.exe",
                    "state": "uploaded",
                    "browser_download_url": "https://github.com/JeffioZ/CandyKit/releases/download/v3.0.0/CandyKit-x64.exe",
                    "digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                    "size": 4034560
                }
            ]
        }"#;
        let v = parse(gh).expect("parse github release");
        assert_eq!(v.get("tag_name").and_then(Value::as_str), Some("v3.0.0"));
        assert_eq!(v.get("draft").and_then(Value::as_bool), Some(false));
        let assets = v.get("assets").and_then(Value::as_array).unwrap();
        assert_eq!(assets.len(), 1);
        assert_eq!(
            assets[0].get("name").and_then(Value::as_str),
            Some("CandyKit-x64.exe")
        );

        let ip = r#"{"ip":"1.2.3.4","success":true,"latitude":31.230416,"longitude":121.473701,"city":"Shanghai","region":"Shanghai","country":"China","nested":{},"empty_arr":[]}"#;
        let ip_val = parse(ip).expect("parse ipwho");
        assert_eq!(ip_val.get("success").and_then(Value::as_bool), Some(true));
        assert_eq!(
            ip_val.get("latitude").and_then(Value::as_f64),
            Some(31.230416)
        );
        assert_eq!(ip_val.get("city").and_then(Value::as_str), Some("Shanghai"));
        assert_eq!(to_string(&Value::Object(BTreeMap::new())), "{}");
        assert_eq!(to_string(&Value::Array(Vec::new())), "[]");
        assert_eq!(to_string(&Value::Number(f64::NAN)), "null");
    }

    #[test]
    fn duplicate_keys_last_wins_and_control_chars_escape_roundtrip() {
        let v = parse(r#"{"k":1,"k":2}"#).expect("duplicate key");
        assert_eq!(v.get("k").and_then(Value::as_f64), Some(2.0));

        let mut s = String::new();
        for code in 0u32..=0x20 {
            s.push(char::from_u32(code).unwrap());
        }
        s.push_str("\"\\中文😀");
        let encoded = to_string(&Value::String(s.clone()));
        assert!(!encoded.bytes().any(|b| b < 0x20));
        assert_eq!(parse(&encoded).unwrap(), Value::String(s));
    }
}
