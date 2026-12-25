//! TMDB (The Movie Database) v3 for Phoenix Player: request URLs, response
//! models, parsers, the genre table and image URLs. No I/O: the caller sends
//! the requests (with [`TmdbToken::bearer`] as the `Authorization` header) and
//! hands the bodies to the `parse_*` functions.
//!
//! The application credential is TMDB's *API Read Access Token*. It only ever
//! travels in the `Authorization` header, never in a URL, so URLs (and cache
//! keys, logs and error texts built from them) stay free of secrets.

pub mod genres;
pub mod images;
pub mod model;
pub mod urls;

pub use model::*;

/// Base of every TMDB v3 request.
pub const API_BASE: &str = "https://api.themoviedb.org/3";

/// The TMDB API Read Access Token. Its `Debug` output never shows the value.
#[derive(Clone, PartialEq, Eq)]
pub struct TmdbToken(String);

impl TmdbToken {
    /// A token from `raw` (trimmed); `None` when empty.
    #[must_use]
    pub fn new(raw: &str) -> Option<Self> {
        let t = raw.trim();
        (!t.is_empty()).then(|| Self(t.to_owned()))
    }

    /// The `Authorization` header value (`Bearer …`).
    #[must_use]
    pub fn bearer(&self) -> String {
        format!("Bearer {}", self.0)
    }
}

impl std::fmt::Debug for TmdbToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TmdbToken(***)")
    }
}

/// What a failed TMDB answer means.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TmdbError {
    /// The token was rejected (HTTP 401 or TMDB `status_code` 7 / 3).
    #[error("tmdb: token rejected")]
    Unauthorized,
    /// The resource doesn't exist (HTTP 404 or TMDB `status_code` 34).
    #[error("tmdb: not found")]
    NotFound,
    /// Too many requests (HTTP 429).
    #[error("tmdb: rate limited")]
    RateLimited,
    /// Any other HTTP failure.
    #[error("tmdb: http {0}")]
    Http(u16),
    /// The body wasn't the JSON we expected.
    #[error("tmdb: unexpected response: {0}")]
    Parse(String),
}

impl From<serde_json::Error> for TmdbError {
    fn from(e: serde_json::Error) -> Self {
        Self::Parse(e.to_string())
    }
}

#[derive(serde::Deserialize)]
struct StatusBody {
    #[serde(default)]
    status_code: Option<i64>,
    #[serde(default)]
    success: Option<bool>,
}

/// Classifies an answer by HTTP status and body: `None` for a success.
#[must_use]
pub fn classify(status: u16, body: &[u8]) -> Option<TmdbError> {
    let code = serde_json::from_slice::<StatusBody>(body)
        .ok()
        .filter(|b| b.success != Some(true))
        .and_then(|b| b.status_code);
    match (status, code) {
        (401, _) | (_, Some(3 | 7)) => Some(TmdbError::Unauthorized),
        (404, _) | (_, Some(34)) => Some(TmdbError::NotFound),
        (429, _) | (_, Some(25)) => Some(TmdbError::RateLimited),
        (s, _) if s >= 400 => Some(TmdbError::Http(s)),
        _ => None,
    }
}

/// Parses any TMDB JSON body into `T`.
///
/// # Errors
/// [`TmdbError::Parse`] when the body doesn't match.
pub fn parse<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, TmdbError> {
    Ok(serde_json::from_slice(body)?)
}

/// Parses `/tv/{id}` with appended `season/N` objects (see [`urls::tv_details`]).
///
/// # Errors
/// [`TmdbError::Parse`] when the body doesn't match.
pub fn parse_tv(body: &[u8]) -> Result<TvDetails, TmdbError> {
    let value: serde_json::Value = serde_json::from_slice(body)?;
    let mut seasons = Vec::new();
    if let Some(obj) = value.as_object() {
        for (k, v) in obj {
            if k.starts_with("season/") {
                seasons.push(serde_json::from_value::<Season>(v.clone())?);
            }
        }
    }
    let mut tv: TvDetails = serde_json::from_value(value)?;
    seasons.sort_by_key(|s| s.season_number);
    tv.season_details = seasons;
    Ok(tv)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn token_debug_is_redacted() {
        let t = TmdbToken::new("  eyJsecret  ").unwrap();
        assert_eq!(format!("{t:?}"), "TmdbToken(***)");
        assert_eq!(t.bearer(), "Bearer eyJsecret");
        assert!(TmdbToken::new("   ").is_none());
    }

    #[test]
    fn classify_unauthorized_by_status_and_code() {
        let body = br#"{"status_code":7,"status_message":"Invalid API key","success":false}"#;
        assert_eq!(classify(401, body), Some(TmdbError::Unauthorized));
        assert_eq!(classify(200, body), Some(TmdbError::Unauthorized));
        assert_eq!(classify(200, br#"{"success":true,"status_code":1}"#), None);
        assert_eq!(classify(200, br#"{"id":1}"#), None);
    }

    #[test]
    fn classify_not_found_and_limits() {
        assert_eq!(classify(404, b"{}"), Some(TmdbError::NotFound));
        assert_eq!(
            classify(200, br#"{"status_code":34,"success":false}"#),
            Some(TmdbError::NotFound)
        );
        assert_eq!(classify(429, b""), Some(TmdbError::RateLimited));
        assert_eq!(classify(503, b""), Some(TmdbError::Http(503)));
    }
}
