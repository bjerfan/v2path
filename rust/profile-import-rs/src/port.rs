//! The Rust port of `profile_import.py`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

/// Port of `clipboard_links` (`profile_import.py:8`).
pub fn clipboard_links(text: String) -> Result<Vec<String>, String> {
    let mut seen = std::collections::HashSet::new();
    let schemes = [
        "vless://",
        "vmess://",
        "trojan://",
        "hysteria2://",
        "hy2://",
    ];
    Ok(text
        .split([
            '\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
        ])
        .map(|s| {
            s.trim_matches(|c: char| c.is_whitespace() || c == '\x1f')
                .trim_start_matches('\u{feff}')
        })
        .filter(|s| {
            schemes.iter().any(|prefix| {
                s.get(..prefix.len())
                    .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
            })
        })
        .filter(|s| seen.insert(*s))
        .map(str::to_owned)
        .collect())
}

#[test]
fn preserves_order_case_and_unicode() {
    let raw = "  HY2://a#🇩🇪\r\nvmess://b\u{2028}HY2://a#🇩🇪\nhttps://test";
    assert_eq!(
        clipboard_links(raw.into()),
        Ok(vec!["HY2://a#🇩🇪".into(), "vmess://b".into()])
    );
}
