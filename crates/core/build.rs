//! Compile the editable JSON locales into one shared-key table and
//! DEFLATE-compress both the varint length index and UTF-8 text into a single
//! embedded blob at build time.
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::PathBuf;

fn locale(name: &str) -> BTreeMap<String, String> {
    let path = format!("locales/{name}.json");
    println!("cargo:rerun-if-changed={path}");
    let text = std::fs::read_to_string(&path).expect("read locale");
    candypack::json::from_str(&text)
        .unwrap_or_else(|error| panic!("invalid string map in {path}: {error}"))
}

fn push_leb128(out: &mut Vec<u8>, mut v: usize) {
    loop {
        let mut byte = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
}

fn key_to_pascal(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut upper_next = true;
    for ch in key.chars() {
        if ch.is_ascii_alphanumeric() {
            if upper_next {
                out.push(ch.to_ascii_uppercase());
                upper_next = false;
            } else {
                out.push(ch);
            }
        } else {
            upper_next = true;
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, 'K');
    }
    out
}

fn main() {
    // Column order must stay aligned with `i18n::LANG_*` constants (1-based).
    const EXTRA_LOCALES: &[&str] = &["zh-CN", "zh-TW", "ja", "ko"];

    let en = locale("en");
    let extras: Vec<(&str, BTreeMap<String, String>)> = EXTRA_LOCALES
        .iter()
        .map(|&name| (name, locale(name)))
        .collect();

    // Validate no stray keys exist outside `en.json`; missing keys in non-English
    // locales automatically fall back to English so daily iteration is never blocked.
    for (name, map) in &extras {
        for key in map.keys() {
            assert!(
                en.contains_key(key),
                "unknown locale key `{key}` in locales/{name}.json (not present in en.json)"
            );
        }
    }

    // Stream layout: [N * 5 LEB128 byte lengths (en, zh-CN, zh-TW, ja, ko)] + [UTF-8 text].
    // Keys are resolved at compile time via `MsgKey`, so key names are omitted from the blob.
    let mut packed = Vec::with_capacity(en.len() * 10);
    let mut text = String::new();
    let mut enum_def = String::from(
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]\n#[repr(u16)]\npub enum MsgKey {\n",
    );
    let mut test_lookup = String::from(
        "#[cfg(test)]\nfn from_key_str(key: &str) -> Option<MsgKey> {\n    match key {\n",
    );
    let mut test_variants =
        String::from("#[cfg(test)]\nconst ALL_VARIANTS: &[(&str, &str)] = &[\n");
    let mut seen_variants = std::collections::HashSet::with_capacity(en.len());
    for (idx, (key, english)) in en.iter().enumerate() {
        push_leb128(&mut packed, english.len());
        text.push_str(english);
        for (_, map) in &extras {
            let translated = map.get(key).map_or(english.as_str(), String::as_str);
            push_leb128(&mut packed, translated.len());
            text.push_str(translated);
        }

        let variant = key_to_pascal(key);
        assert!(
            seen_variants.insert(variant.clone()),
            "duplicate MsgKey variant `{variant}` generated from locale key `{key}`"
        );
        writeln!(enum_def, "    {variant} = {idx},").unwrap();
        writeln!(test_lookup, "        {key:?} => Some(MsgKey::{variant}),").unwrap();
        writeln!(test_variants, "    ({key:?}, {variant:?}),").unwrap();
    }
    assert!(
        u16::try_from(en.len()).is_ok(),
        "locale key count exceeds u16::MAX"
    );
    assert!(
        u32::try_from(text.len()).is_ok(),
        "locale table is too large"
    );
    enum_def.push_str("}\n");
    writeln!(enum_def, "const ENTRY_COUNT: usize = {};", en.len()).unwrap();
    test_lookup.push_str("        _ => None,\n    }\n}\n");
    test_variants.push_str("];\n");
    enum_def.push_str(&test_lookup);
    enum_def.push_str(&test_variants);

    packed.extend_from_slice(text.as_bytes());
    let compressed = miniz_oxide::deflate::compress_to_vec(&packed, 10);
    let roundtrip = miniz_oxide::inflate::decompress_to_vec(&compressed)
        .expect("DEFLATE round-trip verification failed");
    assert_eq!(roundtrip, packed, "DEFLATE round-trip payload mismatch");

    let output = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(output.join("locales.deflate"), &compressed).expect("write locales.deflate");
    std::fs::write(output.join("locales.rs"), enum_def).expect("write locale enum");
}
