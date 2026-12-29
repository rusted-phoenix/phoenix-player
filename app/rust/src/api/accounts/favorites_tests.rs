//! Favorites against a Trakt that takes watched titles off the watchlist.
//! Every test looks at what is stored and at what was really sent, not only at
//! the counts a sync reports.
#![allow(clippy::unwrap_used)]

use super::tests::trakt_account;
use super::*;
use axum::{
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json, Router,
};
use phoenix_store::JsonFileStore;
use serde_json::{json, Value};

pub(super) const FILM: &str = "tt0000101";
pub(super) const OTHER_FILM: &str = "tt0000102";
pub(super) const SHOW: &str = "tt0000201";
pub(super) const OTHER_SHOW: &str = "tt0000202";
/// When the favorites of these tests were added on both sides.
pub(super) const LISTED: i64 = 1_700_000_000;
/// When something was watched on Trakt.
pub(super) const SEEN: i64 = 1_750_000_000;

/// One write the fake got: path and body.
type Write = (String, Value);

/// What the fake Trakt has, and what it does wrong.
#[derive(Default, Clone)]
pub(super) struct Fake {
    /// Id → listed at.
    pub(super) watchlist: BTreeMap<String, i64>,
    /// Watched movies: id → last watched at.
    pub(super) movies: BTreeMap<String, i64>,
    /// How often each watched title or episode (`tt…:S01E02`) was played.
    pub(super) plays: BTreeMap<String, u32>,
    /// Watched episodes: (show, season, episode) → last watched at.
    pub(super) episodes: BTreeMap<(String, u32, u32), i64>,
    /// Aired episodes per show, all in season 1 (3 when not named).
    pub(super) aired: HashMap<String, u32>,
    /// Shows whose entry in the watched list has no IMDb id.
    pub(super) no_imdb: HashSet<String>,
    /// Titles it doesn't know.
    pub(super) unknown: HashSet<String>,
    /// `METHOD /path` starts that answer 500.
    pub(super) broken: Vec<String>,
    /// `METHOD /path` starts that are answered only after so many milliseconds.
    /// What they do is done at once.
    pub(super) slow: Vec<(String, u64)>,
    /// Answers 429 with this `Retry-After` to the next writes.
    pub(super) refusals: Vec<&'static str>,
    /// Watched titles leave the watchlist.
    pub(super) drops_watched: bool,
    /// What it accepts isn't in its lists yet.
    pub(super) lagging: bool,
    /// What its lists still show ([`Fake::lag_behind`]).
    late: Option<Box<Fake>>,
    /// Its clock, for tests in which the order of writes counts.
    pub(super) clock: Option<i64>,
    pub(super) writes: Vec<Write>,
    pub(super) reads: Vec<String>,
}

impl Fake {
    pub(super) fn is_show(id: &str) -> bool {
        id.starts_with("tt00002")
    }

    fn ids(list: &Value) -> Vec<String> {
        list.as_array()
            .into_iter()
            .flatten()
            .map(|e| e["ids"]["imdb"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The date of what it is told now.
    fn now(&self, otherwise: i64) -> i64 {
        self.clock.unwrap_or(otherwise)
    }

    pub(super) fn watch(&mut self, id: &str, ep: Option<(u32, u32)>, at: i64) {
        let key = ep.map_or_else(|| id.to_owned(), |(s, e)| episode_watched_key(id, s, e));
        *self.plays.entry(key).or_default() += 1;
        match ep {
            Some((s, e)) => self.episodes.insert((id.to_owned(), s, e), at),
            None => self.movies.insert(id.to_owned(), at),
        };
        if self.drops_watched {
            self.watchlist.remove(id);
        }
    }

    fn watched_shows(&self) -> Value {
        let shows: BTreeSet<&String> = self.episodes.keys().map(|(id, _, _)| id).collect();
        let entries = shows.into_iter().map(|id| {
            let eps: Vec<Value> = self
                .episodes
                .iter()
                .filter(|((show, season, _), _)| show == id && *season == 1)
                .map(|((_, _, e), at)| json!({ "number": e, "plays": 1, "last_watched_at": iso(*at) }))
                .collect();
            let trakt = id[2..].parse::<u64>().unwrap();
            let ids = if self.no_imdb.contains(id) {
                json!({ "trakt": trakt })
            } else {
                json!({ "trakt": trakt, "imdb": id })
            };
            let last = self
                .episodes
                .iter()
                .filter(|((show, _, _), _)| show == id)
                .map(|(_, at)| *at)
                .max()
                .unwrap();
            json!({
                "last_watched_at": iso(last),
                "show": { "title": id, "aired_episodes": self.aired.get(id).unwrap_or(&3), "ids": ids },
                "seasons": [{ "number": 1, "episodes": eps }]
            })
        });
        Value::Array(entries.collect())
    }

    /// From now on its lists stay as they are, whatever it is told.
    pub(super) fn lag_behind(&mut self) {
        self.late = Some(Box::new(self.clone()));
    }

    /// Its lists have caught up.
    pub(super) fn catch_up(&mut self) {
        self.late = None;
    }

    fn get(&self, path: &str) -> Value {
        if let Some(late) = &self.late {
            return late.get(path);
        }
        let listed = |shows: bool| -> Value {
            self.watchlist
                .iter()
                .filter(|(id, _)| Self::is_show(id) == shows)
                .map(|(id, at)| {
                    let field = if shows { "show" } else { "movie" };
                    json!({ "listed_at": iso(*at), field: { "title": id, "ids": { "imdb": id } } })
                })
                .collect()
        };
        match path {
            "/sync/watchlist/movies" => listed(false),
            "/sync/watchlist/shows" => listed(true),
            "/sync/watched/movies" => self
                .movies
                .iter()
                .map(|(id, at)| {
                    json!({ "plays": 1, "last_watched_at": iso(*at),
                            "movie": { "title": id, "ids": { "imdb": id } } })
                })
                .collect(),
            "/sync/watched/shows" => self.watched_shows(),
            _ if path.starts_with("/search/imdb/") => {
                let id = path.rsplit('/').next().unwrap();
                if self.unknown.contains(id) {
                    json!([])
                } else {
                    json!([{ "show": { "ids": { "trakt": id[2..].parse::<u64>().unwrap() } } }])
                }
            }
            _ if path.ends_with("/progress/watched") => {
                let id = path.split('/').nth(2).unwrap();
                let eps: Vec<Value> = (1..=*self.aired.get(id).unwrap_or(&3))
                    .map(|n| {
                        let done = self.episodes.contains_key(&(id.to_owned(), 1, n));
                        json!({ "number": n, "completed": done })
                    })
                    .collect();
                json!({ "seasons": [{ "number": 1, "episodes": eps }] })
            }
            _ => panic!("unexpected read {path}"),
        }
    }

    fn post(&mut self, path: &str, body: &Value) -> Value {
        if path.starts_with("/scrobble/") {
            let done = path == "/scrobble/stop" && body["progress"].as_f64().unwrap() >= 80.0;
            if let (true, Some(id)) = (done, body["movie"]["ids"]["imdb"].as_str()) {
                self.watch(id, None, self.now(SEEN + 700));
            } else if let (true, Some(id)) = (done, body["show"]["ids"]["imdb"].as_str()) {
                let n = |k: &str| u32::try_from(body["episode"][k].as_u64().unwrap()).unwrap();
                self.watch(id, Some((n("season"), n("number"))), self.now(SEEN + 700));
            }
            return json!({});
        }
        let titles = || Self::ids(&body["movies"]).into_iter();
        let shows = body["shows"].as_array().cloned().unwrap_or_default();
        let mut added = (0, 0, 0);
        let mut missing = Vec::new();
        for id in titles() {
            if self.unknown.contains(&id) {
                missing.push(json!({ "ids": { "imdb": id } }));
                continue;
            }
            added.0 += 1;
            if self.lagging {
                continue;
            }
            match path {
                "/sync/watchlist" => {
                    let now = self.now(SEEN + 500);
                    self.watchlist.entry(id).or_insert(now);
                }
                "/sync/watchlist/remove" => {
                    self.watchlist.remove(&id);
                }
                "/sync/history" => self.watch(&id, None, self.now(SEEN + 600)),
                "/sync/history/remove" => {
                    self.movies.remove(&id);
                    self.plays.remove(&id);
                }
                _ => panic!("unexpected write {path}"),
            }
        }
        for show in &shows {
            let id = show["ids"]["imdb"].as_str().unwrap().to_owned();
            let mut eps = Vec::new();
            for s in show["seasons"].as_array().into_iter().flatten() {
                for e in s["episodes"].as_array().into_iter().flatten() {
                    let n = |v: &Value| u32::try_from(v["number"].as_u64().unwrap()).unwrap();
                    eps.push((n(s), n(e)));
                }
            }
            match path {
                "/sync/watchlist" => {
                    added.1 += 1;
                    let now = self.now(SEEN + 500);
                    self.watchlist.entry(id).or_insert(now);
                }
                "/sync/watchlist/remove" => {
                    self.watchlist.remove(&id);
                }
                "/sync/history" => {
                    for ep in eps {
                        added.2 += 1;
                        self.watch(&id, Some(ep), self.now(SEEN + 600));
                    }
                }
                "/sync/history/remove" if show["seasons"].is_null() => {
                    self.episodes.retain(|(show, _, _), _| *show != id);
                    self.plays.retain(|key, _| !key.starts_with(&id));
                }
                "/sync/history/remove" => {
                    for (s, e) in eps {
                        self.plays.remove(&episode_watched_key(&id, s, e));
                        self.episodes.remove(&(id.clone(), s, e));
                    }
                }
                _ => panic!("unexpected write {path}"),
            }
        }
        json!({
            "added": { "movies": added.0, "shows": added.1, "episodes": added.2 },
            "not_found": { "movies": missing, "shows": [] }
        })
    }
}

/// `secs` as Trakt writes it.
fn iso(secs: i64) -> String {
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil from days, H. Hinnant's algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (h, m, s) = (rest / 3600, rest / 60 % 60, rest % 60);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}.000Z")
}

type Shared = Arc<StdMutex<Fake>>;

async fn answer(State(fake): State<Shared>, request: Request) -> Response {
    let (head, body) = request.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    let path = head.uri.path().to_owned();
    let what = format!("{} {path}", head.method);
    let (answer, slow) = {
        let mut fake = fake.lock().unwrap();
        let slow = fake.slow.iter().find(|(start, _)| what.starts_with(start));
        let slow = slow.map_or(0, |(_, ms)| *ms);
        (answer_now(&mut fake, &head, &path, &bytes), slow)
    };
    tokio::time::sleep(Duration::from_millis(slow)).await;
    answer
}

fn answer_now(
    fake: &mut Fake,
    head: &axum::http::request::Parts,
    path: &str,
    bytes: &[u8],
) -> Response {
    let what = format!("{} {path}", head.method);
    let post = head.method == axum::http::Method::POST;
    let body: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
    if post && !fake.refusals.is_empty() {
        let wait = fake.refusals.remove(0);
        return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", wait)]).into_response();
    }
    if post {
        fake.writes.push((path.to_owned(), body.clone()));
    } else {
        fake.reads.push(path.to_owned());
    }
    if fake.broken.iter().any(|b| what.starts_with(b.as_str())) {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let answer = if post {
        fake.post(path, &body)
    } else {
        fake.get(path)
    };
    Json(answer).into_response()
}

/// A Trakt account and a library on disk that already know each other.
pub(super) struct Rig {
    fake: Shared,
    base: String,
    pub(super) acct: TraktAccount,
    pub(super) store: JsonFileStore,
    path: std::path::PathBuf,
    turn: Option<tokio::sync::MutexGuard<'static, ()>>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        // The other device shares the folder of the one that made it.
        if let (true, Some(dir)) = (self.turn.is_some(), self.path.parent()) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

impl Rig {
    /// Starts with `favorites` on both sides, after one finished sync.
    pub(super) async fn new(name: &str, favorites: &[&str]) -> Self {
        let rig = Self::unsynced(name, favorites).await;
        for id in favorites {
            rig.trakt().watchlist.insert((*id).to_owned(), LISTED);
        }
        let report = rig.sync().await;
        assert_eq!(report.removed_here + report.pushed_bookmarks, 0);
        assert!(rig.take_writes().is_empty(), "both sides are the same");
        rig
    }

    /// Starts with `favorites` here only and no sync so far.
    async fn unsynced(name: &str, favorites: &[&str]) -> Self {
        let turn = crate::previews::TEST_TURN.lock().await;
        changes::forget_all();
        let fake = Shared::new(StdMutex::new(Fake {
            drops_watched: true,
            ..Fake::default()
        }));
        let app = Router::new().fallback(answer).with_state(fake.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let dir = std::env::temp_dir().join(format!("phoenix-favs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("state.json");
        let store = JsonFileStore::open(&path).unwrap();
        store
            .add_favorites(favorites.iter().map(|id| title(id, LISTED)).collect())
            .unwrap();
        Self {
            fake,
            acct: trakt_account(&base),
            base,
            store,
            path,
            turn: Some(turn),
        }
    }

    /// Another device with the same account, after its first sync.
    async fn other_device(&self) -> Self {
        assert!(self.turn.is_some());
        let path = self.path.with_file_name("other.json");
        let other = Self {
            fake: self.fake.clone(),
            base: self.base.clone(),
            acct: trakt_account(&self.base),
            store: JsonFileStore::open(&path).unwrap(),
            path,
            turn: None,
        };
        other.sync().await;
        other
    }

    /// The Favorites button, and what it sends to Trakt.
    pub(super) async fn toggle_favorite(&self, id: &str, at: i64) {
        let (item, list) = (title(id, at), TraktList::Watchlist);
        let telling = Telling::new(&self.acct, vec![change_key(WATCHLIST, id, None)]);
        let added = self.store.toggle_favorite(item.clone()).unwrap();
        self.date_changes();
        push_toggle(&self.acct, &self.store, telling, &item, list, added).await;
    }

    /// The Watched button of a title, and what it sends to Trakt.
    pub(super) async fn toggle_watched(&self, id: &str, at: i64) {
        let (item, list) = (title(id, at), TraktList::History);
        let telling = Telling::new(&self.acct, vec![change_key(HISTORY, id, None)]);
        let added = self.store.toggle_watched(item.clone()).unwrap();
        self.date_changes();
        push_toggle(&self.acct, &self.store, telling, &item, list, added).await;
    }

    /// The Watched button of an episode, and what it sends to Trakt.
    pub(super) async fn toggle_episode(&self, id: &str, episode: u32) {
        let episodes = [(1, episode)];
        let telling = Telling::new(&self.acct, episode_keys(id, &episodes));
        let added = self.store.toggle_episode_watched(id, 1, episode).unwrap();
        self.date_changes();
        push_episodes(&self.acct, &self.store, telling, id, &episodes, added).await;
    }

    /// Dates what was just changed here by the clock of these tests, on which
    /// Trakt's dates are, too.
    pub(super) fn date_changes(&self) {
        let (now, clock) = (now_unix(), self.trakt().now(SEEN + 500));
        self.store
            .update_synced_sets(&mut |sets| {
                let mut sets = sets?;
                let changes = sets.changed.values_mut();
                changes
                    .filter(|c| (now - c.at).abs() < 3_600)
                    .for_each(|c| c.at = clock);
                Some(sets)
            })
            .unwrap();
    }

    /// More time has passed than Trakt's lists need to catch up.
    pub(super) fn hours_later(&mut self) {
        self.restart();
        self.store
            .update_synced_sets(&mut |sets| {
                let mut sets = sets?;
                let changes = sets.changed.values_mut();
                let told = changes.flat_map(|c| [&mut c.told, &mut c.told_before]);
                told.flatten().for_each(|at| *at -= 4 * 3_600);
                Some(sets)
            })
            .unwrap();
    }

    /// What was sent to the watchlist.
    fn take_watchlist_writes(&self) -> Vec<Write> {
        let mut writes = self.take_writes();
        writes.retain(|(path, _)| path.starts_with("/sync/watchlist"));
        writes
    }

    pub(super) fn trakt(&self) -> std::sync::MutexGuard<'_, Fake> {
        self.fake.lock().unwrap()
    }

    pub(super) async fn sync(&self) -> TraktSyncReportItem {
        sync_with_trakt(&self.acct, &self.store).await.unwrap()
    }

    /// The app was closed and opened: the library as it is on disk, and
    /// nothing left of what this run sent.
    pub(super) fn restart(&mut self) {
        self.store = JsonFileStore::open(&self.path).unwrap();
        changes::forget_all();
    }

    pub(super) fn take_writes(&self) -> Vec<Write> {
        std::mem::take(&mut self.trakt().writes)
    }

    pub(super) fn favorite(&self, id: &str) -> Option<i64> {
        let favorites = self.store.list_favorites();
        Some(favorites.iter().find(|m| m.imdb_id == id)?.added_at)
    }

    pub(super) fn watched(&self, id: &str) -> Option<i64> {
        let watched = self.store.list_watched();
        Some(watched.iter().find(|m| m.imdb_id == id)?.added_at)
    }

    /// Syncs over and over, restarting in between, and fails when a sync sends
    /// anything, says it did something, or changes the library.
    pub(super) async fn stays_as_it_is(&mut self) {
        let library = |s: &JsonFileStore| {
            let dates = s.list_watched_episode_dates();
            (s.list_favorites(), s.list_watched(), dates)
        };
        let before = library(&self.store);
        for round in 0..6 {
            if round % 2 == 1 {
                self.restart();
            }
            let report = self.sync().await;
            assert_eq!(self.take_writes(), [], "round {round} sent something");
            assert_eq!(done(&report), 0, "round {round} did something");
            assert_eq!(library(&self.store), before, "round {round}");
        }
    }
}

/// Everything a report counts.
pub(super) fn done(r: &TraktSyncReportItem) -> u32 {
    r.imported_bookmarks
        + r.imported_watched
        + r.imported_episodes
        + r.imported_shows
        + r.pushed_bookmarks
        + r.pushed_watched
        + r.pushed_episodes
        + r.pushed_shows
        + r.removed_here
        + r.removed_on_trakt
}

pub(super) fn title(id: &str, at: i64) -> StoredMedia {
    let kind = if Fake::is_show(id) {
        TraktKind::Show
    } else {
        TraktKind::Movie
    };
    to_stored(&TraktMedia {
        kind,
        imdb_id: id.into(),
        title: id.into(),
        year: None,
        at: Some(at),
        plays: None,
    })
}

#[test]
fn the_fake_writes_times_the_way_they_are_read() {
    for at in [0, 951_782_400, LISTED, SEEN + 86_399] {
        assert_eq!(phoenix_trakt::parse_trakt_time(&iso(at)), Some(at));
    }
}

#[tokio::test]
async fn a_favorite_movie_watched_here_stays_a_favorite() {
    let mut rig = Rig::new("movie-here", &[FILM]).await;
    rig.store.add_watched(vec![title(FILM, SEEN)]).unwrap();
    rig.trakt().watch(FILM, None, SEEN);

    let report = rig.sync().await;
    assert_eq!(rig.favorite(FILM), Some(LISTED));
    assert_eq!(rig.watched(FILM), Some(SEEN));
    assert_eq!(rig.take_writes(), []);
    assert_eq!(done(&report), 0);
    rig.stays_as_it_is().await;
    assert_eq!(rig.favorite(FILM), Some(LISTED));
}

#[tokio::test]
async fn a_favorite_movie_watched_elsewhere_stays_a_favorite() {
    let mut rig = Rig::new("movie-there", &[FILM]).await;
    rig.trakt().watch(FILM, None, SEEN);

    let report = rig.sync().await;
    assert_eq!(rig.favorite(FILM), Some(LISTED));
    assert_eq!(rig.watched(FILM), Some(SEEN), "the history came along");
    assert_eq!((report.imported_watched, done(&report)), (1, 1));
    assert_eq!(rig.take_writes(), []);
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn a_favorite_movie_whose_watch_is_still_to_be_sent_stays_a_favorite() {
    let mut rig = Rig::new("movie-offline", &[FILM]).await;
    rig.store.add_watched(vec![title(FILM, SEEN)]).unwrap();

    // Trakt hears of it in this sync and drops the title after it answered.
    let report = rig.sync().await;
    assert_eq!((report.pushed_watched, done(&report)), (1, 1));
    assert!(rig.trakt().watchlist.is_empty());
    assert_eq!(rig.take_writes().len(), 1, "the history alone");
    rig.sync().await; // Takes Trakt's date for the watch.
    assert_eq!(rig.take_writes(), []);
    assert_eq!(rig.favorite(FILM), Some(LISTED));
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn a_favorite_show_stays_a_favorite_after_one_episode() {
    let mut rig = Rig::new("show-one", &[SHOW]).await;
    rig.store
        .import_episodes(vec![(format!("{SHOW}:S01E01"), Some(SEEN))])
        .unwrap();
    rig.trakt().watch(SHOW, Some((1, 1)), SEEN);

    let report = rig.sync().await;
    assert_eq!(rig.favorite(SHOW), Some(LISTED));
    assert_eq!((rig.take_writes(), done(&report)), (vec![], 0));
    assert_eq!(rig.watched(SHOW), None, "not watched to the end");
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn a_favorite_show_watched_elsewhere_stays_a_favorite() {
    let mut rig = Rig::new("show-there", &[SHOW]).await;
    rig.trakt().watch(SHOW, Some((1, 2)), SEEN);

    let report = rig.sync().await;
    assert_eq!(rig.favorite(SHOW), Some(LISTED));
    assert_eq!((report.imported_episodes, done(&report)), (1, 1));
    assert_eq!(rig.take_writes(), []);
    assert_eq!(
        rig.store.list_watched_episode_dates()[&format!("{SHOW}:S01E02")],
        SEEN
    );
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn a_favorite_show_watched_to_the_end_stays_a_favorite() {
    let mut rig = Rig::new("show-done", &[SHOW, OTHER_SHOW]).await;
    // One finished elsewhere, one marked here with no word on its episodes.
    for e in 1..=3 {
        rig.trakt()
            .watch(SHOW, Some((1, e)), SEEN + i64::from(e) * 60);
        rig.trakt().watch(OTHER_SHOW, Some((1, e)), SEEN);
    }
    rig.store
        .add_watched(vec![title(OTHER_SHOW, SEEN)])
        .unwrap();

    rig.sync().await;
    assert_eq!(rig.favorite(SHOW), Some(LISTED));
    assert_eq!(rig.favorite(OTHER_SHOW), Some(LISTED));
    assert_eq!(rig.watched(SHOW), Some(SEEN + 180), "Trakt's last watch");
    assert_eq!(rig.take_writes(), []);
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn only_the_unwatched_favorite_removed_on_trakt_goes() {
    let mut rig = Rig::new("mixed", &[FILM, OTHER_FILM, SHOW, OTHER_SHOW]).await;
    rig.trakt().watch(FILM, None, SEEN);
    rig.trakt().watch(SHOW, Some((1, 1)), SEEN);
    // Taken off by hand, never watched.
    rig.trakt().watchlist.clear();

    let report = rig.sync().await;
    assert_eq!(report.removed_here, 2);
    assert_eq!(rig.favorite(FILM), Some(LISTED));
    assert_eq!(rig.favorite(SHOW), Some(LISTED));
    assert_eq!(rig.favorite(OTHER_FILM), None);
    assert_eq!(rig.favorite(OTHER_SHOW), None);
    assert_eq!(rig.take_writes(), []);
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn a_favorite_sent_with_the_button_and_watched_before_a_sync_is_not_sent_back() {
    let mut rig = Rig::new("button-then-watched", &[OTHER_FILM]).await;
    rig.toggle_favorite(FILM, LISTED + 10).await;
    rig.toggle_favorite(SHOW, LISTED + 10).await;
    assert_eq!(rig.take_watchlist_writes().len(), 2);
    // Watched on another device before this one syncs.
    rig.trakt().watch(FILM, None, SEEN);
    rig.trakt().watch(SHOW, Some((1, 1)), SEEN);
    rig.restart();

    rig.sync().await;
    assert_eq!(rig.take_watchlist_writes(), []);
    assert_eq!(rig.favorite(FILM), Some(LISTED + 10));
    assert_eq!(rig.favorite(SHOW), Some(LISTED + 10));
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn a_button_pressed_during_a_sync_remembers_the_date_that_sync_set() {
    let mut rig = Rig::new("button-in-sync", &[FILM]).await;
    // Trakt's list has another date by now, which the sync under way takes over
    // while the button's answer waits for it to end.
    rig.trakt().watchlist.insert(FILM.into(), LISTED + 50);
    let sync = rig.acct.sync_guard().await;
    let button = async {
        rig.toggle_watched(FILM, SEEN).await;
    };
    let rest = async {
        while rig.trakt().writes.is_empty() {
            tokio::task::yield_now().await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let dates = [(FILM.to_owned(), LISTED + 50)];
        assert_eq!(rig.store.redate_favorites(&dates).unwrap(), 1);
        drop(sync);
    };
    tokio::join!(button, rest);
    rig.take_writes();
    rig.restart();

    rig.sync().await;
    assert_eq!(rig.take_watchlist_writes(), [], "not added again");
    assert_eq!(rig.favorite(FILM), Some(LISTED + 50));
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn a_favorite_sent_by_a_sync_and_watched_before_the_next_is_not_sent_back() {
    let mut rig = Rig::new("sync-then-watched", &[OTHER_FILM]).await;
    rig.store.add_favorites(vec![title(FILM, LISTED)]).unwrap();
    assert_eq!(rig.sync().await.pushed_bookmarks, 1);
    rig.take_writes();
    rig.trakt().watch(FILM, None, SEEN);

    rig.sync().await;
    assert_eq!(rig.take_writes(), []);
    assert_eq!(rig.favorite(FILM), Some(LISTED));
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn marking_a_favorite_watched_by_mistake_costs_nothing() {
    for restarted in [false, true] {
        let mut rig = Rig::new("mistake", &[FILM, SHOW, OTHER_SHOW]).await;
        let mut other = rig.other_device().await;
        for _ in 0..2 {
            rig.toggle_watched(FILM, SEEN).await;
            rig.toggle_watched(SHOW, SEEN).await;
            rig.toggle_episode(OTHER_SHOW, 1).await;
        }
        assert!(rig.trakt().movies.is_empty() && rig.trakt().episodes.is_empty());
        if restarted {
            rig.restart();
        }
        rig.sync().await;
        other.sync().await;
        for device in [&rig, &other] {
            for id in [FILM, SHOW, OTHER_SHOW] {
                assert!(device.favorite(id).is_some(), "{id}, restarted {restarted}");
            }
        }
        let listed: Vec<String> = rig.trakt().watchlist.keys().cloned().collect();
        assert_eq!(listed, [FILM, SHOW, OTHER_SHOW], "unwatched again");
        // Trakt dates them anew, and both devices follow it.
        rig.restart();
        rig.sync().await;
        other.sync().await;
        rig.take_writes();
        rig.stays_as_it_is().await;
        other.stays_as_it_is().await;
    }
}

#[tokio::test]
async fn unmarking_the_last_episode_of_a_show_marked_watched_brings_it_back_too() {
    let rig = Rig::new("last-episode", &[SHOW]).await;
    let other = rig.other_device().await;
    rig.toggle_episode(SHOW, 1).await;
    rig.store.add_watched(vec![title(SHOW, SEEN)]).unwrap();
    rig.toggle_episode(SHOW, 1).await;

    assert!(rig.trakt().watchlist.contains_key(SHOW));
    other.sync().await;
    assert!(other.favorite(SHOW).is_some());
}

#[tokio::test]
async fn a_favorite_unmarked_while_the_watchlist_is_full_stays_here() {
    let mut rig = Rig::new("full", &[FILM]).await;
    rig.toggle_watched(FILM, SEEN).await;
    rig.trakt().broken = vec!["POST /sync/watchlist".into()];
    rig.toggle_watched(FILM, SEEN).await;
    assert!(rig.trakt().movies.is_empty(), "the unmark itself arrived");
    rig.trakt().broken.clear();
    rig.restart();

    rig.sync().await;
    assert_eq!(rig.favorite(FILM), Some(LISTED));
}

#[tokio::test]
async fn a_film_left_near_its_end_stays_a_favorite() {
    // Trakt counts 80 % as watched, Phoenix 90 %; Trakt's list of watched
    // titles learns of it later than its watchlist.
    let mut rig = Rig::new("left-early", &[FILM, SHOW]).await;
    let film = ScrobbleTarget::Movie {
        imdb_id: FILM.into(),
    };
    let episode = ScrobbleTarget::Episode {
        show_imdb_id: SHOW.into(),
        season: 1,
        episode: 1,
    };
    for target in [&film, &episode] {
        let report = PlayerReport::new(&rig.acct, ScrobbleAction::Stop, target.clone(), 85.0);
        report.send(&rig.acct, &rig.store).await.unwrap();
    }
    assert!(rig.trakt().watchlist.is_empty());
    let (movies, episodes) = {
        let mut fake = rig.trakt();
        let late = (fake.movies.clone(), fake.episodes.clone());
        fake.movies.clear();
        fake.episodes.clear();
        late
    };
    rig.sync().await;
    assert_eq!(rig.favorite(FILM), Some(LISTED));
    assert_eq!(rig.favorite(SHOW), Some(LISTED));

    rig.trakt().movies = movies;
    rig.trakt().episodes = episodes;
    rig.restart();
    rig.sync().await;
    assert_eq!(rig.watched(FILM), Some(SEEN + 700));
    assert_eq!(rig.take_watchlist_writes(), []);
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn unmarking_a_watched_favorite_without_a_connection_brings_it_back_to_the_watchlist() {
    let mut rig = Rig::new("unmark-offline", &[FILM, SHOW]).await;
    rig.trakt().watch(FILM, None, SEEN);
    rig.trakt().watch(SHOW, Some((1, 1)), SEEN);
    rig.sync().await;
    rig.take_writes();
    // Another watched film and episode, so the lists here aren't empty.
    rig.trakt().watch(OTHER_FILM, None, SEEN);
    rig.trakt().watch(OTHER_SHOW, Some((1, 1)), SEEN);
    rig.sync().await;
    rig.store.remove_watched(&[FILM.into()]).unwrap();
    rig.store
        .remove_watched_episodes(&[format!("{SHOW}:S01E01")])
        .unwrap();

    let report = rig.sync().await;
    assert_eq!((report.removed_on_trakt, report.pushed_bookmarks), (2, 2));
    assert_eq!(rig.favorite(FILM), Some(LISTED));
    assert_eq!(rig.favorite(SHOW), Some(LISTED));
    assert_eq!(rig.trakt().watchlist.len(), 2);
    rig.take_writes();
    rig.sync().await;
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn a_watched_favorite_removed_here_stays_removed() {
    let mut rig = Rig::new("unfavorite", &[FILM, OTHER_FILM, SHOW]).await;
    rig.trakt().watch(FILM, None, SEEN);
    rig.trakt().watch(OTHER_FILM, None, SEEN);
    rig.trakt().watch(SHOW, Some((1, 1)), SEEN);
    rig.sync().await;
    rig.restart();
    // Once with the button, once without a connection.
    rig.toggle_favorite(FILM, 0).await;
    rig.store.remove_favorites(&[SHOW.into()]).unwrap();
    rig.take_writes();

    rig.sync().await;
    assert_eq!((rig.favorite(FILM), rig.favorite(SHOW)), (None, None));
    assert_eq!(rig.favorite(OTHER_FILM), Some(LISTED));
    rig.stays_as_it_is().await;
    assert!(rig.trakt().watchlist.is_empty());
}

#[tokio::test]
async fn a_favorite_added_again_without_a_connection_is_sent() {
    // Unwatched and watched ones alike: it is a new favorite.
    let mut rig = Rig::new("again", &[FILM, OTHER_FILM, SHOW]).await;
    rig.trakt().watch(OTHER_FILM, None, SEEN);
    rig.sync().await;
    for id in [FILM, OTHER_FILM] {
        rig.toggle_favorite(id, 0).await;
    }
    rig.restart();
    rig.take_writes();
    for id in [FILM, OTHER_FILM] {
        assert!(rig.store.toggle_favorite(title(id, SEEN + 900)).unwrap());
    }

    let report = rig.sync().await;
    assert_eq!((report.pushed_bookmarks, report.removed_here), (2, 0));
    assert!(rig.favorite(FILM).is_some() && rig.favorite(OTHER_FILM).is_some());
    rig.take_writes();
    rig.sync().await;
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn a_watched_favorite_put_back_on_the_watchlist_is_synced_again() {
    let mut rig = Rig::new("reappears", &[FILM, OTHER_FILM]).await;
    rig.trakt().watch(FILM, None, SEEN);
    rig.sync().await;
    rig.trakt().watchlist.insert(FILM.into(), SEEN + 60);
    let report = rig.sync().await;
    assert_eq!((rig.favorite(FILM), done(&report)), (Some(SEEN + 60), 0));
    rig.stays_as_it_is().await;

    // Watched once more: gone from there again, still here.
    rig.trakt().watch(FILM, None, SEEN + 120);
    rig.sync().await;
    assert_eq!(rig.favorite(FILM), Some(SEEN + 60));
    assert_eq!(rig.take_writes(), []);
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn a_history_that_comes_back_empty_does_not_fill_the_watchlist() {
    let mut rig = Rig::new("empty-history", &[FILM, SHOW]).await;
    rig.trakt().watch(FILM, None, SEEN);
    rig.trakt().watch(SHOW, Some((1, 1)), SEEN);
    rig.sync().await;
    let (movies, episodes) = {
        let mut fake = rig.trakt();
        let all = (fake.movies.clone(), fake.episodes.clone());
        fake.movies.clear();
        fake.episodes.clear();
        all
    };
    rig.sync().await;
    assert_eq!(rig.take_writes(), []);
    rig.trakt().movies = movies;
    rig.trakt().episodes = episodes;
    rig.sync().await;
    assert_eq!(rig.take_writes(), []);
    assert_eq!(rig.favorite(FILM), Some(LISTED));
    rig.stays_as_it_is().await;

    // Really unwatched on Trakt: it goes back to where it was.
    rig.trakt().movies.clear();
    rig.trakt().episodes.clear();
    rig.sync().await;
    assert_eq!(rig.sync().await.pushed_bookmarks, 2);
    assert_eq!(rig.trakt().watchlist.len(), 2);
}

#[tokio::test]
async fn a_failed_show_lookup_removes_nothing_and_a_later_sync_decides() {
    let mut rig = Rig::new("lookup", &[SHOW, OTHER_SHOW, FILM]).await;
    {
        let mut fake = rig.trakt();
        // One watched, but listed without an IMDb id; one really removed.
        fake.no_imdb.insert(SHOW.into());
        fake.watch(SHOW, Some((1, 2)), SEEN);
        fake.watchlist.remove(OTHER_SHOW);
        fake.broken = vec!["GET /search/imdb".into()];
    }
    for _ in 0..3 {
        let report = rig.sync().await;
        assert_eq!((rig.take_writes(), done(&report)), (vec![], 0));
        assert!(rig.favorite(SHOW).is_some() && rig.favorite(OTHER_SHOW).is_some());
        rig.restart();
    }
    rig.trakt().broken.clear();
    let report = rig.sync().await;
    assert_eq!(rig.favorite(SHOW), Some(LISTED));
    assert_eq!(rig.favorite(OTHER_SHOW), None, "never watched");
    assert_eq!((report.removed_here, report.imported_episodes), (1, 1));
    assert_eq!(rig.take_writes(), []);
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn a_sync_that_fails_changes_no_favorites_and_the_next_sends_the_rest() {
    let mut rig = Rig::new("broken", &[FILM, OTHER_FILM]).await;
    rig.trakt().watch(FILM, None, SEEN);
    for list in [
        "watchlist/movies",
        "watchlist/shows",
        "watched/movies",
        "watched/shows",
    ] {
        rig.trakt().broken = vec![format!("GET /sync/{list}")];
        sync_with_trakt(&rig.acct, &rig.store).await.unwrap_err();
        assert!(rig.favorite(FILM).is_some() && rig.favorite(OTHER_FILM).is_some());
    }
    // New favorites, one of them watched, that don't get through at first.
    rig.store
        .add_favorites(vec![title(SHOW, SEEN), title(OTHER_SHOW, SEEN)])
        .unwrap();
    rig.store
        .import_episodes(vec![(format!("{SHOW}:S01E01"), Some(SEEN))])
        .unwrap();
    rig.trakt().broken = vec!["POST /sync/watchlist".into()];
    for _ in 0..2 {
        sync_with_trakt(&rig.acct, &rig.store).await.unwrap_err();
        rig.restart();
        assert_eq!(rig.store.list_favorites().len(), 4);
    }
    rig.trakt().broken.clear();
    rig.take_writes();
    assert_eq!(rig.sync().await.pushed_bookmarks, 2);
    assert_eq!(rig.take_watchlist_writes().len(), 1);
    rig.sync().await;
    rig.stays_as_it_is().await;
    assert_eq!(rig.store.list_favorites().len(), 4);
}

#[tokio::test]
async fn what_is_added_again_on_another_device_after_removing_it_here_comes_back() {
    let mut rig = Rig::new("added-again", &[FILM, OTHER_FILM]).await;
    for (id, ep) in [(FILM, None), (SHOW, Some((1, 1))), (SHOW, Some((1, 2)))] {
        rig.trakt().watch(id, ep, SEEN);
    }
    rig.sync().await;
    // Removed with the buttons: Trakt knows at once. Then the app is closed.
    rig.trakt().clock = Some(SEEN + 1_000);
    rig.toggle_favorite(OTHER_FILM, 0).await;
    rig.toggle_watched(FILM, 0).await;
    rig.toggle_episode(SHOW, 1).await;
    rig.toggle_episode(SHOW, 2).await;
    assert!(rig.trakt().movies.is_empty() && rig.trakt().episodes.is_empty());
    rig.restart();
    rig.take_writes();
    // Days later another device adds some of it again.
    rig.trakt()
        .watchlist
        .insert(OTHER_FILM.into(), SEEN + 9_000);
    rig.trakt().watch(FILM, None, SEEN + 9_000);
    rig.trakt().watch(SHOW, Some((1, 2)), SEEN + 9_000);

    rig.sync().await;
    assert_eq!(rig.take_writes(), [], "nothing is taken off Trakt again");
    assert_eq!(rig.favorite(OTHER_FILM), Some(SEEN + 9_000));
    assert_eq!(rig.watched(FILM), Some(SEEN + 9_000));
    assert_eq!(
        rig.store.list_watched_episodes(Some(SHOW)),
        [format!("{SHOW}:S01E02")]
    );
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn what_is_added_again_while_this_run_still_waits_for_trakts_lists_comes_back_too() {
    let mut rig = Rig::new("added-again-soon", &[FILM, OTHER_FILM]).await;
    rig.trakt().clock = Some(SEEN + 1_000);
    rig.toggle_favorite(FILM, 0).await;
    rig.trakt().watchlist.insert(FILM.into(), SEEN + 2_000);

    // Changed here moments ago: this sync leaves it alone, the next must still
    // know that it is new.
    rig.sync().await;
    rig.restart();
    rig.take_writes();
    rig.sync().await;
    assert_eq!(rig.take_writes(), []);
    assert_eq!(rig.favorite(FILM), Some(SEEN + 2_000));
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn two_devices_that_disagree_come_to_an_end() {
    let mut a = Rig::new("disagree", &[FILM, OTHER_FILM]).await;
    a.trakt().watch(OTHER_FILM, None, SEEN);
    a.sync().await;
    let b = a.other_device().await;
    a.trakt().clock = Some(SEEN + 1_000);
    // Removed on one without a connection; removed and added again on the other.
    a.store.toggle_favorite(title(FILM, 0)).unwrap();
    a.store.toggle_watched(title(OTHER_FILM, 0)).unwrap();
    a.date_changes();
    for _ in 0..2 {
        b.toggle_favorite(FILM, SEEN + 1_000).await;
        b.toggle_watched(OTHER_FILM, SEEN + 1_000).await;
        b.trakt().clock = Some(SEEN + 2_000);
        changes::forget_all();
    }
    for round in 0..6 {
        a.trakt().clock = Some(SEEN + 3_000 + round);
        a.sync().await;
        b.sync().await;
        a.restart();
    }
    a.take_writes();
    for d in [&a, &b] {
        d.sync().await;
        assert_eq!(d.take_writes(), [], "they add and remove for ever");
        assert!(d.favorite(FILM).is_some());
        assert!(d.watched(OTHER_FILM).is_some());
    }
}

#[tokio::test]
async fn a_removal_without_a_connection_still_reaches_trakt() {
    let mut rig = Rig::new("removed-offline", &[FILM, OTHER_FILM]).await;
    rig.trakt().watch(FILM, None, SEEN);
    rig.trakt().watch(SHOW, Some((1, 1)), SEEN);
    // Others stay: a list that is empty all of a sudden removes nothing.
    rig.trakt().watch("tt0000103", None, SEEN);
    rig.trakt().watch(SHOW, Some((1, 2)), SEEN);
    rig.sync().await;
    rig.store.toggle_favorite(title(OTHER_FILM, 0)).unwrap();
    rig.store.toggle_watched(title(FILM, 0)).unwrap();
    rig.store.toggle_episode_watched(SHOW, 1, 1).unwrap();
    // Something newer there says nothing about these.
    rig.trakt().watch(OTHER_SHOW, Some((1, 1)), SEEN + 5_000);

    rig.sync().await;
    assert!(rig.trakt().watchlist.keys().all(|id| id == FILM));
    assert!(!rig.trakt().movies.contains_key(FILM));
    assert!(!rig.trakt().episodes.contains_key(&(SHOW.into(), 1, 1)));
    assert_eq!(rig.watched(FILM), None);
    assert_eq!(rig.favorite(OTHER_FILM), None);
    rig.sync().await; // Takes the new date of the favorite nobody watched now.
    rig.take_writes();
    rig.stays_as_it_is().await;
}

#[tokio::test]
async fn a_first_sync_sends_every_favorite_also_with_another_account() {
    let mut rig = Rig::unsynced("accounts", &[FILM, SHOW]).await;
    rig.store.add_watched(vec![title(FILM, SEEN)]).unwrap();
    assert_eq!(rig.sync().await.pushed_bookmarks, 2);
    rig.sync().await;
    rig.take_writes();
    rig.stays_as_it_is().await;

    // Another account starts over with everything.
    let mut sets = rig.store.synced_sets().unwrap();
    assert!(sets.watchlisted.contains_key(FILM));
    sets.account = "durian".into();
    rig.store.set_synced_sets(Some(sets)).unwrap();
    *rig.trakt() = Fake::default();
    assert_eq!(rig.sync().await.pushed_bookmarks, 2);
    assert_eq!(rig.trakt().watchlist.len(), 2);
    assert_eq!(rig.store.synced_sets().unwrap().account, "sintel");
}

#[tokio::test]
async fn an_emptied_library_takes_nothing_off_the_watchlist() {
    let rig = Rig::new("emptied", &[FILM, OTHER_FILM]).await;
    rig.trakt().watch(FILM, None, SEEN);
    rig.sync().await;
    rig.trakt().watchlist.insert(FILM.into(), SEEN + 60);
    let all = [FILM.to_owned(), OTHER_FILM.to_owned()];
    rig.store.remove_favorites(&all).unwrap();
    rig.take_writes();

    assert_eq!(rig.sync().await.imported_bookmarks, 2);
    assert_eq!(rig.take_writes(), []);
}

#[tokio::test]
async fn a_favorite_trakt_does_not_know_is_tried_again_after_a_week_only() {
    let rig = Rig::new("refused", &[OTHER_FILM]).await;
    rig.trakt().unknown.insert(FILM.into());
    rig.store.add_favorites(vec![title(FILM, SEEN)]).unwrap();
    rig.sync().await;
    assert_eq!(rig.take_writes().len(), 1);
    rig.sync().await;
    assert_eq!(rig.take_writes(), []);
    let mut sets = rig.store.synced_sets().unwrap();
    assert!(!sets.watchlisted.contains_key(FILM), "it was never there");
    sets.refused
        .values_mut()
        .for_each(|at| *at -= REFUSED_WINDOW_SECS + 1);
    rig.store.set_synced_sets(Some(sets)).unwrap();
    rig.trakt().unknown.clear();
    assert_eq!(rig.sync().await.pushed_bookmarks, 1);
    assert_eq!(rig.favorite(FILM), Some(SEEN));
}

#[tokio::test]
async fn sets_saved_by_an_older_version_protect_watched_favorites_at_once() {
    let mut rig = Rig::new("older", &[FILM, OTHER_FILM]).await;
    let raw = std::fs::read_to_string(&rig.path).unwrap();
    let mut state: Value = serde_json::from_str(&raw).unwrap();
    let sets = state["synced_sets"].as_object_mut().unwrap();
    assert!(sets.remove("watchlisted").is_some());
    std::fs::write(&rig.path, state.to_string()).unwrap();
    rig.restart();
    rig.trakt().watch(FILM, None, SEEN);
    rig.trakt().watchlist.clear();

    assert_eq!(rig.sync().await.removed_here, 1);
    assert_eq!(rig.favorite(FILM), Some(LISTED));
    assert_eq!(rig.favorite(OTHER_FILM), None);
    rig.stays_as_it_is().await;
}

/// Numbers that look random and are the same for the same seed.
pub(super) struct Dice(pub(super) u64);

impl Dice {
    pub(super) fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % sides
    }

    pub(super) fn pick<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[usize::try_from(self.roll(of.len() as u64)).unwrap()]
    }
}

/// Two devices and Trakt's own site change favorites and watches in any order,
/// with and without a connection. `FILM` and `SHOW` are favorites nobody ever
/// removes, `OTHER_FILM` is never watched.
async fn random_run(seed: u64) {
    let mut dice = Dice(seed);
    let mut log: Vec<String> = Vec::new();
    let a = Rig::new(
        &format!("random-{seed}"),
        &[FILM, OTHER_FILM, SHOW, OTHER_SHOW],
    )
    .await;
    let b = a.other_device().await;
    let mut devices = [a, b];
    let mut at = SEEN;
    // Whether every device has synced since a watch last changed on Trakt.
    let mut told = [true, true];
    // Without a connection from some change on until the next sync.
    let mut offline = [false, false];

    let check = |devices: &[Rig; 2], log: &[String]| {
        for (n, d) in devices.iter().enumerate() {
            for id in [FILM, SHOW] {
                assert!(
                    d.favorite(id).is_some(),
                    "seed {seed}: device {n} lost {id}\n{log:#?}"
                );
            }
        }
    };
    for _ in 0..40 {
        at += 100;
        let n = usize::try_from(dice.roll(2)).unwrap();
        offline[n] |= dice.roll(3) == 0;
        let online = !offline[n];
        let what = dice.roll(12);
        // Every sync sees what a restarted app would see, soon or hours after.
        let hours_later = dice.roll(2) == 0;
        for d in &mut devices {
            if hours_later {
                d.hours_later();
            } else {
                d.restart();
            }
        }
        let d = &mut devices[n];
        d.trakt().clock = Some(at);
        match what {
            0 | 1 => {
                let id = dice.pick(&[OTHER_FILM, OTHER_SHOW]);
                log.push(format!("{n} favorite {id} online {online}"));
                if online {
                    d.toggle_favorite(id, at).await;
                } else {
                    d.store.toggle_favorite(title(id, at)).unwrap();
                    d.date_changes();
                }
            }
            2 => {
                let id = dice.pick(&[FILM, SHOW, OTHER_SHOW]);
                log.push(format!("{n} watched {id} online {online}"));
                if online {
                    d.toggle_watched(id, at).await;
                } else {
                    d.store.toggle_watched(title(id, at)).unwrap();
                    d.date_changes();
                }
                told = [false; 2];
            }
            3 | 4 => {
                let id = dice.pick(&[SHOW, OTHER_SHOW]);
                let e = u32::try_from(dice.roll(3)).unwrap() + 1;
                log.push(format!("{n} episode {id} {e} online {online}"));
                if online {
                    d.toggle_episode(id, e).await;
                } else {
                    d.store.toggle_episode_watched(id, 1, e).unwrap();
                    d.date_changes();
                }
                told = [false; 2];
            }
            5 => {
                let id = dice.pick(&[FILM, SHOW, OTHER_SHOW]);
                let e = u32::try_from(dice.roll(3)).unwrap() + 1;
                let ep = Fake::is_show(id).then_some((1, e));
                log.push(format!("site watched {id} {ep:?}"));
                d.trakt().watch(id, ep, at);
                told = [false; 2];
            }
            6 => {
                let id = dice.pick(&[OTHER_FILM, OTHER_SHOW]);
                log.push(format!("site watchlist {id}"));
                let mut fake = d.trakt();
                if fake.watchlist.remove(id).is_none() {
                    fake.watchlist.insert(id.into(), at);
                }
            }
            // Nobody could tell a watch that came and went between two syncs.
            7 if told == [true; 2] => {
                let id = dice.pick(&[FILM, SHOW, OTHER_SHOW]);
                log.push(format!("site not watched {id}"));
                let mut fake = d.trakt();
                fake.movies.remove(id);
                fake.episodes.retain(|(show, _, _), _| show != id);
            }
            8 => {
                log.push(format!("{n} restart"));
                d.store = JsonFileStore::open(&d.path).unwrap();
            }
            _ => {
                log.push(format!("{n} sync"));
                d.take_writes();
                d.sync().await;
                (told[n], offline[n]) = (true, false);
                for (path, body) in d.take_writes() {
                    if path == "/sync/history" {
                        told = [false; 2]; // News for the other device.
                    }
                    let mut ids = Fake::ids(&body["movies"]);
                    ids.extend(Fake::ids(&body["shows"]));
                    let fake = d.trakt();
                    for id in ids.iter().filter(|_| path == "/sync/watchlist") {
                        let seen = fake.movies.contains_key(id)
                            || fake.episodes.keys().any(|(show, _, _)| show == id);
                        let kept = [FILM, SHOW].contains(&id.as_str());
                        assert!(!(kept && seen), "seed {seed}: sent {id} back\n{log:#?}");
                    }
                }
            }
        }
        check(&devices, &log);
    }

    // Then nothing happens any more: everyone ends up with the same.
    for _ in 0..4 {
        for d in &mut devices {
            at += 100;
            d.trakt().clock = Some(at);
            d.hours_later();
            d.sync().await;
        }
    }
    check(&devices, &log);
    devices[0].take_writes();
    for d in &devices {
        let report = d.sync().await;
        assert_eq!(d.take_writes(), [], "seed {seed}: never done\n{log:#?}");
        assert_eq!(done(&report), 0, "seed {seed}: never done\n{log:#?}");
        let fake = d.trakt();
        let on_trakt: BTreeSet<String> = fake
            .episodes
            .keys()
            .map(|(id, s, e)| episode_watched_key(id, *s, *e))
            .collect();
        let here: BTreeSet<String> = d.store.list_watched_episodes(None).into_iter().collect();
        assert_eq!(here, on_trakt, "seed {seed}: episodes\n{log:#?}");
        assert_eq!(
            d.watched(FILM).is_some(),
            fake.movies.contains_key(FILM),
            "seed {seed}: movies\n{log:#?}"
        );
        assert_eq!(
            d.favorite(OTHER_FILM).is_some(),
            fake.watchlist.contains_key(OTHER_FILM),
            "seed {seed}: a favorite nobody watched\n{log:#?}"
        );
    }
}

/// The seeds of `PHOENIX_TEST_SEEDS`, or the first `usual` ones.
pub(super) fn seeds(usual: u64) -> std::ops::Range<u64> {
    let seeds = std::env::var("PHOENIX_TEST_SEEDS").ok();
    let range = seeds.as_deref().and_then(|s| s.split_once(".."));
    range.map_or(0..usual, |(a, b)| a.parse().unwrap()..b.parse().unwrap())
}

/// More seeds: `PHOENIX_TEST_SEEDS=1000..2000`.
#[tokio::test]
async fn no_order_of_changes_loses_a_favorite() {
    for seed in seeds(12) {
        random_run(seed).await;
    }
}
