//! Web addresses typed by hand.

use std::borrow::Cow;

/// Puts `https://` in front of an address typed without a scheme, the way a
/// browser does (`addon.example/manifest.json` → `https://addon.example/manifest.json`).
///
/// Anything that already names a scheme (`http://`, `https://`, `stremio://`)
/// comes back unchanged, as does an empty string. Leading and trailing spaces
/// are removed. Validation is the caller's job.
pub fn assume_https(raw: &str) -> Cow<'_, str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains("://") {
        return Cow::Borrowed(trimmed);
    }
    // `//host/path` (scheme-relative) keeps its slashes.
    let rest = trimmed.strip_prefix("//").unwrap_or(trimmed);
    Cow::Owned(format!("https://{rest}"))
}

#[cfg(test)]
mod tests {
    use super::assume_https;

    #[test]
    fn adds_https_to_a_bare_address() {
        assert_eq!(
            assume_https("addon.example.test/manifest.json"),
            "https://addon.example.test/manifest.json"
        );
        assert_eq!(
            assume_https("  addon.example.test  "),
            "https://addon.example.test"
        );
        assert_eq!(
            assume_https("//addon.example.test"),
            "https://addon.example.test"
        );
        assert_eq!(assume_https("localhost:7000"), "https://localhost:7000");
    }

    #[test]
    fn keeps_an_address_that_names_its_scheme() {
        for s in [
            "https://addon.example.test",
            "http://addon.example.test",
            "HTTPS://addon.example.test",
            "stremio://addon.example.test/manifest.json",
        ] {
            assert_eq!(assume_https(s), s);
        }
        assert_eq!(assume_https("   "), "");
    }
}
