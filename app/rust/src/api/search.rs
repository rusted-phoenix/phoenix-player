//! The search: answers from this device while someone types, and from the
//! metadata source when nothing here fits.

use super::app::{run, state};
use super::discover::{history, now_unix};
use super::types::{MovieItem, ShowItem, StoredMediaItem, WatchProgressItem};
use anyhow::{anyhow, Result};
use phoenix_catalog::{
    fold_title, matching_titles, CatalogClient, Fit, FoundTitle, KnownReleases, ListedTitle,
};
use phoenix_core::{ContentKind, Movie, ShowSummary};
use phoenix_store::{AppStore, MediaKind, StoredMedia, WatchProgress};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

/// Titles of the user's own that show first.
const YOURS: usize = 3;
/// Movies and series asked for online, each.
const ONLINE: usize = 4;
/// Themes that show before anything is typed.
const THEMES: usize = 3;

/// A movie or series the search found.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchTitleItem {
    pub is_movie: bool,
    /// `None`: open it by `tmdb_id` ([`open_search_movie`], [`open_search_show`]).
    pub imdb_id: Option<String>,
    pub tmdb_id: Option<u32>,
    pub title: String,
    pub year: Option<u16>,
    pub poster: Option<String>,
}

/// Why a title is the user's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchOwnReason {
    /// Started and not finished.
    InProgress,
    Favorite,
    Watched,
}

/// A title of the user's own the search found.
#[derive(Debug, Clone)]
pub struct SearchOwnItem {
    pub media: StoredMediaItem,
    pub reason: SearchOwnReason,
    /// Where it stopped, when it is in progress.
    pub progress: Option<WatchProgressItem>,
}

/// What fits the typed text, best first. No title is in two of the lists.
#[derive(Debug, Clone)]
pub struct SearchHits {
    pub yours: Vec<SearchOwnItem>,
    pub movies: Vec<SearchTitleItem>,
    pub shows: Vec<SearchTitleItem>,
    /// The best series fits better than the best movie.
    pub shows_first: bool,
}

/// A subject to browse by; its name is `pickTheme…` in the app's texts.
#[derive(Debug, Clone)]
pub struct SearchThemeItem {
    pub key: String,
    pub movies: bool,
    pub shows: bool,
    /// Lowercase English words that mean it.
    pub words: Vec<String>,
}

/// A title of the library, with why it is there.
struct Own {
    media: StoredMedia,
    reason: SearchOwnReason,
    progress: Option<WatchProgress>,
}

/// The library, each title once: in progress before favorites before watched.
fn library(store: &impl AppStore) -> Vec<Own> {
    let playing = store.list_continue_watching().into_iter().map(|p| Own {
        media: p.media.clone(),
        reason: SearchOwnReason::InProgress,
        progress: Some(p),
    });
    let saved = |list: Vec<StoredMedia>, reason| {
        list.into_iter().map(move |media| Own {
            media,
            reason,
            progress: None,
        })
    };
    let mut seen = HashSet::new();
    playing
        .chain(saved(store.list_favorites(), SearchOwnReason::Favorite))
        .chain(saved(store.list_watched(), SearchOwnReason::Watched))
        .filter(|own| seen.insert(own.media.imdb_id.clone()))
        .collect()
}

/// Whether a found title is this one of the library. TMDB's list knows few
/// IMDb ids; then the name and about the year have to do.
fn is_same(found: &ListedTitle, kind: ContentKind, own: &StoredMedia) -> bool {
    if (own.kind == MediaKind::Movie) != (kind == ContentKind::Movie) {
        return false;
    }
    if let Some(imdb) = &found.imdb_id {
        return *imdb == own.imdb_id;
    }
    let near = match (found.year, own.year) {
        (Some(a), Some(b)) => a.abs_diff(b) <= 1,
        _ => true,
    };
    near && fold_title(&found.title) == fold_title(&own.title)
}

fn title_item(t: ListedTitle, kind: ContentKind) -> SearchTitleItem {
    SearchTitleItem {
        is_movie: kind == ContentKind::Movie,
        imdb_id: t.imdb_id,
        tmdb_id: t.tmdb_id.and_then(|id| u32::try_from(id).ok()),
        title: t.title,
        year: t.year,
        poster: t.poster,
    }
}

fn search_device(
    catalog: &CatalogClient,
    store: &impl AppStore,
    releases: &KnownReleases,
    text: &str,
    each: usize,
) -> SearchHits {
    let library = library(store);
    let names: Vec<&str> = library.iter().map(|o| o.media.title.as_str()).collect();
    let mut places = matching_titles(text, &names);
    // A few more than shown, for the ones that are already among the user's.
    let found = catalog.search_titles(text, each.saturating_add(YOURS));
    // "black" is the beginning of Black Mirror, so no guess at Back to the Future.
    let listed = found.movies.iter().chain(&found.shows);
    let listed: Vec<&str> = listed.map(|f| f.title.title.as_str()).collect();
    let begins = |fits: &[(Fit, usize)]| fits.first().is_some_and(|(fit, _)| *fit < Fit::Words);
    if begins(&places) || begins(&matching_titles(text, &listed)) {
        places.retain(|(fit, _)| *fit != Fit::Guess);
    }
    places.truncate(YOURS);
    let places: Vec<usize> = places.into_iter().map(|(_, place)| place).collect();
    let others = |found: Vec<FoundTitle>, kind| -> Vec<FoundTitle> {
        let new = |f: &FoundTitle| {
            !places
                .iter()
                .any(|p| is_same(&f.title, kind, &library[*p].media))
        };
        found.into_iter().filter(new).take(each).collect()
    };
    let movies = others(found.movies, ContentKind::Movie);
    let shows = others(found.shows, ContentKind::Show);
    let best = |list: &[FoundTitle]| list.first().map(|f| (f.exact, f.score));
    let shows_first = best(&shows) > best(&movies);
    let items = |list: Vec<FoundTitle>, kind| {
        let titles = list.into_iter().map(|f| f.title);
        titles.map(|t| title_item(t, kind)).collect()
    };
    let mut library: Vec<Option<Own>> = library.into_iter().map(Some).collect();
    SearchHits {
        yours: places
            .into_iter()
            .filter_map(|p| library.get_mut(p)?.take())
            .map(|own| SearchOwnItem {
                media: StoredMediaItem::new(own.media, releases),
                reason: own.reason,
                progress: own.progress.map(|p| WatchProgressItem::new(p, releases)),
            })
            .collect(),
        movies: items(movies, ContentKind::Movie),
        shows: items(shows, ContentKind::Show),
        shows_first,
    }
}

/// What fits `text` on this device: the user's own titles, and up to `each`
/// movies and series of the title list. Asks nobody.
pub async fn search_titles(text: String, each: u32) -> Result<SearchHits> {
    let st = state()?;
    let (catalog, store) = (st.catalog.clone(), st.store.clone());
    let answer = st.runtime.spawn_blocking(move || {
        let releases = catalog.releases();
        search_device(&catalog, store.as_ref(), &releases, &text, each as usize)
    });
    Ok(answer.await?)
}

/// Asks the metadata source for `text`, people's names included: for when
/// nothing on this device fits.
pub async fn search_online(text: String) -> Result<SearchHits> {
    let catalog = state()?.catalog.clone();
    run(async move {
        let (movies, shows) = tokio::join!(
            catalog.find_movies(&text, ONLINE),
            catalog.find_shows(&text, ONLINE)
        );
        // One of the two is better than nothing.
        if let (Err(e), Err(_)) = (&movies, &shows) {
            return Err(anyhow!("{e}"));
        }
        Ok(online_hits(
            &text,
            movies.unwrap_or_default(),
            shows.unwrap_or_default(),
        ))
    })
    .await
}

fn online_hits(text: &str, movies: Vec<Movie>, shows: Vec<ShowSummary>) -> SearchHits {
    let shows_first = match (movies.first(), shows.first()) {
        (Some(m), Some(s)) => {
            let fits = matching_titles(text, &[m.title.as_str(), s.title.as_str()]);
            fits.first().is_some_and(|(_, place)| *place == 1)
        }
        (None, Some(_)) => true,
        _ => false,
    };
    SearchHits {
        yours: Vec::new(),
        movies: movies
            .into_iter()
            .map(|m| SearchTitleItem {
                is_movie: true,
                imdb_id: Some(m.imdb_id),
                tmdb_id: None,
                title: m.title,
                year: m.year,
                poster: m.images.poster,
            })
            .collect(),
        shows: shows
            .into_iter()
            .map(|s| SearchTitleItem {
                is_movie: false,
                imdb_id: Some(s.imdb_id),
                tmdb_id: None,
                title: s.title,
                year: s.year,
                poster: s.images.poster,
            })
            .collect(),
        shows_first,
    }
}

/// The movie behind a found title without an IMDb id.
pub async fn open_search_movie(tmdb_id: u32) -> Result<MovieItem> {
    let catalog = state()?.catalog.clone();
    run(async move {
        let movie = catalog.movie_by_tmdb_id(tmdb_id.into()).await?;
        Ok(MovieItem::new(movie, &catalog.releases()))
    })
    .await
}

/// The series behind a found title without an IMDb id.
pub async fn open_search_show(tmdb_id: u32) -> Result<ShowItem> {
    let catalog = state()?.catalog.clone();
    run(async move { Ok(catalog.show_by_tmdb_id(tmdb_id.into()).await?.into()) }).await
}

/// The themes to browse by. Empty without TMDB.
#[flutter_rust_bridge::frb(sync)]
pub fn search_themes() -> Result<Vec<SearchThemeItem>> {
    let themes = state()?.catalog.themes().into_iter();
    Ok(themes
        .map(|t| SearchThemeItem {
            key: t.key,
            movies: t.movies,
            shows: t.shows,
            words: t.words,
        })
        .collect())
}

/// Up to three themes the user watches, strongest first, one from movies and
/// one from series in turn. Only themes to browse by ([`search_themes`]) that a
/// pick could name too: others may look at the screen, and nobody asked. Empty
/// without a history or with themes turned off in Recommendations.
pub async fn watched_themes() -> Result<Vec<String>> {
    let st = state()?;
    let known = suggestible(st.catalog.themes());
    let (history, now) = (history()?, now_unix());
    let prefs = st.store.recommendation_preferences();
    let rec = st.recommender.clone();
    let answer = st.runtime.spawn_blocking(move || {
        let of = |kind| {
            let settings = super::recommendations::engine_settings(&prefs, kind);
            let themes = rec.local_themes(&history, kind, now, &settings);
            themes.into_iter().filter(|key| known.contains(key))
        };
        in_turn(of(ContentKind::Movie), of(ContentKind::Show), THEMES)
    });
    Ok(answer.await?)
}

/// Keys of the themes the search may bring up by itself.
fn suggestible(themes: Vec<phoenix_catalog::Theme>) -> HashSet<String> {
    let keys = themes.into_iter().map(|t| t.key);
    keys.filter(|key| phoenix_catalog::has_caption(key))
        .collect()
}

/// The first `n` of both, one of each in turn, none twice.
fn in_turn(
    mut a: impl Iterator<Item = String>,
    mut b: impl Iterator<Item = String>,
    n: usize,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    while out.len() < n {
        let next = [a.next(), b.next()];
        if next.iter().all(Option::is_none) {
            break;
        }
        for key in next.into_iter().flatten() {
            if !out.contains(&key) {
                out.push(key);
            }
        }
    }
    out.truncate(n);
    out
}

/// Lets the title list wait while a video plays.
#[flutter_rust_bridge::frb(sync)]
pub fn pause_search_titles(paused: bool) -> Result<()> {
    state()?.catalog.pause_titles(paused);
    Ok(())
}

/// Home loads first.
const START_AFTER: Duration = Duration::from_secs(15);
/// How often to look whether a part of the list has become old.
const LOOK_EVERY: Duration = Duration::from_secs(6 * 3600);
/// After an error, such as no internet.
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

/// Keeps the title list of the metadata source in use, for as long as the app
/// runs.
#[flutter_rust_bridge::frb(ignore)]
pub(crate) async fn keep_titles(catalog: Arc<CatalogClient>) {
    tokio::time::sleep(START_AFTER).await;
    loop {
        let generation = catalog.generation();
        let wait = match catalog.load_titles().await {
            Ok(()) => LOOK_EVERY,
            Err(_) => RETRY_AFTER,
        };
        let next = tokio::time::Instant::now() + wait;
        while catalog.generation() == generation && tokio::time::Instant::now() < next {
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use phoenix_store::JsonFileStore;
    use std::path::PathBuf;

    /// A folder with a title list and a library, removed at the end.
    struct Device {
        dir: PathBuf,
        catalog: CatalogClient,
        store: JsonFileStore,
    }

    impl Device {
        fn new(name: &str, movies: &str, shows: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("phoenix-search-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("titles")).unwrap();
            let part = |shows: bool, rows: &str| {
                format!(r#"{{"name":"a","shows":{shows},"rows":[{rows}]}}"#)
            };
            let kept = format!(
                r#"{{"version":1,"parts":[{},{}]}}"#,
                part(false, movies),
                part(true, shows)
            );
            std::fs::write(dir.join("titles/tmdb.json"), kept).unwrap();
            let catalog = CatalogClient::with_tmdb(None, Some(dir.clone()), Some("eyJx")).unwrap();
            let store = JsonFileStore::open(dir.join("state.json")).unwrap();
            Self {
                dir,
                catalog,
                store,
            }
        }

        fn search(&self, text: &str) -> SearchHits {
            search_device(
                &self.catalog,
                &self.store,
                &self.catalog.releases(),
                text,
                4,
            )
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn media(imdb: &str, kind: MediaKind, title: &str, year: u16) -> StoredMedia {
        StoredMedia {
            imdb_id: imdb.into(),
            kind,
            title: title.into(),
            year: Some(year),
            num_seasons: 1,
            rating: None,
            poster: None,
            fanart: None,
            added_at: 1,
            release: phoenix_core::Release::default(),
            release_from: phoenix_core::ReleaseSource::default(),
        }
    }

    fn titles(list: &[SearchTitleItem]) -> Vec<&str> {
        list.iter().map(|t| t.title.as_str()).collect()
    }

    #[test]
    fn a_title_of_the_users_own_shows_once_and_first() {
        let d = Device::new(
            "own",
            r#"{"d":1,"t":"Sintel","y":2010,"f":3},{"d":2,"t":"Sintel","y":1990,"f":1}"#,
            r#"{"d":1,"t":"Sintel","y":2010,"f":2}"#,
        );
        // The library has another year for it, as sources sometimes do.
        d.store
            .toggle_favorite(media("tt0000001", MediaKind::Movie, "Sintel", 2011))
            .unwrap();
        d.store
            .toggle_watched(media("tt0000001", MediaKind::Movie, "Sintel", 2011))
            .unwrap();
        let hits = d.search("sintel");
        assert_eq!(hits.yours.len(), 1);
        assert_eq!(hits.yours[0].reason, SearchOwnReason::Favorite);
        let years: Vec<_> = hits.movies.iter().map(|t| t.year).collect();
        assert_eq!(years, [Some(1990)], "the older film is another one");
        assert_eq!(titles(&hits.shows), ["Sintel"], "so is the series");
    }

    #[test]
    fn a_guess_at_an_own_title_waits_until_nothing_begins_as_typed() {
        let d = Device::new(
            "guess",
            r#"{"d":1,"t":"Japanese Spiderman","f":1},{"d":2,"t":"Heat","f":3}"#,
            r#"{"d":1,"t":"Black Mirror","f":4}"#,
        );
        for (id, title) in [
            ("tt0000001", "Back to the Future"),
            ("tt0000002", "Spider-Man"),
        ] {
            d.store
                .toggle_favorite(media(id, MediaKind::Movie, title, 1985))
                .unwrap();
        }
        let yours = |text: &str| -> Vec<String> {
            let own = d.search(text).yours;
            own.into_iter().map(|o| o.media.title).collect()
        };
        assert!(yours("black").is_empty(), "Black Mirror is meant");
        assert_eq!(titles(&d.search("black").shows), ["Black Mirror"]);
        assert_eq!(yours("bakc to"), ["Back to the Future"]);
        // The same word further on in another title doesn't count.
        assert_eq!(yours("spiderman"), ["Spider-Man"]);
        // Nor does a guess stand among the user's own that do fit.
        d.store
            .toggle_favorite(media("tt0000003", MediaKind::Movie, "Black Swan", 2010))
            .unwrap();
        assert_eq!(yours("black"), ["Black Swan"]);
    }

    #[test]
    fn at_most_four_of_a_kind_and_the_better_kind_first() {
        let row = |i: u32| format!(r#"{{"d":{i},"t":"Dune {i}","f":1}}"#);
        let movies: Vec<_> = (1..9).map(row).collect();
        let d = Device::new("four", &movies.join(","), r#"{"d":1,"t":"Dune","f":1}"#);
        let hits = d.search("dune");
        assert_eq!((hits.movies.len(), hits.shows.len()), (4, 1));
        assert!(hits.shows_first, "the whole title beats its beginning");
        // One in the library doesn't cost a place.
        d.store
            .toggle_watched(media("tt0000001", MediaKind::Movie, "Dune 1", 2000))
            .unwrap();
        assert_eq!(d.search("dune").movies.len(), 4);
        assert!(!d.search("dune 3").shows_first);
        let nothing = d.search("  ");
        assert!(nothing.yours.is_empty() && nothing.movies.is_empty() && !nothing.shows_first);
    }

    #[test]
    fn sensitive_themes_are_found_but_never_suggested() {
        let catalog = CatalogClient::with_tmdb(None, None, Some("eyJx")).unwrap();
        let themes = catalog.themes();
        for key in [
            "lgbt",
            "religion",
            "mental-illness",
            "addiction",
            "infidelity",
        ] {
            assert!(themes.iter().any(|t| t.key == key), "{key}");
        }
        let brought_up = suggestible(themes);
        assert!(brought_up.contains("heist"));
        for key in [
            "lgbt",
            "religion",
            "mental-illness",
            "addiction",
            "infidelity",
        ] {
            assert!(!brought_up.contains(key), "{key}");
        }
    }

    #[test]
    fn themes_come_from_movies_and_series_in_turn() {
        let of = |list: &[&str]| {
            let list: Vec<String> = list.iter().map(|s| (*s).to_owned()).collect();
            list.into_iter()
        };
        let both = in_turn(of(&["heist", "space", "war"]), of(&["zombie", "heist"]), 3);
        assert_eq!(both, ["heist", "zombie", "space"]);
        assert_eq!(in_turn(of(&[]), of(&["zombie"]), 3), ["zombie"]);
        assert!(in_turn(of(&[]), of(&[]), 3).is_empty());
    }
}
