//! Whole-recommender checks of what is searched for and looked up, against a
//! small TMDB-shaped server. Every title is invented.
#![allow(clippy::unwrap_used)]

use crate::{HistoryEntry, RecommendSettings, Recommendation, Recommender, Signals, library};
use phoenix_catalog::{CatalogClient, MetadataProvider};
use phoenix_core::ContentKind::{self, Movie, Show};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const NOW: i64 = 1_790_000_000;
type Asked = Arc<Mutex<Vec<String>>>;

/// Answers every path with `body`; returns the base URL and what was asked.
async fn serve(body: impl Fn(&str) -> Value + Send + Sync + 'static) -> (String, Asked) {
    let body = Arc::new(body);
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/3", server.local_addr().unwrap());
    let asked = Asked::default();
    let log = Arc::clone(&asked);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = server.accept().await {
            let (log, body) = (Arc::clone(&log), Arc::clone(&body));
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                log.lock().unwrap().push(path.clone());
                let body = body(&path);
                let status = if body.is_null() { 404 } else { 200 };
                let body = body.to_string();
                let head = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(format!("{head}{body}").as_bytes()).await;
            });
        }
    });
    (base, asked)
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("phoenix-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join("library-tmdb.json")
    }

    fn saved(&self) -> Option<Value> {
        serde_json::from_slice(&std::fs::read(self.file()).ok()?).ok()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn watched(kind: ContentKind, id: usize) -> HistoryEntry {
    HistoryEntry {
        imdb_id: format!("tt{id:07}"),
        kind,
        title: format!("Story {id}"),
        signals: Signals {
            watched: true,
            last_activity: NOW - 86_400,
            ..Signals::default()
        },
    }
}

/// The app after a start: nothing in memory, the library in `dir`.
fn started(base: &str, dir: &Path) -> Recommender {
    let catalog = Arc::new(CatalogClient::with_tmdb_base("t", base, None, false).unwrap());
    let mut rec = Recommender::with_library_dir(Arc::clone(&catalog), dir.to_owned());
    let library = library::Library::new(catalog, Some(dir.to_owned()));
    rec.library = Arc::new(library.without_pauses());
    rec
}

async fn picks(rec: &Recommender, history: &[HistoryEntry]) -> HashSet<String> {
    let picks = rec.for_you(Movie, history, NOW, 30).await;
    picks.iter().map(|p| p.title.imdb_id().to_owned()).collect()
}

/// 70 movies: 1 to 10 are about three subjects, each subject has 20 more. A
/// subject's list leads with its best-known titles, which this viewer has seen.
fn three_subjects(path: &str) -> Value {
    let number = |s: &str| {
        s.split(['?', '&'])
            .next()
            .unwrap_or_default()
            .parse::<usize>()
            .unwrap()
    };
    if let Some(id) = path.strip_prefix("/3/find/tt") {
        return json!({"movie_results": [{"id": number(id)}], "tv_results": []});
    }
    if let Some(id) = path.strip_prefix("/3/movie/") {
        let id = number(id);
        let subjects: Vec<Value> = ["orchard", "lighthouse", "violin"]
            .iter()
            .enumerate()
            .filter(|(j, _)| id <= 10 || (id - 11) / 20 == *j)
            .map(|(j, name)| json!({"id": 700 + j, "name": name}))
            .collect();
        return json!({
            "id": id, "imdb_id": format!("tt{id:07}"), "title": format!("Story {id}"),
            "genres": [{"id": 18, "name": "Drama"}], "vote_count": 1000, "vote_average": 7.5,
            "credits": {"cast": [], "crew": []}, "keywords": {"keywords": subjects}
        });
    }
    if let Some((_, id)) = path.split_once("with_keywords=") {
        let first = 11 + 20 * (number(id) - 700);
        let rows: Vec<Value> = (0..20)
            .map(|i| json!({"id": first + i, "genre_ids": [18], "vote_count": 10_000 - 100 * i}))
            .collect();
        return json!({"page": 1, "total_pages": 3, "total_results": 60, "results": rows});
    }
    json!({"page": 1, "total_pages": 0, "total_results": 0, "results": []})
}

/// The best-known 16 of each subject's 20 titles are watched, 12 are left.
fn seen_the_best_known() -> Vec<HistoryEntry> {
    (1..=70)
        .filter(|i| *i <= 10 || (i - 11) % 20 < 16)
        .map(|i| watched(Movie, i))
        .collect()
}

async fn library_saved(dir: &TempDir, titles: usize) {
    for _ in 0..200 {
        let saved = dir.saved();
        if saved.is_some_and(|s| s["titles"].as_array().unwrap().len() == titles) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the library was not saved");
}

/// How many watched titles' details were asked for.
fn looked_up_again(asked: &Asked, history: &[HistoryEntry]) -> usize {
    let seen: HashSet<&str> = history.iter().map(|e| e.imdb_id.as_str()).collect();
    let asked = asked.lock().unwrap();
    let ids = asked.iter().filter_map(|p| p.strip_prefix("/3/movie/"));
    ids.map(|p| format!("tt{:0>7}", p.split('?').next().unwrap()))
        .filter(|id| seen.contains(id.as_str()))
        .count()
}

/// The app works picks out on its own threads.
#[tokio::test]
async fn picks_can_be_worked_out_on_any_thread() {
    let (base, _) = serve(both_kinds).await;
    let dir = TempDir::new("threads");
    let rec = started(&base, &dir.0);
    let found = tokio::spawn(async move { picks(&rec, &[watched(Movie, 1)]).await });
    assert_eq!(found.await.unwrap().len(), 1);
}

#[tokio::test]
async fn watched_titles_never_use_up_the_searches_after_a_restart() {
    let (base, asked) = serve(three_subjects).await;
    let dir = TempDir::new("restart");
    let history = seen_the_best_known();
    let before = picks(&started(&base, &dir.0), &history).await;
    assert_eq!(before.len(), 12);
    library_saved(&dir, history.len()).await;

    asked.lock().unwrap().clear();
    let after = picks(&started(&base, &dir.0), &history).await;
    assert_eq!(after, before);
    // Only the ten favourites whose subjects are searched for.
    assert_eq!(looked_up_again(&asked, &history), 10);
}

#[tokio::test]
async fn a_library_saved_before_tmdb_ids_were_kept_still_finds_new_titles() {
    let (base, _) = serve(three_subjects).await;
    let dir = TempDir::new("old-library");
    let history = seen_the_best_known();
    let before = picks(&started(&base, &dir.0), &history).await;
    library_saved(&dir, history.len()).await;
    let mut old = dir.saved().unwrap();
    for title in old["titles"].as_array_mut().unwrap() {
        title.as_object_mut().unwrap().remove("source_id").unwrap();
    }
    std::fs::write(dir.file(), old.to_string()).unwrap();

    let rec = started(&base, &dir.0);
    assert_eq!(picks(&rec, &history).await, before);
    // What was learned on the way is kept for the next start.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let saved = dir.saved().unwrap();
    let titles = saved["titles"].as_array().unwrap();
    assert_eq!(titles.len(), history.len());
    assert!(titles.iter().filter(|t| t["source_id"].is_u64()).count() > 40);
}

#[tokio::test]
async fn a_wrong_saved_tmdb_id_never_brings_a_watched_title_back() {
    let (base, _) = serve(three_subjects).await;
    let dir = TempDir::new("stale-ids");
    let history = seen_the_best_known();
    picks(&started(&base, &dir.0), &history).await;
    library_saved(&dir, history.len()).await;
    let mut stale = dir.saved().unwrap();
    for title in stale["titles"].as_array_mut().unwrap() {
        title["source_id"] = json!(title["source_id"].as_u64().unwrap() + 5_000);
    }
    std::fs::write(dir.file(), stale.to_string()).unwrap();

    let after = picks(&started(&base, &dir.0), &history).await;
    assert!(!after.is_empty());
    assert!(history.iter().all(|e| !after.contains(&e.imdb_id)));
}

/// One watched movie (1) and series (2), one new movie (3) and series (4), all
/// about a heist.
fn both_kinds(path: &str) -> Value {
    let heist = json!([{"id": 101, "name": "heist"}]);
    if let Some(rest) = path.strip_prefix("/3/find/tt") {
        let id: u64 = rest[..7].parse().unwrap();
        let row = json!([{"id": id}]);
        return if id % 2 == 1 {
            json!({"movie_results": row, "tv_results": []})
        } else {
            json!({"movie_results": [], "tv_results": row})
        };
    }
    for (prefix, odd) in [("/3/movie/", 1), ("/3/tv/", 0)] {
        let Some(rest) = path.strip_prefix(prefix) else {
            continue;
        };
        let id: u64 = rest.split('?').next().unwrap().parse().unwrap();
        if id % 2 != odd {
            return Value::Null;
        }
        return json!({
            "id": id, "title": format!("Story {id}"), "name": format!("Story {id}"),
            "imdb_id": format!("tt{id:07}"), "external_ids": {"imdb_id": format!("tt{id:07}")},
            "genres": [{"id": 18, "name": "Drama"}], "vote_count": 1100, "vote_average": 7.8,
            "credits": {"cast": [], "crew": []},
            "keywords": {"keywords": heist, "results": heist}
        });
    }
    if path.contains("with_keywords=101") {
        let id = if path.contains("/discover/tv") { 4 } else { 3 };
        let rows = json!([{"id": id, "genre_ids": [18], "vote_count": 1100}]);
        return json!({"page": 1, "total_pages": 1, "total_results": 1, "results": rows});
    }
    json!({"page": 1, "total_pages": 0, "total_results": 0, "results": []})
}

#[tokio::test]
async fn favourites_of_one_kind_find_titles_of_the_other_about_the_same_subject() {
    let (base, asked) = serve(both_kinds).await;
    for (source, target, new) in [
        (Movie, Movie, "tt0000003"),
        (Show, Movie, "tt0000003"),
        (Movie, Show, "tt0000004"),
        (Show, Show, "tt0000004"),
    ] {
        let history = [watched(source, if source == Movie { 1 } else { 2 })];
        for cross_kind in [0.0, 1.0, 2.0] {
            let catalog = Arc::new(CatalogClient::with_tmdb_base("t", &base, None, false).unwrap());
            let rec = Recommender::new(catalog);
            let settings = RecommendSettings {
                cross_kind,
                ..RecommendSettings::default()
            };
            asked.lock().unwrap().clear();
            let picks = rec
                .for_you_with_settings(target, &history, NOW, 30, Vec::new(), &settings)
                .await;
            let ids: Vec<&str> = picks.iter().map(|p| p.title.imdb_id()).collect();
            let searches: Vec<String> = asked
                .lock()
                .unwrap()
                .iter()
                .filter(|p| p.contains("with_keywords="))
                .cloned()
                .collect();
            if source != target && cross_kind == 0.0 {
                assert_eq!((ids, searches.len()), (Vec::new(), 0));
                continue;
            }
            assert_eq!(ids, [new], "{source:?} to {target:?}, {cross_kind}");
            let list = if target == Movie {
                "/discover/movie"
            } else {
                "/discover/tv"
            };
            assert!(!searches.is_empty() && searches.iter().all(|p| p.contains(list)));
        }
    }
}

/// A signal the viewer can switch off.
#[derive(Clone, Copy, Debug)]
enum Signal {
    Genres,
    Era,
    Rating,
}

/// One liked movie (1) with eight subjects, each found in the same number of
/// the new movies 2 to `last`. They differ only in `signal`, the first half
/// from the second. `flip` swaps which half the liked movie is closer to (or
/// which half is rated better).
fn two_halves(signal: Signal, flip: bool, last: usize) -> impl Fn(&str) -> Value {
    let each = (last - 1) / 8;
    let movie = move |id: usize| {
        let second = id > 1 + (last - 1) / 2;
        let other = if id == 1 { flip } else { second };
        let genre = match signal {
            Signal::Genres if other => json!({"id": 35, "name": "Comedy"}),
            _ => json!({"id": 18, "name": "Drama"}),
        };
        let year = match signal {
            Signal::Era if other => 2018,
            Signal::Era => 1950,
            _ => 2019,
        };
        let worse = matches!(signal, Signal::Rating) && id > 1 && second != flip;
        let subjects: Vec<Value> = (0..8)
            .filter(|j| id == 1 || (id - 2) / each == *j)
            .map(|j| json!({"id": 700 + j, "name": format!("invented{j}")}))
            .collect();
        json!({
            // In one word, so they aren't parts of a series.
            "id": id, "imdb_id": format!("tt{id:07}"), "title": format!("Story{id}"),
            "genres": [genre], "genre_ids": [genre["id"]], "original_language": "en",
            "release_date": format!("{year}-08-01"), "vote_count": 1500,
            "vote_average": if worse { 6.5 } else { 8.0 },
            "credits": {"cast": [], "crew": []}, "keywords": {"keywords": subjects}
        })
    };
    move |path| {
        let number = |s: &str| -> usize {
            let digits = s.split(['?', '&']).next().unwrap_or_default();
            digits.parse().unwrap()
        };
        if path.starts_with("/3/find/tt0000001") {
            return json!({"movie_results": [{"id": 1}], "tv_results": []});
        }
        if let Some(id) = path.strip_prefix("/3/movie/") {
            return movie(number(id));
        }
        if let Some((_, id)) = path.split_once("with_keywords=") {
            let first = 2 + each * (number(id) - 700);
            let rows: Vec<Value> = (first..first + each).map(movie).collect();
            return json!({"page": 1, "total_pages": 5, "total_results": 100, "results": rows});
        }
        json!({"page": 1, "total_pages": 0, "total_results": 0, "results": []})
    }
}

/// 160 titles go for 80 lookups, so what is switched off must not choose them
/// either. Switched on, it does.
#[tokio::test]
async fn a_signal_switched_off_never_chooses_what_is_looked_up() {
    let top = async |signal: Signal, flip: bool, last: usize, on: bool| -> Vec<String> {
        let (base, _) = serve(two_halves(signal, flip, last)).await;
        let catalog = Arc::new(CatalogClient::with_tmdb_base("t", &base, None, false).unwrap());
        let mut settings = RecommendSettings::default();
        if !on {
            let weights = &mut settings.weights;
            *match signal {
                Signal::Genres => &mut weights.genres,
                Signal::Era => &mut weights.era,
                Signal::Rating => &mut weights.rating,
            } = 0.0;
        }
        let picks = Recommender::new(catalog)
            .for_you_with_settings(Movie, &[watched(Movie, 1)], NOW, 20, Vec::new(), &settings)
            .await;
        let ids = picks.iter().map(|p| p.title.imdb_id().to_owned());
        ids.collect()
    };
    for signal in [Signal::Genres, Signal::Era, Signal::Rating] {
        for last in [65, 161] {
            let off = top(signal, false, last, false).await;
            assert_eq!(off.len(), 20, "{signal:?}, {last}");
            assert_eq!(
                off,
                top(signal, true, last, false).await,
                "{signal:?}, {last}"
            );
        }
        assert_ne!(
            top(signal, false, 161, true).await,
            top(signal, true, 161, true).await,
            "{signal:?}"
        );
    }
}

/// 160 films go for 80 lookups and the best half of them isn't out yet. They
/// take none of the lookups or places, and join in once they are.
#[tokio::test]
async fn upcoming_movies_wait_for_their_release_day() {
    let day = |text: &str| phoenix_core::Day::parse(text).unwrap();
    let films = two_halves(Signal::Rating, true, 161);
    let (base, asked) = serve(move |path: &str| {
        let mut answer = films(path);
        let later = |film: &mut Value| {
            // The second half is rated better (see `two_halves`).
            if film["vote_average"] == json!(8.0) && film["id"] != json!(1) {
                film["release_date"] = json!("2027-03-05");
            }
        };
        match answer.get_mut("results").and_then(Value::as_array_mut) {
            Some(rows) => rows.iter_mut().for_each(later),
            None => later(&mut answer),
        }
        answer
    })
    .await;
    let catalog = Arc::new(CatalogClient::with_tmdb_base("t", &base, None, false).unwrap());
    let clock = catalog.clock().clone();
    clock.set(day("2027-03-04"));
    let rec = Recommender::new(catalog);
    let settings = RecommendSettings::default();
    let history = [watched(Movie, 1)];
    let is_new = |t: &phoenix_catalog::Title| t.out_from() == Some(day("2027-03-05"));

    let (picks, preview) = rec
        .preview_snapshot(Movie, &history, NOW, 20, Vec::new(), &settings)
        .await;
    assert_eq!(picks.len(), 20, "the row stays full");
    assert!(!picks.iter().any(|p| is_new(&p.title)));
    let films: Vec<String> = asked
        .lock()
        .unwrap()
        .iter()
        .filter(|p| p.starts_with("/3/movie/"))
        .cloned()
        .collect();
    assert!(films.len() > 60, "{}", films.len());
    let (home, _) = rec
        .preview_snapshot_cached(Movie, &history, NOW, 20, Vec::new(), &settings)
        .await;
    assert_eq!(home.len(), 20);
    let drafted = preview.rank(&settings, 100);
    assert!(!drafted.picks.iter().any(|p| is_new(&p.title)));

    // The day they come out, without clearing anything.
    clock.set(day("2027-03-05"));
    let picks = rec
        .for_you_with_settings(Movie, &history, NOW, 20, Vec::new(), &settings)
        .await;
    assert!(picks.iter().all(|p| is_new(&p.title)), "the better half");
}

/// A film among Home's cached candidates that isn't out shows in no preview,
/// until it is.
#[tokio::test]
async fn a_cached_candidate_joins_the_preview_on_its_release_day() {
    let day = |text: &str| phoenix_core::Day::parse(text).unwrap();
    let films = two_halves(Signal::Rating, true, 65);
    // The lists have no dates: only a film's own page tells.
    let (base, _) = serve(move |path: &str| {
        let mut answer = films(path);
        if let Some(rows) = answer.get_mut("results").and_then(Value::as_array_mut) {
            rows.iter_mut()
                .for_each(|r| r["release_date"] = Value::Null);
        } else if answer["id"] == json!(2) {
            // Popular lists bring it with everything known.
            answer["release_date"] = json!("2027-03-05");
        }
        answer
    })
    .await;
    let catalog = Arc::new(CatalogClient::with_tmdb_base("t", &base, None, false).unwrap());
    let clock = catalog.clock().clone();
    clock.set(day("2027-03-04"));
    let rec = Recommender::new(Arc::clone(&catalog));
    let settings = RecommendSettings::default();
    let history = [watched(Movie, 1)];
    let (_, before) = rec
        .preview_snapshot(Movie, &history, NOW, 20, Vec::new(), &settings)
        .await;
    let film = catalog.profiled_title(Movie, "tt0000002").await.unwrap();
    if let Ok(mut kept) = rec.last_candidates.lock() {
        let (generation, at, all) = kept.get(&Movie).unwrap().clone();
        let mut all = (*all).clone();
        all.push((film.profile, film.title));
        kept.insert(Movie, (generation, at, Arc::new(all)));
    }
    let has = |picks: &[Recommendation]| picks.iter().any(|p| p.title.imdb_id() == "tt0000002");
    let (picks, preview) = rec
        .preview_snapshot_cached(Movie, &history, NOW, 100, Vec::new(), &settings)
        .await;
    assert!(!has(&picks) && !has(&preview.rank(&settings, 100).picks));
    assert_eq!(
        preview.rank(&settings, 100).candidates,
        before.rank(&settings, 100).candidates
    );
    clock.set(day("2027-03-05"));
    assert!(has(&preview.rank(&settings, 100).picks));
}

/// Titles rated below 5 are never shown, whatever the settings, so they must
/// not take the lookups of others either.
#[tokio::test]
async fn poorly_rated_titles_take_no_lookups_when_the_rating_is_switched_off() {
    // The poor ones come first wherever nothing else decides.
    let titles = two_halves(Signal::Rating, true, 161);
    let (base, asked) = serve(move |path: &str| {
        let mut body = titles(path);
        let worsen = |t: &mut Value| {
            if t["vote_average"] == json!(6.5) {
                t["vote_average"] = json!(3.5);
            }
        };
        if let Some(rows) = body.get_mut("results").and_then(Value::as_array_mut) {
            rows.iter_mut().for_each(worsen);
        } else {
            worsen(&mut body);
        }
        body
    })
    .await;
    let catalog = Arc::new(CatalogClient::with_tmdb_base("t", &base, None, false).unwrap());
    let mut settings = RecommendSettings::default();
    settings.weights.rating = 0.0;
    let picks = Recommender::new(catalog)
        .for_you_with_settings(Movie, &[watched(Movie, 1)], NOW, 20, Vec::new(), &settings)
        .await;
    assert_eq!(picks.len(), 20);
    // The liked movie and the 80 good ones.
    let asked = asked.lock().unwrap();
    let looked_up: HashSet<_> = asked
        .iter()
        .filter(|p| p.starts_with("/3/movie/"))
        .collect();
    assert_eq!(looked_up.len(), 81);
}

/// Places of movie 2 in More Like This for movie 1 and in the Top picks of
/// someone who watched it, both on Christmas Eve 2026.
async fn places_of_2(new: impl Fn() -> CatalogClient) -> [Option<usize>; 2] {
    let started = || {
        let catalog = new();
        let day = phoenix_core::Day::parse("2026-12-24").unwrap();
        catalog.clock().set(day);
        Arc::new(catalog)
    };
    let (catalog, no_one) = (started(), HashSet::new());
    let alike = match catalog.provider() {
        MetadataProvider::Tmdb => catalog.similar_movies("tt0000001", &no_one, 20).await,
        // Asks the catalog alone, not Wikidata.
        _ => {
            catalog
                .similar_movies_from_history("tt0000001", &no_one, 20)
                .await
        }
    };
    let alike: Vec<String> = alike.unwrap().into_iter().map(|m| m.imdb_id).collect();
    let settings = RecommendSettings::default();
    let (picks, preview) = Recommender::new(started())
        .preview_snapshot(Movie, &[watched(Movie, 1)], NOW, 20, Vec::new(), &settings)
        .await;
    let ids = |picks: &[Recommendation]| -> Vec<String> {
        let ids = picks.iter().map(|p| p.title.imdb_id().to_owned());
        ids.collect()
    };
    let picks = ids(&picks);
    // The preview in Settings shows what Home does.
    assert_eq!(ids(&preview.rank(&settings, 20).picks), picks);
    // The others take its place.
    assert!(!alike.is_empty() && !picks.is_empty());
    [alike, picks].map(|row| row.iter().position(|id| id == "tt0000002"))
}

#[tokio::test]
async fn a_day_only_one_tmdb_list_has_is_not_forgotten() {
    // What the one list with the day says, and the movie's own details.
    for (listed, own, out) in [
        (None, None, true),
        (Some("2026-03-05"), None, true),
        (Some("2027-03-05"), None, false),
        (Some("2027-03-05"), Some("2027-03-05"), false),
        (None, Some("2027-03-05"), false),
    ] {
        let films = two_halves(Signal::Rating, true, 9);
        let (base, asked) = serve(move |path| {
            let mut answer = films(path);
            if answer["id"] == 2 {
                answer["release_date"] = json!(own);
            } else if let Some(rows) = answer["results"].as_array_mut()
                && !rows.is_empty()
            {
                // Its own subject's list has the day, every other list has the
                // movie too, but without.
                if rows[0]["id"] == 2 {
                    rows[0]["release_date"] = json!(listed);
                } else {
                    let mut again = films("/3/movie/2");
                    again["release_date"] = Value::Null;
                    rows.push(again);
                }
            }
            answer
        })
        .await;
        let new = || CatalogClient::with_tmdb_base("t", &base, None, false).unwrap();
        let shown = places_of_2(new).await.map(|place| place.is_some());
        assert_eq!(shown, [out; 2], "list {listed:?}, details {own:?}");
        let looked_up = asked
            .lock()
            .unwrap()
            .iter()
            .any(|p| p.starts_with("/3/movie/2?"));
        assert_eq!(looked_up, listed != Some("2027-03-05"), "a wasted lookup");
    }
}

/// A Stremio catalog with movie 1 and what `list`, `search` and `details` say
/// about movie 2 (all: that it is of 2026). Movie 3 is out.
fn stremio(
    list: Option<&'static str>,
    search: Option<(bool, Option<&'static str>)>,
    details: Option<&'static str>,
) -> impl Fn(&str) -> Value {
    let movie = |id: u8, day: Option<&str>| {
        json!({
            "imdb_id": format!("tt000000{id}"), "type": "movie", "name": format!("Story{id}"),
            "genres": ["Drama"], "director": ["Ann Maker"], "releaseInfo": "2026",
            "imdbRating": "7.5", "released": day.map(|d| format!("{d}T00:00:00.000Z")),
        })
    };
    move |path| {
        let out = Some("2026-02-01");
        for (id, day) in [(1, out), (2, details), (3, out)] {
            if path.contains(&format!("/meta/movie/tt000000{id}")) {
                return json!({ "meta": movie(id, day) });
            }
        }
        let rows = if path.contains("search=") {
            let hit = search.map(|(full, day)| {
                let mut hit = movie(2, day);
                if !full {
                    hit["genres"] = json!([]);
                }
                hit
            });
            hit.into_iter().collect()
        } else if path.contains("/catalog/movie/") {
            vec![movie(2, list), movie(3, out)]
        } else {
            Vec::new()
        };
        json!({ "metas": rows })
    }
}

#[tokio::test]
async fn a_day_only_one_stremio_answer_has_is_not_forgotten() {
    let (past, ahead) = (Some("2026-02-01"), Some("2026-12-29"));
    for (list, search, details, out) in [
        // Nobody knows the day: nothing says that it isn't out.
        (None, None, None, true),
        (past, None, None, true),
        (ahead, None, None, false),
        // The search has the same movie, full or not, without the day.
        (ahead, Some((true, None)), None, false),
        (ahead, Some((false, None)), None, false),
        (None, Some((true, ahead)), None, false),
        // Lists that disagree: the later day.
        (past, Some((true, ahead)), None, false),
        // Only the details know.
        (None, None, ahead, false),
        (None, Some((false, None)), ahead, false),
        (None, None, past, true),
    ] {
        let (base, asked) = serve(stremio(list, search, details)).await;
        let base = base.trim_end_matches("/3");
        let new = || CatalogClient::with_options(Some(base), None).unwrap();
        let shown = places_of_2(new).await.map(|place| place.is_some());
        let case = format!("list {list:?}, search {search:?}, details {details:?}");
        assert_eq!(shown, [out; 2], "{case}");
        // Its details are only asked for when no list has the day.
        let asked = asked.lock().unwrap();
        let lookups = asked.iter().filter(|p| p.contains("/meta/movie/tt0000002"));
        let known = list.or(search.and_then(|(_, day)| day)).is_some();
        assert_eq!(lookups.count(), if known { 0 } else { 2 }, "{case}");
    }
}

#[tokio::test]
async fn few_details_are_asked_for_to_find_out_what_is_released() {
    // Sixty movies of this year without a day. Every other one of the best is
    // still ahead, as only its details tell.
    let ahead = |id: usize| id % 2 == 0 && id < 40;
    let movie = move |id: usize, full: bool| {
        let day = match (full, ahead(id)) {
            (false, _) => None,
            (_, true) => Some("2026-12-29T00:00:00.000Z"),
            (_, false) => Some("2026-02-01T00:00:00.000Z"),
        };
        json!({
            "imdb_id": format!("tt{id:07}"), "type": "movie", "name": format!("Story{id}"),
            "genres": ["Drama"], "director": [format!("Maker {id}")], "releaseInfo": "2026",
            "imdbRating": format!("{:.1}", 9.0 - 0.05 * id as f32), "released": day,
        })
    };
    let (base, asked) = serve(move |path| {
        if let Some((_, id)) = path.split_once("/meta/movie/tt") {
            let id = id.trim_end_matches(".json").parse().unwrap();
            return json!({ "meta": movie(id, true) });
        }
        let rows = if path.contains("search=") || path.contains("skip=") {
            0..0
        } else {
            2..62
        };
        json!({ "metas": rows.map(|id| movie(id, false)).collect::<Vec<_>>() })
    })
    .await;
    let catalog =
        Arc::new(CatalogClient::with_options(Some(base.trim_end_matches("/3")), None).unwrap());
    catalog
        .clock()
        .set(phoenix_core::Day::parse("2026-12-24").unwrap());
    // Only of these movies: the facts that come with the app name others.
    let lookups = |asked: &Asked| {
        let asked = std::mem::take(&mut *asked.lock().unwrap());
        let ids = asked.iter().filter_map(|p| p.split_once("/meta/movie/tt"));
        let ids = ids.map(|(_, id)| id.trim_end_matches(".json").parse::<usize>().unwrap());
        ids.filter(|id| (2..62).contains(id)).count()
    };
    let row = catalog
        .similar_movies_from_history("tt0000001", &HashSet::new(), 10)
        .await
        .unwrap();
    let id = |id: &str| id[2..].parse::<usize>().unwrap();
    assert_eq!(row.len(), 10);
    assert!(row.iter().all(|m| !ahead(id(&m.imdb_id))), "{row:?}");
    let first = lookups(&asked);
    assert!((10..=20).contains(&first), "{first} lookups");
    // They are known now, also for the picks.
    catalog
        .similar_movies_from_history("tt0000001", &HashSet::new(), 10)
        .await
        .unwrap();
    assert_eq!(lookups(&asked), 0);
    let rec = Recommender::new(catalog);
    let picks = picks(&rec, &[watched(Movie, 1)]).await;
    assert!(
        !picks.is_empty() && picks.iter().all(|p| !ahead(id(p))),
        "{picks:?}"
    );
    assert!(lookups(&asked) <= 20);
}

/// Movie 1 has four subjects. Movies 2 and 3 share three of them, which count
/// exactly the same, and go for the last of sixty lookups. The subjects' lists
/// answer in the order of `arrival`.
fn a_tie(arrival: [usize; 4]) -> impl Fn(&str) -> Value {
    let listed = |id: usize| {
        json!({
            "id": id, "title": format!("Ordinary{id}"), "genre_ids": [18],
            "original_language": "en", "vote_average": 7.0, "vote_count": 1500,
        })
    };
    move |path| {
        if path.starts_with("/3/find/") {
            return json!({"movie_results": [{"id": 1}], "tv_results": []});
        }
        if let Some(id) = path.strip_prefix("/3/movie/") {
            let id: usize = id.split('?').next().unwrap().parse().unwrap();
            let has = |subject: &usize| match id {
                1 => true,
                2 => *subject != 703,
                3 => *subject != 702,
                _ => *subject == 700 && id < 18,
            };
            let subjects = (700..704).filter(has);
            let subjects = subjects.map(|k| json!({"id": k, "name": format!("invented{k}")}));
            let mut film = listed(id);
            film["imdb_id"] = json!(format!("tt{:07}", 9_000_000 + id));
            film["genres"] = json!([{"id": 18, "name": "Drama"}]);
            film["keywords"] = json!({"keywords": subjects.collect::<Vec<_>>()});
            return film;
        }
        let (mut films, mut total) = (Vec::new(), 5000);
        if let Some((_, subject)) = path.split_once("with_keywords=") {
            let subject: usize = subject.split('&').next().unwrap().parse().unwrap();
            let turn = arrival.iter().position(|s| *s == subject).unwrap();
            std::thread::sleep(Duration::from_millis(40 * turn as u64));
            total = [100, 303, 508, 508][subject - 700];
            // Nothing more is known of these two until they are looked up.
            let bare = (2..4).filter(|id| subject != 705 - id);
            films.extend(bare.map(|id| json!({ "id": id })));
            if subject == 700 {
                films.extend((10..18).map(listed));
            }
        } else if path.contains("/discover/movie") {
            let first = match path {
                p if p.contains("popularity") => 50,
                p if p.contains("page=2") => 30,
                _ => 10,
            };
            films.extend((first..(first + 20).min(69)).map(listed));
        }
        json!({"page": 1, "total_pages": 10, "total_results": total, "results": films})
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn rows_do_not_depend_on_what_answers_first() {
    let mut rows = Vec::new();
    // What both share comes between what only one of them has: added up as it
    // arrives, one sum is a little larger than the other.
    for arrival in [[700, 702, 701, 703], [700, 703, 701, 702]] {
        let (base, _) = serve(a_tie(arrival)).await;
        let new = || Arc::new(CatalogClient::with_tmdb_base("t", &base, None, false).unwrap());
        let (seed, no_one) = ("tt9000001", HashSet::new());
        let alike = new().similar_movies(seed, &no_one, 20).await.unwrap();
        let alike: Vec<String> = alike.into_iter().map(|m| m.imdb_id).collect();
        assert_eq!(alike.len(), 20);
        let history = [watched(Movie, 9_000_001)];
        let settings = RecommendSettings::default();
        let picks = Recommender::new(new())
            .for_you_with_settings(Movie, &history, NOW, 20, Vec::new(), &settings)
            .await;
        let picks: Vec<String> = picks.iter().map(|p| p.title.imdb_id().to_owned()).collect();
        assert!(!picks.is_empty());
        rows.push((alike, picks));
    }
    assert_eq!(rows[0], rows[1]);
}
