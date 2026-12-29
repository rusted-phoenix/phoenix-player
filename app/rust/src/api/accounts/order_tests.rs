//! What was changed last here is what Trakt ends up with, whatever happens on
//! the way: slow answers, refusals, lost requests, restarts and a sync at the
//! same time. And a watch is told once: every add is another play on Trakt.
#![allow(clippy::unwrap_used)]

use super::favorites_tests::*;
use super::*;
use std::future::Future;

/// Runs `what` a little after the ones next to it.
async fn after<T>(ms: u64, what: impl Future<Output = T>) -> T {
    tokio::time::sleep(Duration::from_millis(ms)).await;
    what.await
}

/// The player tells Trakt how far into a film it is.
async fn tell(rig: &Rig, action: ScrobbleAction, id: &str, percent: f64) {
    let film = ScrobbleTarget::Movie { imdb_id: id.into() };
    let report = PlayerReport::new(&rig.acct, action, film, percent);
    report.send(&rig.acct, &rig.store).await.unwrap();
}

/// The player's save `percent` into a film.
fn play_to(rig: &Rig, id: &str, percent: u64) {
    rig.store
        .save_progress(phoenix_store::WatchProgress {
            key: id.into(),
            media: title(id, 0),
            season: None,
            episode: None,
            info_hash: None,
            magnet: None,
            file_index: None,
            source_label: None,
            position_secs: percent * 60,
            duration_secs: 6_000,
            updated_at: 0,
        })
        .unwrap();
}

#[tokio::test]
async fn a_show_unmarked_while_it_is_still_being_marked_ends_up_unmarked() {
    let rig = Rig::new("show-twice", &[]).await;
    // Trakt is asked first which episodes are missing.
    rig.trakt().slow = vec![("GET /shows/".into(), 200)];
    tokio::join!(
        rig.toggle_watched(SHOW, SEEN),
        after(50, rig.toggle_watched(SHOW, SEEN)),
    );
    assert_eq!(rig.watched(SHOW), None);
    assert!(rig.trakt().episodes.is_empty(), "marked after all");
}

#[tokio::test]
async fn a_favorite_removed_while_trakt_refuses_the_add_ends_up_removed() {
    let rig = Rig::new("refused-add", &[OTHER_FILM]).await;
    rig.trakt().refusals = vec!["1", "0"];
    tokio::join!(
        rig.toggle_favorite(FILM, SEEN),
        after(100, rig.toggle_favorite(FILM, SEEN)),
        after(200, rig.toggle_favorite(OTHER_FILM, SEEN)),
        after(300, rig.toggle_favorite(OTHER_FILM, SEEN)),
    );
    assert_eq!(rig.favorite(FILM), None);
    let listed: Vec<String> = rig.trakt().watchlist.keys().cloned().collect();
    assert_eq!(listed, [OTHER_FILM]);
}

#[tokio::test]
async fn a_sync_does_not_send_what_is_on_its_way_already() {
    for refused in [false, true] {
        let rig = Rig::new("on-its-way", &[]).await;
        if refused {
            rig.trakt().refusals = vec!["1"];
        } else {
            rig.trakt().slow = vec![("POST /sync/history".into(), 300)];
            rig.trakt().lag_behind();
        }
        tokio::join!(
            rig.toggle_watched(FILM, SEEN),
            async { rig.toggle_episode(SHOW, 1).await },
            after(100, rig.sync()),
        );
        rig.sync().await;
        assert_eq!(rig.trakt().plays[FILM], 1, "refused {refused}");
        assert_eq!(
            rig.trakt().plays[&format!("{SHOW}:S01E01")],
            1,
            "refused {refused}"
        );
    }
}

#[tokio::test]
async fn what_is_taken_back_during_a_sync_stays_taken_back() {
    let mut rig = Rig::new("back-in-sync", &[OTHER_FILM]).await;
    // Not sent yet, all of it: the sync under way is about to.
    rig.store
        .add_favorites(vec![title(FILM, SEEN), title(OTHER_SHOW, SEEN)])
        .unwrap();
    rig.store.add_watched(vec![title(FILM, SEEN)]).unwrap();
    let episodes = [1, 2].map(|e| format!("{SHOW}:S01E0{e}"));
    rig.store.add_watched_episodes(episodes.to_vec()).unwrap();
    rig.trakt().slow = vec![("GET /sync/watched/shows".into(), 400)];
    tokio::join!(
        rig.sync(),
        after(100, async {
            rig.toggle_favorite(FILM, 0).await;
            rig.toggle_watched(FILM, 0).await;
            rig.toggle_episode(SHOW, 1).await;
        }),
    );
    {
        let fake = rig.trakt();
        let listed: Vec<&String> = fake.watchlist.keys().collect();
        assert_eq!(listed, [OTHER_FILM, OTHER_SHOW]);
        assert!(!fake.movies.contains_key(FILM));
        let seen: Vec<_> = fake.episodes.keys().map(|(_, _, e)| *e).collect();
        assert_eq!(seen, [2]);
    }
    rig.restart();
    rig.sync().await;
    assert_eq!((rig.favorite(FILM), rig.watched(FILM)), (None, None));
    assert_eq!(rig.store.list_watched_episodes(None), episodes[1..]);
}

#[tokio::test]
async fn a_show_unmarked_during_a_sync_stays_unmarked() {
    let mut rig = Rig::new("show-in-sync", &[OTHER_FILM]).await;
    rig.store.toggle_watched(title(SHOW, SEEN)).unwrap();
    let aired = [(1, 1), (1, 2), (1, 3)];
    rig.store.fill_watched_show_episodes(SHOW, &aired).unwrap();
    rig.store.toggle_favorite(title(FILM, SEEN)).unwrap();
    rig.trakt().slow = vec![("POST /sync/watchlist".into(), 300)];
    tokio::join!(rig.sync(), async {
        // The sync is about to send the episodes.
        while rig.trakt().writes.is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        rig.toggle_watched(SHOW, 0).await;
    });
    for _ in 0..2 {
        assert_eq!(rig.watched(SHOW), None);
        assert_eq!(rig.store.list_watched_episodes(None), [""; 0]);
        assert!(rig.trakt().episodes.is_empty());
        rig.restart();
        rig.sync().await;
    }
}

#[tokio::test]
async fn what_is_added_again_during_a_sync_stays() {
    let mut rig = Rig::new("again-in-sync", &[FILM, OTHER_FILM]).await;
    rig.trakt().watch(FILM, None, SEEN);
    rig.trakt().watch(OTHER_FILM, None, SEEN);
    rig.trakt().watch(SHOW, Some((1, 1)), SEEN);
    rig.trakt().watch(SHOW, Some((1, 2)), SEEN);
    rig.sync().await;
    // Another device takes some of it back, and this one is about to follow.
    {
        let mut fake = rig.trakt();
        fake.drops_watched = false;
        fake.watchlist.insert(OTHER_FILM.into(), LISTED);
        fake.movies.remove(FILM);
        fake.plays.remove(FILM);
        fake.episodes.remove(&(SHOW.into(), 1, 1));
        fake.slow = vec![("GET /sync/watched/shows".into(), 400)];
    }
    tokio::join!(
        rig.sync(),
        after(100, async {
            tokio::join!(
                rig.toggle_watched(FILM, 0),
                rig.toggle_episode(SHOW, 1),
                rig.toggle_favorite(FILM, 0),
                rig.toggle_watched(FILM, SEEN + 50),
                rig.toggle_episode(SHOW, 1),
                rig.toggle_favorite(FILM, SEEN + 50),
            );
        }),
    );
    for later in [false, true] {
        if later {
            rig.restart();
            rig.sync().await;
        }
        assert!(rig.watched(FILM).is_some(), "later {later}");
        assert!(rig.favorite(FILM).is_some(), "later {later}");
        assert_eq!(rig.store.list_watched_episodes(None).len(), 2);
        let fake = rig.trakt();
        assert_eq!(fake.plays[FILM], 1, "later {later}");
        assert!(fake.watchlist.contains_key(FILM), "later {later}");
        assert!(fake.episodes.contains_key(&(SHOW.into(), 1, 1)));
    }
}

#[tokio::test]
async fn what_is_marked_again_while_a_sync_writes_stays_marked() {
    let mut rig = Rig::new("again-in-write", &[FILM, OTHER_FILM]).await;
    rig.trakt().watch(FILM, None, SEEN);
    rig.trakt().watch(OTHER_FILM, None, SEEN);
    rig.trakt().watch(SHOW, Some((1, 1)), SEEN);
    rig.trakt().watch(SHOW, Some((1, 2)), SEEN);
    rig.sync().await;
    // Taken back without a connection, so a sync takes them off Trakt.
    rig.store.toggle_favorite(title(OTHER_FILM, 0)).unwrap();
    rig.trakt().watchlist.insert(OTHER_FILM.into(), LISTED);
    rig.store.toggle_watched(title(FILM, 0)).unwrap();
    rig.store.toggle_episode_watched(SHOW, 1, 1).unwrap();
    rig.restart();
    rig.trakt().slow = vec![("POST /sync/watchlist".into(), 400)];
    rig.take_writes();
    tokio::join!(
        rig.sync(),
        after(1, async {
            // The first of its writes is on the way.
            while rig.trakt().writes.is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            rig.toggle_watched(FILM, SEEN + 50).await;
            rig.toggle_episode(SHOW, 1).await;
        }),
    );
    rig.restart();
    rig.sync().await;
    assert!(rig.watched(FILM).is_some());
    assert_eq!(rig.store.list_watched_episodes(None).len(), 2);
    assert_eq!(rig.favorite(OTHER_FILM), None);
    let fake = rig.trakt();
    assert!(fake.movies.contains_key(FILM));
    assert!(fake.episodes.contains_key(&(SHOW.into(), 1, 1)));
    assert!(!fake.watchlist.contains_key(OTHER_FILM));
}

#[tokio::test]
async fn a_change_taken_back_without_a_connection_stays_taken_back() {
    for restarted in [false, true] {
        let mut rig = Rig::new("undo-offline", &[OTHER_FILM]).await;
        rig.toggle_favorite(FILM, SEEN).await;
        rig.toggle_watched(FILM, SEEN).await;
        rig.toggle_episode(SHOW, 1).await;
        rig.toggle_watched(OTHER_SHOW, SEEN).await;
        // Trakt has it all by now, but doesn't hear that it is taken back.
        rig.trakt().broken = vec!["POST /sync/".into()];
        rig.toggle_favorite(FILM, 0).await;
        rig.toggle_watched(FILM, 0).await;
        rig.toggle_episode(SHOW, 1).await;
        rig.toggle_watched(OTHER_SHOW, 0).await;
        rig.trakt().broken.clear();
        if restarted {
            rig.restart();
        }

        rig.sync().await;
        assert_eq!((rig.favorite(FILM), rig.watched(FILM)), (None, None));
        assert_eq!(rig.watched(OTHER_SHOW), None);
        assert_eq!(rig.store.list_watched_episodes(None), [""; 0]);
        let fake = rig.trakt().clone();
        assert!(!fake.watchlist.contains_key(FILM), "restarted {restarted}");
        assert!(fake.movies.is_empty() && fake.episodes.is_empty());
        rig.take_writes();
        rig.stays_as_it_is().await;
    }
}

#[tokio::test]
async fn a_change_made_again_without_a_connection_stays() {
    for restarted in [false, true] {
        let mut rig = Rig::new("redo-offline", &[FILM, OTHER_FILM]).await;
        rig.trakt().drops_watched = false;
        rig.trakt().watch(FILM, None, SEEN);
        for e in 1..=3 {
            rig.trakt().watch(SHOW, Some((1, e)), SEEN);
            rig.trakt().watch(OTHER_SHOW, Some((1, e)), SEEN);
        }
        rig.sync().await;
        // Trakt hears that it is taken back, but not that it is there again.
        rig.toggle_favorite(FILM, 0).await;
        rig.toggle_watched(FILM, 0).await;
        rig.toggle_episode(SHOW, 1).await;
        rig.toggle_watched(OTHER_SHOW, 0).await;
        assert!(!rig.trakt().movies.contains_key(FILM));
        rig.trakt().broken = vec!["POST /sync/".into()];
        rig.toggle_favorite(FILM, SEEN + 50).await;
        rig.toggle_watched(FILM, SEEN + 50).await;
        rig.toggle_episode(SHOW, 1).await;
        rig.toggle_watched(OTHER_SHOW, SEEN + 50).await;
        rig.trakt().broken.clear();
        if restarted {
            rig.restart();
        }

        rig.sync().await;
        assert!(rig.favorite(FILM).is_some() && rig.watched(FILM).is_some());
        assert!(rig.watched(OTHER_SHOW).is_some(), "restarted {restarted}");
        assert_eq!(rig.store.list_watched_episodes(Some(SHOW)).len(), 3);
        let fake = rig.trakt().clone();
        assert!(fake.watchlist.contains_key(FILM), "restarted {restarted}");
        assert_eq!(fake.plays[FILM], 1);
        for e in 1..=3 {
            assert_eq!(fake.plays[&format!("{SHOW}:S01E0{e}")], 1);
            assert_eq!(fake.plays[&format!("{OTHER_SHOW}:S01E0{e}")], 1);
        }
    }
}

#[tokio::test]
async fn a_film_that_is_still_playing_is_not_sent_by_a_sync() {
    let rig = Rig::new("credits", &[]).await;
    tell(&rig, ScrobbleAction::Start, FILM, 1.0).await;
    // Watched as far as the app is concerned, while the credits still roll.
    play_to(&rig, FILM, 93);
    assert!(rig.watched(FILM).is_some());
    rig.sync().await;
    tell(&rig, ScrobbleAction::Stop, FILM, 97.0).await;
    rig.sync().await;
    assert_eq!(rig.trakt().plays[FILM], 1);

    // Left early after all, by Trakt's count: then it is the sync's turn.
    tell(&rig, ScrobbleAction::Start, FILM, 1.0).await;
    play_to(&rig, OTHER_FILM, 93);
    rig.sync().await;
    assert_eq!(rig.trakt().plays[OTHER_FILM], 1, "that one isn't playing");
}

#[tokio::test]
async fn a_watch_trakt_was_told_of_is_not_sent_again_after_a_restart() {
    let mut rig = Rig::new("told-restart", &[]).await;
    rig.trakt().lag_behind();
    tell(&rig, ScrobbleAction::Stop, FILM, 97.0).await;
    play_to(&rig, FILM, 97);
    rig.toggle_watched(OTHER_FILM, SEEN).await;
    rig.toggle_episode(SHOW, 1).await;
    // And what a sync sends itself.
    rig.store
        .add_watched_episodes(vec![format!("{SHOW}:S01E02")])
        .unwrap();
    rig.sync().await;
    rig.sync().await;
    rig.restart();
    rig.sync().await;
    rig.trakt().catch_up();
    rig.sync().await;
    let plays: Vec<u32> = rig.trakt().plays.values().copied().collect();
    assert_eq!(plays, [1; 4], "{:?}", rig.trakt().plays);
    assert!(rig.watched(FILM).is_some() && rig.watched(OTHER_FILM).is_some());
}

/// What the user chose last, whatever became of it on the way.
#[derive(Default, Debug, Clone, PartialEq)]
struct Chosen {
    favorites: BTreeSet<String>,
    watched: BTreeSet<String>,
    episodes: BTreeSet<String>,
}

impl Chosen {
    fn of(rig: &Rig) -> Self {
        let ids = |media: Vec<StoredMedia>| media.into_iter().map(|m| m.imdb_id).collect();
        Self {
            favorites: ids(rig.store.list_favorites()),
            watched: ids(rig.store.list_watched()),
            episodes: rig.store.list_watched_episodes(None).into_iter().collect(),
        }
    }

    fn flip(set: &mut BTreeSet<String>, item: String) {
        if !set.remove(&item) {
            set.insert(item);
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Act {
    Favorite(&'static str),
    Watched(&'static str),
    Episode(u32),
    Show,
    Sync,
}

/// One press of a button, or a sync, `ms` from now.
async fn act(rig: &Rig, chosen: &StdMutex<Chosen>, act: Act, ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
    match act {
        Act::Favorite(id) => {
            Chosen::flip(&mut chosen.lock().unwrap().favorites, id.into());
            rig.toggle_favorite(id, 0).await;
        }
        Act::Watched(id) => {
            Chosen::flip(&mut chosen.lock().unwrap().watched, id.into());
            rig.toggle_watched(id, 0).await;
        }
        Act::Episode(e) => {
            Chosen::flip(
                &mut chosen.lock().unwrap().episodes,
                episode_watched_key(SHOW, 1, e),
            );
            rig.toggle_episode(SHOW, e).await;
        }
        Act::Show => {
            let marked = {
                let mut chosen = chosen.lock().unwrap();
                Chosen::flip(&mut chosen.watched, OTHER_SHOW.into());
                let marked = chosen.watched.contains(OTHER_SHOW);
                let episodes = (1..=3).map(|e| episode_watched_key(OTHER_SHOW, 1, e));
                if marked {
                    chosen.episodes.extend(episodes);
                } else {
                    episodes.for_each(|e| {
                        chosen.episodes.remove(&e);
                    });
                }
                marked
            };
            // The app marks its episodes here once it knows them.
            let fill = async {
                if marked {
                    let aired = [(1, 1), (1, 2), (1, 3)];
                    let filled = rig.store.fill_watched_show_episodes(OTHER_SHOW, &aired);
                    filled.unwrap();
                    rig.date_changes();
                }
            };
            tokio::join!(rig.toggle_watched(OTHER_SHOW, 0), fill);
        }
        Act::Sync => {
            // It may well fail, but never change what the user chose.
            let _ = sync_with_trakt(&rig.acct, &rig.store).await;
        }
    }
}

/// Presses buttons in quick succession while syncs run and Trakt answers late,
/// refuses, fails and shows old lists, with restarts in between. Nobody else
/// changes anything, so whatever the user chose last is what must be left.
async fn rapid_run(seed: u64) {
    let mut dice = Dice(seed);
    let mut rig = Rig::new(&format!("rapid-{seed}"), &[FILM, OTHER_FILM]).await;
    rig.trakt().drops_watched = false;
    let chosen = StdMutex::new(Chosen::of(&rig));
    let mut log: Vec<String> = Vec::new();
    // Trakt has a watch still when it didn't hear that it was taken back, and
    // marking it again is one play more.
    let mut lost_requests = false;
    for _ in 0..8 {
        let trouble = dice.roll(7);
        {
            let mut fake = rig.trakt();
            (fake.slow, fake.broken, fake.refusals) = (vec![], vec![], vec![]);
            let slow = |what: &str, ms| (what.to_owned(), ms);
            match trouble {
                0 => fake.refusals = vec!["0"; 2],
                1 => fake.slow = vec![slow("POST /sync/", 15)],
                2 => fake.slow = vec![slow("GET /", 25)],
                3 => fake.slow = vec![slow("GET /shows/", 30), slow("POST /", 5)],
                4 => fake.broken = vec!["POST /sync/".into()],
                5 => fake.broken = vec!["POST /sync/history/remove".into()],
                _ => {}
            }
            if dice.roll(3) == 0 {
                fake.lag_behind();
            }
        }
        lost_requests |= matches!(trouble, 4 | 5);
        let mut next = || {
            let act = match dice.roll(9) {
                0 | 1 => Act::Favorite(FILM),
                2 => Act::Favorite(OTHER_FILM),
                3 | 4 => Act::Watched(FILM),
                5 => Act::Episode(1),
                6 => Act::Episode(2),
                7 => Act::Show,
                _ => Act::Sync,
            };
            (act, dice.roll(40))
        };
        let acts = [next(), next(), next(), next(), next()];
        let sync = (Act::Sync, dice.roll(40));
        log.push(format!("trouble {trouble}: {acts:?}, sync {}", sync.1));
        let run = |(what, ms)| act(&rig, &chosen, what, ms);
        tokio::join!(
            run(acts[0]),
            run(acts[1]),
            run(acts[2]),
            run(acts[3]),
            run(acts[4]),
            run(sync),
        );
        let left = Chosen::of(&rig);
        let wanted = chosen.lock().unwrap().clone();
        assert_eq!(left, wanted, "seed {seed}: changed here\n{log:#?}");
        match dice.roll(3) {
            0 => {
                log.push("restart".into());
                rig.restart();
            }
            1 => {
                log.push("hours later".into());
                rig.trakt().catch_up();
                rig.hours_later();
            }
            _ => {}
        }
    }

    {
        let mut fake = rig.trakt();
        (fake.slow, fake.broken, fake.refusals) = (vec![], vec![], vec![]);
        fake.catch_up();
    }
    for _ in 0..3 {
        rig.hours_later();
        rig.sync().await;
    }
    let wanted = chosen.lock().unwrap().clone();
    assert_eq!(
        Chosen::of(&rig),
        wanted,
        "seed {seed}: in the end\n{log:#?}"
    );
    let fake = rig.trakt().clone();
    let on_trakt = Chosen {
        favorites: fake.watchlist.keys().cloned().collect(),
        watched: fake.movies.keys().cloned().collect(),
        episodes: fake
            .episodes
            .keys()
            .map(|(id, s, e)| episode_watched_key(id, *s, *e))
            .collect(),
    };
    let mut wanted = wanted;
    // Trakt has no mark for a whole show.
    wanted.watched.remove(OTHER_SHOW);
    assert_eq!(on_trakt, wanted, "seed {seed}: on Trakt\n{log:#?}");
    if !lost_requests {
        let twice: Vec<_> = fake.plays.iter().filter(|(_, n)| **n != 1).collect();
        assert!(twice.is_empty(), "seed {seed}: {twice:?}\n{log:#?}");
    }
}

/// More seeds: `PHOENIX_TEST_SEEDS=1000..2000`.
#[tokio::test]
async fn what_the_user_chose_last_is_what_is_left() {
    for seed in seeds(8) {
        rapid_run(seed).await;
    }
}
