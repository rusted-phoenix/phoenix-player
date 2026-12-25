//! Image URLs on TMDB's image server (fixed base, as TMDB documents it).

/// Base of every image URL.
pub const IMAGE_BASE: &str = "https://image.tmdb.org/t/p/";

fn url(size: &str, path: Option<&str>) -> Option<String> {
    let p = path?.trim();
    (p.starts_with('/') && p.len() > 1 && !p.contains(".."))
        .then(|| format!("{IMAGE_BASE}{size}{p}"))
}

/// Poster for details and large cards (`w500`).
#[must_use]
pub fn poster(path: Option<&str>) -> Option<String> {
    url("w500", path)
}

/// Wide background art (`w1280`).
#[must_use]
pub fn backdrop(path: Option<&str>) -> Option<String> {
    url("w1280", path)
}

/// Episode still (`w300`).
#[must_use]
pub fn still(path: Option<&str>) -> Option<String> {
    url("w300", path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_sized_urls_and_rejects_bad_paths() {
        assert_eq!(
            poster(Some("/abc.jpg")).as_deref(),
            Some("https://image.tmdb.org/t/p/w500/abc.jpg")
        );
        assert_eq!(
            backdrop(Some("/b.jpg")).as_deref(),
            Some("https://image.tmdb.org/t/p/w1280/b.jpg")
        );
        assert_eq!(poster(None), None);
        assert_eq!(poster(Some("")), None);
        assert_eq!(poster(Some("http://x/y.jpg")), None);
        assert_eq!(poster(Some("/../x.jpg")), None);
    }
}
