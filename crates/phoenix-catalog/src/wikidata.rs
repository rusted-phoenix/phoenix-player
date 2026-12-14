//! Wikidata (`query.wikidata.org`, keyless SPARQL) lookups for title themes:
//! fine genres (`P136`) and main subjects (`P921`) by IMDb id (`P345`), and
//! the best-known titles with a given theme. See `themes.rs`.
//!
//! Every lookup is best effort: a failure or timeout yields nothing and "More
//! Like This" falls back to the word list and catalog metadata. Answers are
//! cached for a week (themes of a title rarely change).

use crate::CatalogError;
use crate::cache::{HostCooldown, ResponseCache};
use crate::cinemeta::fetch_cached_request;
use crate::themes::Facet;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::task::JoinHandle;

/// Wikidata's public SPARQL endpoint.
const ENDPOINT: &str = "https://query.wikidata.org/sparql";
/// Wikidata asks clients for a descriptive user agent with a contact URL.
const USER_AGENT: &str = concat!(
    "PhoenixPlayer/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/rusted-phoenix/phoenix-player)"
);
/// How long answers are cached.
const TTL: Duration = Duration::from_secs(7 * 24 * 3600);
/// Per-request timeout. Generous: a slow answer still lands in the cache for
/// next time, while the rail itself waits at most [`BUDGET`].
const TIMEOUT: Duration = Duration::from_secs(25);
/// How long "More Like This" waits for each Wikidata step. Answers usually
/// take 0.2–1 s, but cold queries sometimes take ~10 s; those finish in the
/// background and are cached for the next visit.
pub(crate) const BUDGET: Duration = Duration::from_secs(2);
/// Most titles one theme search returns (best known first).
pub(crate) const THEME_TITLES_LIMIT: usize = 30;
/// Most IMDb ids per facets batch.
const MAX_BATCH: usize = 300;

/// Wikidata item types of movies.
const FILM_TYPES: &[&str] = &["Q11424", "Q24869", "Q202866"];
/// Wikidata item types of series.
const SERIES_TYPES: &[&str] = &[
    "Q5398426",
    "Q1259759",
    "Q581714",
    "Q526877",
    "Q117467246",
    "Q63952888",
];

#[derive(Debug, Deserialize)]
struct SparqlResponse {
    results: SparqlResults,
}

#[derive(Debug, Deserialize)]
struct SparqlResults {
    #[serde(default)]
    bindings: Vec<HashMap<String, SparqlValue>>,
}

#[derive(Debug, Deserialize)]
struct SparqlValue {
    value: String,
}

/// `Q…` id of a Wikidata entity URI, if it is one.
fn qid_of(uri: &str) -> Option<&str> {
    let id = uri.rsplit('/').next()?;
    is_qid(id).then_some(id)
}

fn is_qid(s: &str) -> bool {
    s.len() > 1 && s.len() <= 12 && s.starts_with('Q') && s[1..].bytes().all(|b| b.is_ascii_digit())
}

fn bindings(body: &[u8]) -> Result<Vec<HashMap<String, SparqlValue>>, CatalogError> {
    let parsed: SparqlResponse = serde_json::from_slice(body)?;
    Ok(parsed.results.bindings)
}

/// Fine genres and main subjects of the title with IMDb id `imdb_id`.
pub(crate) fn facets_query(imdb_id: &str) -> Option<String> {
    crate::is_valid_imdb_id(imdb_id).then(|| {
        format!(
            "SELECT ?p ?x ?l WHERE {{ ?item wdt:P345 \"{imdb_id}\" . \
             {{ ?item wdt:P136 ?x . BIND(\"g\" AS ?p) }} UNION \
             {{ ?item wdt:P921 ?x . BIND(\"s\" AS ?p) }} \
             OPTIONAL {{ ?x rdfs:label ?l . FILTER(LANG(?l) = \"en\") }} }}"
        )
    })
}

/// Parses a [`facets_query`] answer; duplicate ids are dropped.
pub(crate) fn parse_facets(body: &[u8]) -> Result<Vec<Facet>, CatalogError> {
    let mut out: Vec<Facet> = Vec::new();
    for b in bindings(body)? {
        let Some(qid) = b.get("x").and_then(|v| qid_of(&v.value)) else {
            continue;
        };
        if out.iter().any(|f| f.qid == qid) {
            continue;
        }
        out.push(Facet {
            qid: qid.to_owned(),
            label: b.get("l").map(|v| v.value.clone()),
            genre: b.get("p").is_some_and(|v| v.value == "g"),
        });
    }
    Ok(out)
}

/// The best-known titles (most Wikipedia articles) of `kind` ("movie" or
/// "series") with any of `qids` as genre or subject. `None` when no id is valid.
pub(crate) fn titles_query(qids: &[String], kind: &str) -> Option<String> {
    let values: Vec<String> = qids
        .iter()
        .filter(|q| is_qid(q))
        .map(|q| format!("wd:{q}"))
        .collect();
    if values.is_empty() {
        return None;
    }
    let types = if kind == "movie" {
        FILM_TYPES
    } else {
        SERIES_TYPES
    };
    let types: Vec<String> = types.iter().map(|t| format!("wd:{t}")).collect();
    Some(format!(
        "SELECT ?imdb (MAX(?n) AS ?links) WHERE {{ VALUES ?x {{ {} }} VALUES ?t {{ {} }} \
         ?item wdt:P136|wdt:P921 ?x ; wdt:P31 ?t ; wdt:P345 ?imdb ; wikibase:sitelinks ?n . }} \
         GROUP BY ?imdb ORDER BY DESC(?links) LIMIT {THEME_TITLES_LIMIT}",
        values.join(" "),
        types.join(" ")
    ))
}

/// Parses a [`titles_query`] answer: IMDb ids, best known first.
pub(crate) fn parse_titles(body: &[u8]) -> Result<Vec<String>, CatalogError> {
    let mut out: Vec<String> = Vec::new();
    for b in bindings(body)? {
        if let Some(id) = b.get("imdb").map(|v| v.value.trim())
            && crate::is_valid_imdb_id(id)
            && !out.iter().any(|o| o == id)
        {
            out.push(id.to_owned());
        }
    }
    Ok(out)
}

/// Genre and subject ids of every title in `imdb_ids` (invalid ids skipped).
pub(crate) fn batch_query(imdb_ids: &[String]) -> Option<String> {
    let values: Vec<String> = imdb_ids
        .iter()
        .filter(|id| crate::is_valid_imdb_id(id))
        .take(MAX_BATCH)
        .map(|id| format!("\"{id}\""))
        .collect();
    if values.is_empty() {
        return None;
    }
    Some(format!(
        "SELECT ?imdb ?x WHERE {{ VALUES ?imdb {{ {} }} ?item wdt:P345 ?imdb ; wdt:P136|wdt:P921 ?x . }}",
        values.join(" ")
    ))
}

/// Parses a [`batch_query`] answer into IMDb id → Wikidata ids.
pub(crate) fn parse_batch(body: &[u8]) -> Result<HashMap<String, Vec<String>>, CatalogError> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for b in bindings(body)? {
        let (Some(id), Some(qid)) = (
            b.get("imdb").map(|v| v.value.trim().to_owned()),
            b.get("x").and_then(|v| qid_of(&v.value)),
        ) else {
            continue;
        };
        let list = out.entry(id).or_default();
        if !list.iter().any(|q| q == qid) {
            list.push(qid.to_owned());
        }
    }
    Ok(out)
}

/// Runs `query` as a cached GET (short queries, shared cache entries).
async fn get(
    http: &reqwest::Client,
    cache: &ResponseCache,
    cooldown: &HostCooldown,
    query: &str,
) -> Result<Arc<[u8]>, CatalogError> {
    let url = url::Url::parse_with_params(ENDPOINT, &[("format", "json"), ("query", query)])
        .map_err(|e| CatalogError::Upstream(e.to_string()))?;
    let url = url.as_str();
    fetch_cached_request(cache, cooldown, url, url, TTL, Some(TIMEOUT), || {
        http.get(url)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::ACCEPT, "application/sparql-results+json")
    })
    .await
}

/// Shared handles a background Wikidata lookup needs.
#[derive(Clone)]
pub(crate) struct Ctx {
    /// HTTP client.
    pub http: reqwest::Client,
    /// Response cache (memory + disk).
    pub cache: Arc<ResponseCache>,
    /// Per-host rate-limit cooldowns.
    pub cooldown: Arc<HostCooldown>,
}

/// Waits for a background lookup until `deadline`; `None` when it is not done
/// (or failed). A slower one keeps running and fills the cache, so the next
/// request for the same title has it.
pub(crate) async fn wait_until<T>(
    handle: JoinHandle<Option<T>>,
    deadline: tokio::time::Instant,
) -> Option<T> {
    match tokio::time::timeout_at(deadline, handle).await {
        Ok(Ok(v)) => v,
        Ok(Err(_)) => None,
        Err(_) => {
            tracing::debug!("wikidata: over budget, continuing without (answer cached later)");
            None
        }
    }
}

/// Starts looking up the seed's Wikidata facets (empty when Wikidata doesn't
/// know the title or fails).
pub(crate) fn spawn_seed_facets(ctx: Ctx, imdb_id: String) -> JoinHandle<Option<Vec<Facet>>> {
    tokio::spawn(async move {
        let q = facets_query(&imdb_id)?;
        match get(&ctx.http, &ctx.cache, &ctx.cooldown, &q)
            .await
            .and_then(|b| parse_facets(&b))
        {
            Ok(f) => Some(f),
            Err(e) => {
                tracing::debug!(%imdb_id, error = %e, "wikidata: facets failed");
                None
            }
        }
    })
}

/// Starts looking up the best-known titles of `kind` with a theme (`qids`),
/// as IMDb ids (empty on failure).
pub(crate) fn spawn_titles_with(
    ctx: Ctx,
    qids: Vec<String>,
    kind: &'static str,
) -> JoinHandle<Option<Vec<String>>> {
    tokio::spawn(async move {
        let q = titles_query(&qids, kind)?;
        match get(&ctx.http, &ctx.cache, &ctx.cooldown, &q)
            .await
            .and_then(|b| parse_titles(&b))
        {
            Ok(ids) => Some(ids),
            Err(e) => {
                tracing::debug!(?qids, error = %e, "wikidata: theme titles failed");
                None
            }
        }
    })
}

/// How long a title's themes are remembered (they rarely change).
const FACET_TTL_SECS: i64 = 30 * 24 * 3600;
/// Most titles remembered (≈ 60 bytes each on disk).
const FACET_MAX_ENTRIES: usize = 30_000;
/// File name of the theme store inside the catalog disk cache folder (not a
/// `.cache` file, so the response-cache pruning leaves it alone).
const FACET_FILE: &str = "wikidata_themes.json";

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

#[derive(Debug, Default)]
struct FacetMap {
    loaded: bool,
    /// IMDb id → (fetched at, Wikidata ids); an empty list means "none".
    map: HashMap<String, (i64, Vec<String>)>,
}

/// Every title's Wikidata ids, remembered per title (memory + one JSON file),
/// so a title seen once is never asked about again for a month, whatever
/// other titles share its rail.
#[derive(Debug)]
pub(crate) struct FacetStore {
    inner: Mutex<FacetMap>,
    path: Option<PathBuf>,
}

impl FacetStore {
    /// A store saved in `dir` (memory only when `None`).
    pub(crate) fn new(dir: Option<&Path>) -> Self {
        Self {
            inner: Mutex::new(FacetMap::default()),
            path: dir.map(|d| d.join(FACET_FILE)),
        }
    }

    /// Reads the file once (off the async threads).
    async fn ensure_loaded(&self) {
        if self.inner.lock().map_or(true, |g| g.loaded) {
            return;
        }
        let path = self.path.clone();
        let read = tokio::task::spawn_blocking(move || {
            let bytes = std::fs::read(path?).ok()?;
            serde_json::from_slice::<HashMap<String, (i64, Vec<String>)>>(&bytes).ok()
        })
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
        if let Ok(mut g) = self.inner.lock()
            && !g.loaded
        {
            g.loaded = true;
            let now = now_secs();
            for (id, entry) in read {
                if now - entry.0 < FACET_TTL_SECS {
                    g.map.entry(id).or_insert(entry);
                }
            }
        }
    }

    /// Known ids among `ids` (fresh entries only) and the ones still to fetch.
    fn split(&self, ids: &[String]) -> (HashMap<String, Vec<String>>, Vec<String>) {
        let now = now_secs();
        let mut known = HashMap::new();
        let mut missing = Vec::new();
        let Ok(g) = self.inner.lock() else {
            return (known, ids.to_vec());
        };
        for id in ids {
            match g.map.get(id) {
                Some((at, qids)) if now - at < FACET_TTL_SECS => {
                    known.insert(id.clone(), qids.clone());
                }
                _ => missing.push(id.clone()),
            }
        }
        (known, missing)
    }

    /// Remembers an answer for `asked` (ids without facets are stored as empty)
    /// and writes the file in the background.
    fn remember(&self, asked: &[String], found: &HashMap<String, Vec<String>>) {
        let now = now_secs();
        let snapshot = {
            let Ok(mut g) = self.inner.lock() else { return };
            for id in asked {
                let qids = found.get(id).cloned().unwrap_or_default();
                g.map.insert(id.clone(), (now, qids));
            }
            if g.map.len() > FACET_MAX_ENTRIES {
                let mut ages: Vec<(i64, String)> =
                    g.map.iter().map(|(k, (at, _))| (*at, k.clone())).collect();
                ages.sort_unstable();
                let drop_n = g.map.len() - FACET_MAX_ENTRIES * 3 / 4;
                for (_, k) in ages.into_iter().take(drop_n) {
                    g.map.remove(&k);
                }
            }
            if self.path.is_none() {
                return;
            }
            serde_json::to_vec(&g.map).ok()
        };
        if let (Some(path), Some(bytes)) = (self.path.clone(), snapshot) {
            tokio::task::spawn_blocking(move || {
                let tmp = path.with_extension("json.part");
                if std::fs::write(&tmp, &bytes).is_ok() {
                    let _ = std::fs::rename(&tmp, &path);
                }
            });
        }
    }
}

/// Starts getting the genre and subject ids of `ids`: remembered ones at once,
/// the rest in one POST (the id list is too long for a URL). The answer is
/// remembered even when the caller stopped waiting.
pub(crate) fn spawn_facets_of(
    ctx: Ctx,
    store: Arc<FacetStore>,
    mut ids: Vec<String>,
) -> JoinHandle<Option<HashMap<String, Vec<String>>>> {
    tokio::spawn(async move {
        ids.sort_unstable();
        ids.dedup();
        store.ensure_loaded().await;
        let (mut known, missing) = store.split(&ids);
        for chunk in missing.chunks(MAX_BATCH) {
            let Some(q) = batch_query(chunk) else {
                continue;
            };
            let body = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("format", "json")
                .append_pair("query", &q)
                .finish();
            let http = &ctx.http;
            let res = async {
                if let Some(h) = HostCooldown::host_key(ENDPOINT)
                    && ctx.cooldown.remaining_secs(&h).is_some()
                {
                    return Err(CatalogError::Upstream("wikidata: cooling down".into()));
                }
                let resp = http
                    .post(ENDPOINT)
                    .timeout(TIMEOUT)
                    .header(reqwest::header::USER_AGENT, USER_AGENT)
                    .header(reqwest::header::ACCEPT, "application/sparql-results+json")
                    .header(
                        reqwest::header::CONTENT_TYPE,
                        "application/x-www-form-urlencoded",
                    )
                    .body(body)
                    .send()
                    .await?;
                if let Some(h) = HostCooldown::host_key(ENDPOINT) {
                    let retry = resp
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok());
                    ctx.cooldown.record_http_status(&h, resp.status(), retry);
                }
                let resp = resp.error_for_status()?;
                let bytes = crate::read_bounded_bytes(resp, crate::MAX_HTTP_BODY_BYTES).await?;
                parse_batch(&bytes)
            }
            .await;
            match res {
                Ok(found) => {
                    store.remember(chunk, &found);
                    known.extend(found);
                }
                Err(e) => {
                    tracing::debug!(n = chunk.len(), error = %e, "wikidata: batch facets failed");
                    return None;
                }
            }
        }
        Some(known)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const FACETS: &str = include_str!("../tests/fixtures/wikidata_facets.json");
    const TITLES: &str = include_str!("../tests/fixtures/wikidata_titles.json");
    const BATCH: &str = include_str!("../tests/fixtures/wikidata_batch.json");

    #[test]
    fn queries_only_take_valid_ids() {
        assert!(facets_query("tt0110148").is_some());
        assert!(facets_query("tt1\" } DELETE {").is_none());
        assert!(titles_query(&["Q2137852".into(), "x\"".into()], "movie").is_some());
        assert!(titles_query(&["bad".into()], "movie").is_none());
        let q = batch_query(&["tt1".into(), "nope".into()]).unwrap();
        assert!(q.contains("\"tt1\"") && !q.contains("nope"));
        assert!(batch_query(&[]).is_none());
        // Series searches use series item types, movies film types.
        assert!(
            titles_query(&["Q1".into()], "series")
                .unwrap()
                .contains("wd:Q5398426")
        );
        assert!(
            titles_query(&["Q1".into()], "movie")
                .unwrap()
                .contains("wd:Q11424")
        );
    }

    #[test]
    fn parses_real_facets_answer() {
        let facets = parse_facets(FACETS.as_bytes()).unwrap();
        let vampire = facets.iter().find(|f| f.qid == "Q2137852").unwrap();
        assert!(vampire.genre);
        assert_eq!(vampire.label.as_deref(), Some("vampire film"));
        assert!(facets.iter().any(|f| !f.genre && f.qid == "Q46721"));
    }

    #[test]
    fn parses_real_titles_answer_best_known_first() {
        let ids = parse_titles(TITLES.as_bytes()).unwrap();
        assert!(ids.len() >= 10);
        assert!(ids.iter().all(|id| crate::is_valid_imdb_id(id)));
    }

    #[test]
    fn parses_real_batch_answer() {
        let map = parse_batch(BATCH.as_bytes()).unwrap();
        assert!(map.len() >= 2);
        assert!(map.values().all(|qs| qs.iter().all(|q| is_qid(q))));
    }

    #[tokio::test]
    async fn facet_store_remembers_answers_and_misses_and_survives_restart() {
        let dir = std::env::temp_dir().join(format!("phoenix-facets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = FacetStore::new(Some(&dir));
        store.ensure_loaded().await;
        let ids: Vec<String> = vec!["tt1".into(), "tt2".into()];
        let (known, missing) = store.split(&ids);
        assert!(known.is_empty() && missing == ids);

        let mut found = HashMap::new();
        found.insert("tt1".to_owned(), vec!["Q2137852".to_owned()]);
        store.remember(&ids, &found);
        let (known, missing) = store.split(&ids);
        assert!(
            missing.is_empty(),
            "a title without themes is remembered too"
        );
        assert_eq!(known["tt1"], ["Q2137852"]);
        assert!(known["tt2"].is_empty());

        // Written in the background; a new store reads it back.
        let file = dir.join(FACET_FILE);
        for _ in 0..100 {
            if file.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let again = FacetStore::new(Some(&dir));
        again.ensure_loaded().await;
        let (known, missing) = again.split(&ids);
        assert!(missing.is_empty());
        assert_eq!(known["tt1"], ["Q2137852"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
