//! Wikidata (`query.wikidata.org`, keyless SPARQL) lookups for title themes:
//! fine genres (`P136`), main subjects (`P921`) and the media franchise
//! (`P8345`) by IMDb id (`P345`), how many Wikipedias write about a title (how
//! well known it is), and the best-known titles with a given theme. See `themes.rs` and `facts.rs`.
//!
//! Speed: every title's themes live in a [`FacetStore`] (memory + one JSON
//! file, 30 days), filled in batches: ahead of time for titles the user is
//! looking at ([`prefetch`]) and in the background for "More Like This"
//! candidates. Names of Wikidata ids are fetched separately (inline they make
//! a batch 3–5× slower) and kept for good. Theme lists are cached for a week.
//!
//! Every lookup is best effort: a failure or timeout yields nothing and "More
//! Like This" falls back to the word list and catalog metadata.

use crate::CatalogError;
use crate::bundle::Bundle;
use crate::cache::{HostCooldown, ResponseCache};
use crate::cinemeta::fetch_cached_request;
use crate::themes::{self, Facet};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

/// Wikidata's public SPARQL endpoint.
const ENDPOINT: &str = "https://query.wikidata.org/sparql";
/// Wikidata asks clients for a descriptive user agent with a contact URL.
pub(crate) const USER_AGENT: &str = concat!(
    "PhoenixPlayer/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/rusted-phoenix/phoenix-player)"
);
/// How long theme lists are cached.
const LIST_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
/// Per-request timeout. Generous: a slow answer still lands in the cache for
/// next time, while the rail itself waits at most [`BUDGET`].
const TIMEOUT: Duration = Duration::from_secs(25);
/// How long "More Like This" waits for a Wikidata step it needs (the open
/// title's themes, theme lists). Answers usually take 0.2–1 s, but cold
/// queries sometimes take ~10 s; those finish in the background.
pub(crate) const BUDGET: Duration = Duration::from_secs(2);
/// Most titles one theme search returns (best known first).
pub(crate) const THEME_TITLES_LIMIT: usize = 100;
/// Titles of a list worth knowing the themes of ahead of time.
const PREFETCHED_TITLES: usize = 30;
/// Titles about something that are known without asking from which Wikidata
/// isn't asked for its list: they are its best-known ones already.
const ENOUGH_TITLES: usize = 20;
/// Most IMDb ids per facets batch (~1 s for 100 cold).
pub(crate) const MAX_BATCH: usize = 150;
/// Most Wikidata ids per names batch.
const MAX_LABEL_BATCH: usize = 300;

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

/// What Wikidata says about one title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TitleFacts {
    /// Its fine genres and main subjects.
    pub facets: Vec<Facet>,
    /// Wikidata ids of the media franchises it belongs to ("Breaking Bad" for
    /// Better Call Saul).
    pub franchises: Vec<String>,
    /// How many Wikipedia editions have an article about it; `None` when an
    /// older version stored the title without asking.
    pub editions: Option<u32>,
}

impl TitleFacts {
    /// Adds the genre, subject or franchise `qid` (by the letter `kind`) once.
    fn add(&mut self, kind: &str, qid: &str, label: Option<String>) {
        if kind == "f" {
            if !self.franchises.iter().any(|f| f == qid) {
                self.franchises.push(qid.to_owned());
            }
        } else if !self.facets.iter().any(|f| f.qid == qid) {
            self.facets.push(Facet {
                qid: qid.to_owned(),
                label,
                genre: kind == "g",
            });
        }
    }
}

/// Reads one row of an answer into `facts`: `?p` says whether `?x` is a genre
/// (`"g"`), a subject (`"s"`), a franchise (`"f"`) or the number of Wikipedia
/// editions (`"n"`).
fn read_fact(facts: &mut TitleFacts, row: &HashMap<String, SparqlValue>, label: Option<String>) {
    let (Some(kind), Some(x)) = (row.get("p"), row.get("x")) else {
        return;
    };
    if kind.value == "n" {
        facts.editions = x.value.trim().parse().ok().max(facts.editions);
    } else if let Some(qid) = qid_of(&x.value) {
        facts.add(&kind.value, qid, label);
    }
}

/// Fine genres, main subjects, franchises and Wikipedia editions of one title,
/// with the English names (for one title they cost little; see [`batch_query`] for
/// many).
pub(crate) fn facets_query(imdb_id: &str) -> Option<String> {
    crate::is_valid_imdb_id(imdb_id).then(|| {
        format!(
            "SELECT ?p ?x ?l WHERE {{ ?item wdt:P345 \"{imdb_id}\" . \
             {{ ?item wdt:P136 ?x . BIND(\"g\" AS ?p) }} UNION \
             {{ ?item wdt:P921 ?x . BIND(\"s\" AS ?p) }} UNION \
             {{ ?item wdt:P8345 ?x . BIND(\"f\" AS ?p) }} UNION \
             {{ ?item wikibase:sitelinks ?x . BIND(\"n\" AS ?p) }} \
             OPTIONAL {{ ?x rdfs:label ?l . FILTER(LANG(?l) = \"en\") }} }}"
        )
    })
}

/// Parses a [`facets_query`] answer; duplicate ids are dropped.
pub(crate) fn parse_facets(body: &[u8]) -> Result<TitleFacts, CatalogError> {
    let mut out = TitleFacts::default();
    for b in bindings(body)? {
        let label = b.get("l").map(|v| v.value.clone());
        read_fact(&mut out, &b, label);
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

/// Genres, subjects, franchises and Wikipedia editions of every title in
/// `imdb_ids` (invalid ids skipped); no names, which would make it several times slower.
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
        "SELECT ?imdb ?p ?x WHERE {{ VALUES ?imdb {{ {} }} ?item wdt:P345 ?imdb . \
         {{ ?item wdt:P136 ?x . BIND(\"g\" AS ?p) }} UNION \
         {{ ?item wdt:P921 ?x . BIND(\"s\" AS ?p) }} UNION \
         {{ ?item wdt:P8345 ?x . BIND(\"f\" AS ?p) }} UNION \
         {{ ?item wikibase:sitelinks ?x . BIND(\"n\" AS ?p) }} }}",
        values.join(" ")
    ))
}

/// Parses a [`batch_query`] answer into IMDb id → facts without names.
pub(crate) fn parse_batch(body: &[u8]) -> Result<HashMap<String, TitleFacts>, CatalogError> {
    let mut out: HashMap<String, TitleFacts> = HashMap::new();
    for b in bindings(body)? {
        if let Some(id) = b.get("imdb") {
            read_fact(out.entry(id.value.trim().to_owned()).or_default(), &b, None);
        }
    }
    Ok(out)
}

/// English names of Wikidata ids (invalid ids skipped).
pub(crate) fn labels_query(qids: &[String]) -> Option<String> {
    let values: Vec<String> = qids
        .iter()
        .filter(|q| is_qid(q))
        .take(MAX_LABEL_BATCH)
        .map(|q| format!("wd:{q}"))
        .collect();
    if values.is_empty() {
        return None;
    }
    Some(format!(
        "SELECT ?x ?l WHERE {{ VALUES ?x {{ {} }} ?x rdfs:label ?l . FILTER(LANG(?l) = \"en\") }}",
        values.join(" ")
    ))
}

/// Parses a [`labels_query`] answer into Wikidata id → name.
pub(crate) fn parse_labels(body: &[u8]) -> Result<HashMap<String, String>, CatalogError> {
    let mut out = HashMap::new();
    for b in bindings(body)? {
        if let (Some(qid), Some(l)) = (b.get("x").and_then(|v| qid_of(&v.value)), b.get("l")) {
            out.insert(qid.to_owned(), l.value.clone());
        }
    }
    Ok(out)
}

/// Shared handles a background Wikidata lookup needs.
#[derive(Clone)]
pub(crate) struct Ctx {
    /// HTTP client.
    pub http: reqwest::Client,
    /// Response cache (memory + disk), for theme lists.
    pub cache: Arc<ResponseCache>,
    /// Per-host rate-limit cooldowns.
    pub cooldown: Arc<HostCooldown>,
    /// Every title's themes.
    pub store: Arc<FacetStore>,
}

/// Requests started (tests check that private features never ask).
#[cfg(test)]
pub(crate) static REQUESTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Wikidata's host, as cooldowns key it.
#[cfg(test)]
pub(crate) fn host() -> Option<String> {
    HostCooldown::host_key(ENDPOINT)
}

/// Runs `query` as a POST (uncached: the [`FacetStore`] keeps the answers).
async fn post(ctx: &Ctx, query: &str) -> Result<Arc<[u8]>, CatalogError> {
    #[cfg(test)]
    REQUESTS.fetch_add(1, Ordering::SeqCst);
    let host = HostCooldown::host_key(ENDPOINT);
    if let Some(ref h) = host
        && let Some(rem) = ctx.cooldown.remaining_secs(h)
    {
        return Err(CatalogError::Upstream(format!(
            "{h}: rate-limited (cooldown {rem}s)"
        )));
    }
    let body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("format", "json")
        .append_pair("query", query)
        .finish();
    let resp = ctx
        .http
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
    if let Some(ref h) = host {
        let retry = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok());
        ctx.cooldown.record_http_status(h, resp.status(), retry);
    }
    let resp = resp.error_for_status()?;
    crate::read_bounded_bytes(resp, crate::MAX_HTTP_BODY_BYTES).await
}

fn get_url(query: &str) -> Result<url::Url, CatalogError> {
    url::Url::parse_with_params(ENDPOINT, &[("format", "json"), ("query", query)])
        .map_err(|e| CatalogError::Upstream(e.to_string()))
}

/// Runs `query` as a cached GET (short queries, shared cache entries) and reads
/// the answer with `parse`.
async fn get<T>(
    ctx: &Ctx,
    query: &str,
    parse: impl Fn(&[u8]) -> Result<T, CatalogError>,
) -> Result<T, CatalogError> {
    #[cfg(test)]
    REQUESTS.fetch_add(1, Ordering::SeqCst);
    let url = get_url(query)?;
    let url = url.as_str();
    fetch_cached_request(
        &ctx.cache,
        &ctx.cooldown,
        url,
        url,
        LIST_TTL,
        Some(TIMEOUT),
        parse,
        || {
            ctx.http
                .get(url)
                .header(reqwest::header::USER_AGENT, USER_AGENT)
                .header(reqwest::header::ACCEPT, "application/sparql-results+json")
        },
    )
    .await
}

// ---------------------------------------------------------------------------
// Per-title store
// ---------------------------------------------------------------------------

/// How long a title's themes are remembered (they rarely change).
const FACET_TTL_SECS: i64 = 30 * 24 * 3600;
/// Most titles remembered (≈ 60 bytes each on disk).
const FACET_MAX_ENTRIES: usize = 30_000;
/// Most Wikidata names remembered.
const LABEL_MAX_ENTRIES: usize = 50_000;
/// File name of the store inside the catalog disk cache folder (not a
/// `.cache` file, so the response-cache pruning leaves it alone).
const FACET_FILE: &str = "wikidata_themes.json";
/// Changes are written at most this often (batches arrive in bursts while
/// browsing; one write covers them all).
const SAVE_DELAY: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_millis(500)
};

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Facts as stored: `"g:Q123"` (genre), `"s:Q456"` (subject), `"f:Q789"`
/// (franchise), `"n:57"` (Wikipedia editions).
/// Whether a stored entry says how many Wikipedias write about the title, which
/// older versions didn't ask.
fn has_editions(stored: &[String]) -> bool {
    stored.iter().any(|s| s.starts_with("n:"))
}

fn encode(facts: &TitleFacts) -> Vec<String> {
    facts
        .facets
        .iter()
        .map(|f| format!("{}:{}", if f.genre { 'g' } else { 's' }, f.qid))
        .chain(facts.franchises.iter().map(|q| format!("f:{q}")))
        .chain([format!("n:{}", facts.editions.unwrap_or(0))])
        .collect()
}

fn decode(
    stored: &[String],
    labels: &HashMap<String, String>,
    bundle: Option<&Bundle>,
) -> TitleFacts {
    let mut facts = TitleFacts::default();
    for (kind, value) in stored.iter().filter_map(|s| s.split_once(':')) {
        if kind == "n" {
            facts.editions = value.parse().ok();
        } else if is_qid(value) {
            let label = labels
                .get(value)
                .cloned()
                .or_else(|| Some(bundle?.name(value)?.to_owned()))
                .filter(|l| !l.is_empty());
            facts.add(kind, value, label);
        }
    }
    facts
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct DiskFacets {
    /// IMDb id → (fetched at, encoded facts).
    #[serde(default)]
    titles: HashMap<String, (i64, Vec<String>)>,
    /// Wikidata id → English name (empty: Wikidata has none).
    #[serde(default)]
    labels: HashMap<String, String>,
}

#[derive(Debug, Default)]
struct FacetMap {
    loaded: bool,
    data: DiskFacets,
    /// Ids a running batch is fetching.
    in_flight: HashSet<String>,
}

/// Every title's Wikidata genres and subjects (and the names of those ids),
/// remembered per title (memory + one JSON file), so a title seen once is not
/// asked about again for a month, whatever other titles share its rail.
#[derive(Debug)]
pub(crate) struct FacetStore {
    inner: Mutex<FacetMap>,
    /// The best-known titles, known without asking.
    bundle: Option<&'static Bundle>,
    path: Option<PathBuf>,
    /// Woken whenever a batch finishes.
    changed: Notify,
    /// A delayed save is scheduled.
    save_scheduled: AtomicBool,
    /// Held while the file is written, so writes never overlap.
    writing: Mutex<()>,
}

impl FacetStore {
    /// A store saved in `dir` (memory only when `None`) that starts with what
    /// `bundle` knows.
    pub(crate) fn new(dir: Option<&Path>, bundle: Option<&'static Bundle>) -> Self {
        Self {
            inner: Mutex::new(FacetMap::default()),
            bundle,
            path: dir.map(|d| d.join(FACET_FILE)),
            changed: Notify::new(),
            save_scheduled: AtomicBool::new(false),
            writing: Mutex::new(()),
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
            serde_json::from_slice::<DiskFacets>(&bytes).ok()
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
            for (id, entry) in read.titles {
                if now - entry.0 < FACET_TTL_SECS {
                    g.data.titles.entry(id).or_insert(entry);
                }
            }
            for (qid, label) in read.labels {
                g.data.labels.entry(qid).or_insert(label);
            }
        }
    }

    /// Facts (with known names) of the fresh entries among `ids`, and the ids
    /// to ask about: unknown ones, and those stored by a version that didn't
    /// ask for the Wikipedia editions yet.
    pub(crate) fn lookup(&self, ids: &[String]) -> (HashMap<String, TitleFacts>, Vec<String>) {
        let now = now_secs();
        let mut known = HashMap::new();
        let mut missing = Vec::new();
        let Ok(g) = self.inner.lock() else {
            return (known, ids.to_vec());
        };
        for id in ids {
            match g.data.titles.get(id) {
                Some((at, enc)) if now - at < FACET_TTL_SECS && has_editions(enc) => {
                    known.insert(id.clone(), decode(enc, &g.data.labels, self.bundle));
                }
                stored => {
                    if let Some(facts) = self.bundle.and_then(|b| b.facts(id)) {
                        known.insert(id.clone(), facts);
                        continue;
                    }
                    missing.push(id.clone());
                    if let Some((at, enc)) = stored
                        && now - at < FACET_TTL_SECS
                    {
                        known.insert(id.clone(), decode(enc, &g.data.labels, self.bundle));
                    }
                }
            }
        }
        (known, missing)
    }

    /// The best-known titles with any of `qids` among those known without
    /// asking, at most [`THEME_TITLES_LIMIT`].
    /// The facts that come with the app.
    pub(crate) fn bundle(&self) -> Option<&'static Bundle> {
        self.bundle
    }

    fn bundled_titles(&self, qids: &[String], kind: &str) -> Vec<String> {
        self.bundle.map_or_else(Vec::new, |b| {
            b.titles_with(qids, kind != "movie", THEME_TITLES_LIMIT)
        })
    }

    /// Marks the unknown, not-yet-fetching ids among `ids` as fetching and
    /// returns them.
    fn claim(&self, ids: &[String]) -> Vec<String> {
        let (_, missing) = self.lookup(ids);
        let Ok(mut g) = self.inner.lock() else {
            return Vec::new();
        };
        missing
            .into_iter()
            .filter(|id| g.in_flight.insert(id.clone()))
            .collect()
    }

    fn release(&self, ids: &[String]) {
        if let Ok(mut g) = self.inner.lock() {
            for id in ids {
                g.in_flight.remove(id);
            }
        }
        self.changed.notify_waiters();
    }

    fn is_fetching(&self, id: &str) -> bool {
        self.inner.lock().is_ok_and(|g| g.in_flight.contains(id))
    }

    /// Non-concept ids among `facets` whose names are not known yet (concepts
    /// don't need names, see `themes::seed_themes`).
    fn unnamed(&self, facets: &[Facet]) -> Vec<String> {
        let Ok(g) = self.inner.lock() else {
            return Vec::new();
        };
        facets
            .iter()
            .filter(|f| {
                !themes::is_concept_qid(&f.qid)
                    && !g.data.labels.contains_key(&f.qid)
                    && self.bundle.is_none_or(|b| b.name(&f.qid).is_none())
            })
            .map(|f| f.qid.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect()
    }

    /// Remembers a batch answer for `asked` (ids Wikidata doesn't have are
    /// stored as empty) and saves the file in the background.
    fn remember(self: &Arc<Self>, asked: &[String], found: &HashMap<String, TitleFacts>) {
        let now = now_secs();
        if let Ok(mut g) = self.inner.lock() {
            for id in asked {
                let enc = found
                    .get(id)
                    .map_or_else(|| encode(&TitleFacts::default()), encode);
                g.data.titles.insert(id.clone(), (now, enc));
            }
            if g.data.titles.len() > FACET_MAX_ENTRIES {
                let mut ages: Vec<(i64, String)> = g
                    .data
                    .titles
                    .iter()
                    .map(|(k, (at, _))| (*at, k.clone()))
                    .collect();
                ages.sort_unstable();
                let drop_n = g.data.titles.len() - FACET_MAX_ENTRIES * 3 / 4;
                for (_, k) in ages.into_iter().take(drop_n) {
                    g.data.titles.remove(&k);
                }
            }
        }
        self.save();
    }

    /// Remembers names for `asked` (ids without an English name as empty).
    fn remember_labels(self: &Arc<Self>, asked: &[String], found: &HashMap<String, String>) {
        if let Ok(mut g) = self.inner.lock() {
            if g.data.labels.len() > LABEL_MAX_ENTRIES {
                g.data.labels.clear();
            }
            for q in asked {
                let l = found.get(q).cloned().unwrap_or_default();
                g.data.labels.insert(q.clone(), l);
            }
        }
        self.save();
    }

    /// Test helper: Wikidata has nothing about `imdb_id`.
    #[cfg(test)]
    pub(crate) fn remember_nothing_for_test(self: &Arc<Self>, imdb_id: &str) {
        self.remember(&[imdb_id.to_owned()], &HashMap::new());
    }

    /// Test helper: `imdb_id` has the genre `qid`.
    #[cfg(test)]
    pub(crate) fn remember_for_test(self: &Arc<Self>, imdb_id: &str, qid: &str) {
        let mut found = HashMap::new();
        found.insert(
            imdb_id.to_owned(),
            TitleFacts {
                facets: vec![Facet {
                    qid: qid.to_owned(),
                    label: None,
                    genre: true,
                }],
                franchises: Vec::new(),
                editions: Some(1),
            },
        );
        self.remember(&[imdb_id.to_owned()], &found);
    }

    /// Schedules one write of the whole store in [`SAVE_DELAY`] (later
    /// changes join it), serialized and written off the async threads.
    fn save(self: &Arc<Self>) {
        if self.path.is_none() || self.save_scheduled.swap(true, Ordering::AcqRel) {
            return;
        }
        let store = Arc::clone(self);
        tokio::spawn(async move {
            tokio::time::sleep(SAVE_DELAY).await;
            // Changes from here on schedule another write.
            store.save_scheduled.store(false, Ordering::Release);
            let _ = tokio::task::spawn_blocking(move || store.write_file()).await;
        });
    }

    /// Writes the store atomically (temp file + rename).
    fn write_file(&self) {
        let Some(path) = &self.path else { return };
        let Ok(_writing) = self.writing.lock() else {
            return;
        };
        let Some(bytes) = self
            .inner
            .lock()
            .ok()
            .and_then(|g| serde_json::to_vec(&g.data).ok())
        else {
            return;
        };
        let tmp = path.with_extension("json.part");
        if std::fs::write(&tmp, &bytes).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

/// Fetches the facets of the unknown ids among `ids` (and the names of new
/// ids), unless another batch is already on them. `false` if Wikidata failed.
async fn fetch_missing(ctx: &Ctx, ids: &[String]) -> bool {
    ctx.store.ensure_loaded().await;
    let claimed = ctx.store.claim(ids);
    fetch_claimed(ctx, &claimed).await
}

/// Fetches the facts of `claimed` ids, lets go of them, then gets new names.
async fn fetch_claimed(ctx: &Ctx, claimed: &[String]) -> bool {
    let mut ok = true;
    let mut new_facets: Vec<Facet> = Vec::new();
    for chunk in claimed.chunks(MAX_BATCH) {
        let res = match batch_query(chunk) {
            Some(q) => post(ctx, &q).await.and_then(|b| parse_batch(&b)),
            None => Ok(HashMap::new()),
        };
        match res {
            Ok(found) => {
                ctx.store.remember(chunk, &found);
                new_facets.extend(found.into_values().flat_map(|f| f.facets));
            }
            Err(e) => {
                tracing::debug!(n = chunk.len(), error = %e, "wikidata: batch facets failed");
                ok = false;
                break;
            }
        }
    }
    ctx.store.release(claimed);
    let unnamed = ctx.store.unnamed(&new_facets);
    if !unnamed.is_empty() {
        fetch_labels(ctx, &unnamed).await;
    }
    ok
}

async fn fetch_labels(ctx: &Ctx, qids: &[String]) {
    for chunk in qids.chunks(MAX_LABEL_BATCH) {
        let Some(q) = labels_query(chunk) else {
            continue;
        };
        match post(ctx, &q).await.and_then(|b| parse_labels(&b)) {
            Ok(found) => ctx.store.remember_labels(chunk, &found),
            Err(e) => {
                tracing::debug!(error = %e, "wikidata: names failed");
                return;
            }
        }
    }
}

/// Waits for a background lookup until `deadline`; `None` when it is not done
/// (or failed). A slower one keeps running and fills the caches, so the next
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

/// Fetches one title's facets and their names in a single request (half the
/// time of a batch plus a names lookup) and remembers both. `false` if
/// Wikidata failed or another lookup already has the title.
async fn fetch_one_with_names(ctx: &Ctx, imdb_id: &str) -> bool {
    let ids = [imdb_id.to_owned()];
    let claimed = ctx.store.claim(&ids);
    if claimed.is_empty() {
        return true; // known meanwhile, or another lookup is on it
    }
    let res = match facets_query(imdb_id) {
        // A short, repeatable public query for an explicitly opened title.
        // Use the same cacheable GET path as theme lists. Large batches stay POST.
        Some(q) => get(ctx, &q, parse_facets).await,
        None => Ok(TitleFacts::default()),
    };
    let ok = match res {
        Ok(facts) => {
            let named: Vec<String> = facts.facets.iter().map(|f| f.qid.clone()).collect();
            let labels: HashMap<String, String> = facts
                .facets
                .iter()
                .filter_map(|f| f.label.clone().map(|l| (f.qid.clone(), l)))
                .collect();
            ctx.store.remember_labels(&named, &labels);
            let mut found = HashMap::new();
            found.insert(imdb_id.to_owned(), facts);
            ctx.store.remember(&ids, &found);
            true
        }
        Err(e) => {
            tracing::debug!(imdb_id, error = %e, "wikidata: title facets failed");
            false
        }
    };
    ctx.store.release(&claimed);
    ok
}

fn has_concept(facets: &[Facet]) -> bool {
    facets.iter().any(|f| themes::is_concept_qid(&f.qid))
}

/// Starts getting the open title's facets with names: straight from the store
/// when it is known (usually, thanks to [`prefetch`]), else one small lookup.
/// `None` when Wikidata fails.
pub(crate) fn spawn_seed_facets(ctx: Ctx, imdb_id: String) -> JoinHandle<Option<TitleFacts>> {
    tokio::spawn(async move {
        ctx.store.ensure_loaded().await;
        let ids = [imdb_id.clone()];
        loop {
            // Make the wait below catch a batch that finishes meanwhile.
            let changed = ctx.store.changed.notified();
            let (mut known, _) = ctx.store.lookup(&ids);
            if let Some(facts) = known.remove(&imdb_id) {
                let unnamed = ctx.store.unnamed(&facts.facets);
                // A prefetch may already have delivered the actual genres.
                // Never hold a known subject behind unrelated label lookups.
                if unnamed.is_empty() || has_concept(&facts.facets) {
                    return Some(facts);
                }
                fetch_labels(&ctx, &unnamed).await;
                let (mut known, _) = ctx.store.lookup(&ids);
                return known.remove(&imdb_id);
            }
            if ctx.store.is_fetching(&imdb_id) {
                changed.await;
                continue;
            }
            if !fetch_one_with_names(&ctx, &imdb_id).await {
                return None;
            }
        }
    })
}

/// Starts looking up the best-known titles of `kind` with a theme (`qids`),
/// as IMDb ids (`None` on failure).
pub(crate) fn spawn_titles_with(
    ctx: Ctx,
    qids: Vec<String>,
    kind: &'static str,
) -> JoinHandle<Option<Vec<String>>> {
    tokio::spawn(async move {
        let known = ctx.store.bundled_titles(&qids, kind);
        if known.len() >= ENOUGH_TITLES {
            return Some(known);
        }
        let q = titles_query(&qids, kind)?;
        match get(&ctx, &q, parse_titles).await {
            Ok(ids) => Some(ids),
            Err(e) => {
                tracing::debug!(?qids, error = %e, "wikidata: theme titles failed");
                None
            }
        }
    })
}

/// The best-known titles of `kind` with a theme (`qids`) **only if this device
/// already has the list** (from "More Like This" or [`prefetch`]); never asks
/// Wikidata, so personal features can use it without telling anyone.
pub(crate) async fn cached_titles_with(ctx: &Ctx, qids: &[String], kind: &str) -> Vec<String> {
    let known = ctx.store.bundled_titles(qids, kind);
    if known.len() >= ENOUGH_TITLES {
        return known;
    }
    let cached = async {
        let url = get_url(&titles_query(qids, kind)?).ok()?;
        ctx.cache.peek(url.as_str(), LIST_TTL, parse_titles).await
    };
    cached.await.unwrap_or(known)
}

/// Facts this device already knows for `ids` (nothing is fetched).
pub(crate) async fn known_facts(store: &FacetStore, ids: &[String]) -> HashMap<String, TitleFacts> {
    store.ensure_loaded().await;
    store.lookup(ids).0
}

/// Starts filling the store for `ids` in the background. Done as soon as no
/// lookup of any of them runs any more, also one somebody else started (new
/// names may still be on their way: comparing titles doesn't need them).
pub(crate) fn spawn_fill(ctx: Ctx, ids: Vec<String>) -> JoinHandle<Option<()>> {
    let store = Arc::clone(&ctx.store);
    let (started, start) = tokio::sync::oneshot::channel();
    tokio::spawn({
        let ids = ids.clone();
        async move {
            ctx.store.ensure_loaded().await;
            let claimed = ctx.store.claim(&ids);
            let _ = started.send(());
            fetch_claimed(&ctx, &claimed).await;
        }
    });
    tokio::spawn(async move {
        start.await.ok()?;
        loop {
            // Make the wait below catch a batch that finishes meanwhile.
            let changed = store.changed.notified();
            if !ids.iter().any(|id| store.is_fetching(id)) {
                return Some(());
            }
            changed.await;
        }
    })
}

/// Looks up the themes of titles the user is looking at (a browse page, a
/// rail) ahead of time, and warms the theme lists of the curated concepts
/// they have (with those titles' themes), so opening one of them doesn't wait
/// for Wikidata.
pub(crate) fn prefetch(ctx: Ctx, ids: Vec<String>, kind: &'static str) {
    tokio::spawn(async move {
        if !fetch_missing(&ctx, &ids).await {
            return;
        }
        let (known, _) = ctx.store.lookup(&ids);
        let mut concepts: Vec<&'static crate::concepts::Concept> = Vec::new();
        for f in known.values().flat_map(|f| &f.facets) {
            if let Some(c) = themes::concept_of_qid(&f.qid)
                && !concepts.iter().any(|k| k.key == c.key)
            {
                concepts.push(c);
            }
        }
        let mut listed: Vec<String> = Vec::new();
        for c in concepts {
            let qids: Vec<String> = c.qids.iter().map(|q| (*q).to_owned()).collect();
            // Cached for a week, so each concept costs one query per week.
            if let Ok(Some(ids)) = spawn_titles_with(ctx.clone(), qids, kind).await {
                listed.extend(ids.into_iter().take(PREFETCHED_TITLES));
            }
        }
        // Their themes too (public, remembered a month), so personal picks can
        // use these lists without asking Wikidata anything.
        if !listed.is_empty() {
            fetch_missing(&ctx, &listed).await;
        }
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const TITLES: &str = include_str!("../tests/fixtures/wikidata_titles.json");
    const FACETS: &str = include_str!("../tests/fixtures/wikidata_facets.json");
    const BATCH: &str = include_str!("../tests/fixtures/wikidata_batch.json");
    const LABELS: &str = include_str!("../tests/fixtures/wikidata_labels.json");

    fn facet(qid: &str, genre: bool) -> Facet {
        Facet {
            qid: qid.into(),
            label: None,
            genre,
        }
    }

    #[test]
    fn queries_only_take_valid_ids() {
        assert!(titles_query(&["Q2137852".into(), "x\"".into()], "movie").is_some());
        assert!(titles_query(&["bad".into()], "movie").is_none());
        let q = batch_query(&["tt1".into(), "tt1\" } DELETE {".into()]).unwrap();
        assert!(q.contains("\"tt1\"") && !q.contains("DELETE"));
        assert!(batch_query(&[]).is_none());
        assert!(
            labels_query(&["Q1".into(), "x".into()])
                .unwrap()
                .contains("wd:Q1 }")
        );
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
    fn parses_real_titles_answer_best_known_first() {
        let ids = parse_titles(TITLES.as_bytes()).unwrap();
        assert!(ids.len() >= 10);
        assert!(ids.iter().all(|id| crate::is_valid_imdb_id(id)));
    }

    #[test]
    fn parses_real_batch_answer_with_genre_and_subject() {
        let map = parse_batch(BATCH.as_bytes()).unwrap();
        let interview = &map["tt0110148"];
        let has = |qid, genre| {
            interview
                .facets
                .iter()
                .any(|f| f.qid == qid && f.genre == genre)
        };
        assert!(has("Q2137852", true)); // vampire film
        assert!(has("Q46721", false)); // vampire
        let mut facets = map.values().flat_map(|f| &f.facets);
        assert!(facets.all(|f| is_qid(&f.qid)));
    }

    #[test]
    fn parses_real_labels_answer() {
        let labels = parse_labels(LABELS.as_bytes()).unwrap();
        assert_eq!(
            labels.get("Q2137852").map(String::as_str),
            Some("vampire film")
        );
    }

    #[tokio::test]
    async fn store_remembers_facets_misses_and_names_across_restarts() {
        let dir = std::env::temp_dir().join(format!("phoenix-facets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(FacetStore::new(Some(&dir), None));
        store.ensure_loaded().await;
        let ids: Vec<String> = vec!["tt1".into(), "tt2".into()];
        assert_eq!(store.claim(&ids), ids);
        assert!(store.claim(&ids).is_empty(), "already being fetched");
        assert!(store.is_fetching("tt1"));

        let mut found = HashMap::new();
        found.insert(
            "tt1".to_owned(),
            TitleFacts {
                facets: vec![facet("Q2137852", true), facet("Q21401869", true)],
                franchises: vec!["Q1".into()],
                editions: Some(57),
            },
        );
        store.remember(&ids, &found);
        store.release(&ids);
        // The concept needs no name; the niche genre does.
        assert_eq!(store.unnamed(&found["tt1"].facets), ["Q21401869"]);
        let mut names = HashMap::new();
        names.insert("Q21401869".to_owned(), "flashback film".to_owned());
        store.remember_labels(&["Q21401869".to_owned()], &names);

        let (known, missing) = store.lookup(&ids);
        assert!(
            missing.is_empty(),
            "a title without themes is remembered too"
        );
        assert!(known["tt2"].facets.is_empty());
        let known = &known["tt1"].facets;
        let niche = known.iter().find(|f| f.qid == "Q21401869").unwrap();
        assert_eq!(niche.label.as_deref(), Some("flashback film"));
        assert!(niche.genre);

        // Written in the background; a new store reads it back.
        let file = dir.join(FACET_FILE);
        let mut again = None;
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            if file.exists() {
                let s = FacetStore::new(Some(&dir), None);
                s.ensure_loaded().await;
                if s.lookup(&ids).1.is_empty() && s.unnamed(&found["tt1"].facets).is_empty() {
                    again = Some(s);
                    break;
                }
            }
        }
        let again = again.expect("store file read back");
        let (known, _) = again.lookup(&ids);
        assert_eq!(known["tt1"].facets.len(), 2);
        assert_eq!(known["tt1"].editions, Some(57));
        assert_eq!(known["tt1"].franchises, ["Q1"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_burst_of_answers_is_saved_once_and_whole() {
        let dir = std::env::temp_dir().join(format!("phoenix-facets-burst-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(FacetStore::new(Some(&dir), None));
        store.ensure_loaded().await;
        let file = dir.join(FACET_FILE);
        for i in 0..200 {
            store.remember_for_test(&format!("tt{i}"), "Q2137852");
            // One write is scheduled for the whole burst.
            assert!(store.save_scheduled.load(Ordering::Acquire));
        }
        assert!(!file.exists(), "nothing written before the delay");
        let mut ok = false;
        for _ in 0..200 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            if let Ok(bytes) = std::fs::read(&file)
                && let Ok(disk) = serde_json::from_slice::<DiskFacets>(&bytes)
                && disk.titles.len() == 200
            {
                ok = true;
                break;
            }
        }
        assert!(ok, "every answer of the burst saved");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn seed_concepts_are_usable_before_other_labels_arrive() {
        let mut partial = vec![facet("Q21401869", true)];
        assert!(!has_concept(&partial));
        partial.push(facet("Q2137852", true));
        assert!(has_concept(&partial));
        assert_eq!(themes::seed_themes(&partial, "", None)[0].key, "vampire");
        let url = get_url(&facets_query("tt0000001").unwrap()).unwrap();
        assert!(url.as_str().len() < 2048);
    }

    #[test]
    fn parses_real_one_title_answer_with_names() {
        let facts = parse_facets(FACETS.as_bytes()).unwrap();
        let facets = facts.facets;
        let vampire = facets.iter().find(|f| f.qid == "Q2137852").unwrap();
        assert!(vampire.genre);
        assert_eq!(vampire.label.as_deref(), Some("vampire film"));
        assert!(facets.iter().any(|f| !f.genre), "main subjects too");
        assert!(facets_query("tt0110148").unwrap().contains("rdfs:label"));
        assert!(facets_query("tt1\" } DELETE {").is_none());
    }
}
