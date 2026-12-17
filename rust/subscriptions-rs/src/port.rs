//! The Rust port of `subscriptions.py`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

/// Port of `decode_feed` (`subscriptions.py:35`).
pub fn decode_feed(raw: serde_json::Value) -> Result<serde_json::Value, String> {
    // The bridge resolves dotted exception types only from loaded Python modules.
    #[cfg(feature = "python-module")]
    pyo3::Python::attach(|py| py.import("binascii").map(|_| ())).map_err(|e| e.to_string())?;
    let Some(encoded) = raw.get("$bytes") else {
        return Err(if raw.is_null() || raw.is_number() || raw.is_boolean() {
            "TypeError: object has no len()"
        } else {
            "AttributeError: object has no attribute 'decode'"
        }
        .into());
    };
    let bytes: Vec<u8> =
        serde_json::from_value(encoded.clone()).map_err(|_| "ValueError: invalid bytes")?;
    decode(&bytes).map(serde_json::Value::from)
}

use base64::{Engine, engine::general_purpose::STANDARD};
use v2path_links as links;

pub fn decode(bytes: &[u8]) -> Result<Vec<String>, String> {
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("ValueError: Subscription too large".into());
    }
    let parse = |b: &[u8]| {
        let text = std::str::from_utf8(b).map_err(|_| "UnicodeDecodeError: invalid UTF-8")?;
        links::clipboard_links(text.trim_start_matches('\u{feff}').to_owned())
    };
    let mut list = parse(bytes)?;
    if list.is_empty() {
        let mut s: String = std::str::from_utf8(bytes)
            .map_err(|_| "UnicodeDecodeError: invalid UTF-8")?
            .trim_start_matches('\u{feff}')
            .split_whitespace()
            .collect();
        if !s.is_ascii() {
            return Err("UnicodeEncodeError: expected ASCII".into());
        }
        s = s.replace('-', "+").replace('_', "/");
        s.push_str(&"=".repeat((4 - s.len() % 4) % 4));
        list = parse(
            &STANDARD
                .decode(s)
                .map_err(|_| "binascii.Error: invalid base64")?,
        )?;
    }
    if !(1..=1000).contains(&list.len()) {
        return Err("ValueError: No supported profiles or too many profiles".into());
    }
    Ok(list)
}

#[test]
fn feeds() {
    let raw = b"hy2://demo@test\nhy2://demo@test";
    assert_eq!(
        decode(STANDARD.encode(raw).as_bytes()),
        Ok(vec!["hy2://demo@test".into()])
    );
    assert!(decode(b"").is_err());
}
