//! Offline quality evaluation of Home's personal picks (scoring replay).
//!
//! Replays frozen synthetic histories (`eval_data`) through the production
//! path [`phoenix_recommend::rank_offline`] for both metadata shapes, with the
//! whole frozen catalog of the target kind as the candidate pool, and measures
//! Hit@10, Recall@20, reciprocal rank and nDCG@10 against hand-written
//! judgments.
//!
//! - `cargo test -p phoenix-recommend --test recommend_eval -- --nocapture`
//!   prints the development report and checks it against the blessed baseline
//!   in `tests/fixtures/recommend_eval_baseline.txt`.
//! - `PHOENIX_EVAL_BLESS=1` rewrites that baseline after an intended change
//!   (review the diff: it is the before/after comparison).
//! - `PHOENIX_EVAL_TEST_SPLIT=1` also reports the locked test split. Run it
//!   once, at the final evaluation, never while tuning.
//! - `--ignored` runs the improvement targets, which fail on the baseline.
#![allow(clippy::unwrap_used, missing_docs, clippy::print_stdout)]

mod eval_data;

use eval_data::{Case, NOW, Shape, Split, Title, cases, catalog};
use phoenix_catalog::{TitleProfile, franchise_stem, same_franchise};
use phoenix_core::ContentKind;
use phoenix_recommend::{HistoryEntry, Signals, rank_offline};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

/// Same limit as the personal Home rows.
const LIMIT: usize = 30;
const SHAPES: [Shape; 2] = [Shape::Tmdb, Shape::Legacy];

struct Run {
    /// (id, reason label, score) best first.
    picks: Vec<(String, String, f32)>,
}

fn run(case: &Case, shape: Shape, all: &[Title]) -> Run {
    let profiles: HashMap<String, TitleProfile> = all
        .iter()
        .map(|t| (t.id.to_owned(), t.profile(shape)))
        .collect();
    let candidates: Vec<(TitleProfile, ())> = all
        .iter()
        .filter(|t| t.kind == case.kind)
        .map(|t| (t.profile(shape), ()))
        .collect();
    let picks = rank_offline(
        &case.history,
        &profiles,
        case.kind,
        NOW,
        case.activity.clone(),
        &phoenix_recommend::RecommendSettings::default(),
        candidates,
        LIMIT,
    );
    Run {
        picks: picks
            .into_iter()
            .map(|s| (s.profile.imdb_id, s.reason.label(), s.score))
            .collect(),
    }
}

#[derive(Default, Clone, Copy)]
struct Metrics {
    hit10: f64,
    recall20: f64,
    rr: f64,
    ndcg10: f64,
    franchise_pairs10: f64,
    /// Explicit hard negatives (grade 0 judgments) in the top 10.
    negatives10: f64,
}

fn gain(grade: u8) -> f64 {
    f64::from((1u32 << grade) - 1)
}

fn metrics(case: &Case, picks: &[(String, String, f32)], all: &[Title]) -> Metrics {
    let grade = |id: &str| {
        case.judged
            .iter()
            .find(|(j, _)| *j == id)
            .map_or(0, |(_, g)| *g)
    };
    let targets: Vec<&str> = case
        .judged
        .iter()
        .filter(|(_, g)| *g == 2)
        .map(|(id, _)| *id)
        .collect();
    let rank_of = |id: &str| picks.iter().position(|(p, _, _)| p == id);
    let hit10 = targets.iter().any(|t| rank_of(t).is_some_and(|r| r < 10));
    #[allow(clippy::cast_precision_loss)]
    let recall20 = targets
        .iter()
        .filter(|t| rank_of(t).is_some_and(|r| r < 20))
        .count() as f64
        / targets.len().max(1) as f64;
    #[allow(clippy::cast_precision_loss)]
    let rr = targets
        .iter()
        .filter_map(|t| rank_of(t))
        .min()
        .map_or(0.0, |r| 1.0 / (r + 1) as f64);
    #[allow(clippy::cast_precision_loss)]
    let dcg: f64 = picks
        .iter()
        .take(10)
        .enumerate()
        .map(|(i, (id, _, _))| gain(grade(id)) / ((i + 2) as f64).log2())
        .sum();
    let mut ideal: Vec<u8> = case.judged.iter().map(|(_, g)| *g).collect();
    ideal.sort_unstable_by(|a, b| b.cmp(a));
    #[allow(clippy::cast_precision_loss)]
    let idcg: f64 = ideal
        .iter()
        .take(10)
        .enumerate()
        .map(|(i, g)| gain(*g) / ((i + 2) as f64).log2())
        .sum();
    let title = |id: &str| {
        all.iter()
            .find(|t| t.id == id)
            .map(|t| franchise_stem(&t.title))
            .unwrap_or_default()
    };
    let top: Vec<String> = picks.iter().take(10).map(|(id, _, _)| title(id)).collect();
    let mut pairs = 0u32;
    for (i, a) in top.iter().enumerate() {
        for b in &top[i + 1..] {
            if same_franchise(a, b) {
                pairs += 1;
            }
        }
    }
    Metrics {
        hit10: if hit10 { 1.0 } else { 0.0 },
        recall20,
        rr,
        ndcg10: if idcg > 0.0 { dcg / idcg } else { 0.0 },
        franchise_pairs10: f64::from(pairs),
        negatives10: f64::from(
            u32::try_from(
                picks
                    .iter()
                    .take(10)
                    .filter(|(id, _, _)| case.judged.iter().any(|(j, g)| j == id && *g == 0))
                    .count(),
            )
            .unwrap_or(u32::MAX),
        ),
    }
}

fn kind_name(k: ContentKind) -> &'static str {
    match k {
        ContentKind::Movie => "movie",
        ContentKind::Show => "show",
    }
}

/// Report and snapshot text for one split (ids, reasons, per-case and macro metrics).
fn report(split: Split) -> String {
    let all = catalog();
    let mut out = String::new();
    let mut slices: Vec<(String, Vec<Metrics>)> = Vec::new();
    for shape in SHAPES {
        for case in cases().iter().filter(|c| c.split == split) {
            let r = run(case, shape, &all);
            let m = metrics(case, &r.picks, &all);
            let _ = writeln!(
                out,
                "{} {} {}: hit10 {:.0} recall20 {:.3} rr {:.3} ndcg10 {:.3} franchise-pairs {:.0} negatives10 {:.0} picks {}",
                shape.name(),
                kind_name(case.kind),
                case.name,
                m.hit10,
                m.recall20,
                m.rr,
                m.ndcg10,
                m.franchise_pairs10,
                m.negatives10,
                r.picks.len()
            );
            for (i, (id, reason, _)) in r.picks.iter().take(10).enumerate() {
                let grade = case
                    .judged
                    .iter()
                    .find(|(j, _)| j == id)
                    .map_or(String::new(), |(_, g)| format!(" [g{g}]"));
                let _ = writeln!(out, "  {:>2}. {id}{grade} {reason}", i + 1);
            }
            for key in [
                format!("{} all", shape.name()),
                format!("{} {}", shape.name(), kind_name(case.kind)),
            ] {
                match slices.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, v)) => v.push(m),
                    None => slices.push((key, vec![m])),
                }
            }
        }
    }
    let _ = writeln!(out, "\nmacro averages ({split:?} split)");
    for (key, ms) in &slices {
        #[allow(clippy::cast_precision_loss)]
        let n = ms.len() as f64;
        let avg = |f: fn(&Metrics) -> f64| ms.iter().map(f).sum::<f64>() / n;
        let _ = writeln!(
            out,
            "{key:<14} n {:>2} hit10 {:.3} recall20 {:.3} mrr {:.3} ndcg10 {:.3} franchise-pairs {:.3} negatives10 {:.3}",
            ms.len(),
            avg(|m| m.hit10),
            avg(|m| m.recall20),
            avg(|m| m.rr),
            avg(|m| m.ndcg10),
            avg(|m| m.franchise_pairs10),
            avg(|m| m.negatives10),
        );
    }
    out
}

#[test]
fn development_report_matches_the_blessed_baseline() {
    let text = report(Split::Dev);
    println!("{text}");
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/recommend_eval_baseline.txt"
    );
    if std::env::var_os("PHOENIX_EVAL_BLESS").is_some() {
        std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
        std::fs::write(path, &text).unwrap();
        return;
    }
    let blessed = std::fs::read_to_string(path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        blessed == text,
        "the development report changed; review it and bless with PHOENIX_EVAL_BLESS=1"
    );
}

#[test]
fn locked_test_split_only_on_request() {
    if std::env::var_os("PHOENIX_EVAL_TEST_SPLIT").is_some() {
        println!("{}", report(Split::Test));
    }
}

/// Hard invariants on every case, both splits, without printing rankings.
#[test]
fn no_leaks_duplicates_invalid_scores_or_nondeterminism() {
    let all = catalog();
    for shape in SHAPES {
        for case in cases() {
            let first = run(&case, shape, &all);
            let second = run(&case, shape, &all);
            let ids: Vec<&str> = first.picks.iter().map(|(id, _, _)| id.as_str()).collect();
            let again: Vec<&str> = second.picks.iter().map(|(id, _, _)| id.as_str()).collect();
            assert_eq!(
                ids,
                again,
                "{} {}: nondeterministic",
                case.name,
                shape.name()
            );
            let unique: HashSet<&str> = ids.iter().copied().collect();
            assert_eq!(unique.len(), ids.len(), "{}: duplicate ids", case.name);
            let seen: HashSet<&str> = case
                .history
                .iter()
                .filter(|e| e.signals.is_seen())
                .map(|e| e.imdb_id.as_str())
                .collect();
            for (id, _, score) in &first.picks {
                assert!(
                    !seen.contains(id.as_str()),
                    "{}: seen {id} leaked",
                    case.name
                );
                assert!(score.is_finite(), "{}: invalid score for {id}", case.name);
                let kind = all.iter().find(|t| t.id == id).unwrap().kind;
                assert_eq!(kind, case.kind, "{}: wrong kind {id}", case.name);
            }
        }
    }
}

/// Every case is time-safe: held-out targets are never part of the history.
#[test]
fn judged_titles_are_never_in_the_history() {
    let all = catalog();
    for case in cases() {
        for (id, _) in &case.judged {
            assert!(
                all.iter().any(|t| t.id == *id),
                "{}: unknown {id}",
                case.name
            );
            assert!(
                !case.history.iter().any(|e| e.imdb_id == *id),
                "{}: {id} judged and in history",
                case.name
            );
        }
        assert!(
            case.judged.iter().any(|(_, g)| *g == 2),
            "{}: no target",
            case.name
        );
    }
    let dev = cases().iter().filter(|c| c.split == Split::Dev).count();
    let test = cases().iter().filter(|c| c.split == Split::Test).count();
    assert!(dev >= 16 && test >= 8, "split sizes {dev}/{test}");
}

fn movie(id: &str, title: &str, genres: &[&str], director: &str, themes: &[&str]) -> TitleProfile {
    TitleProfile {
        imdb_id: id.into(),
        title: title.into(),
        year: Some(2015),
        genres: genres.iter().map(|g| (*g).to_owned()).collect(),
        rating: Some(7.4),
        popularity: Some(5_000.0),
        directors: vec![director.into()],
        themes: themes.iter().map(|t| (*t).to_owned()).collect(),
        ..TitleProfile::default()
    }
}

fn watched(p: &TitleProfile, days: i64) -> HistoryEntry {
    HistoryEntry {
        imdb_id: p.imdb_id.clone(),
        kind: ContentKind::Movie,
        title: p.title.clone(),
        signals: Signals {
            watched: true,
            last_activity: NOW - days * 86_400,
            ..Signals::default()
        },
    }
}

/// Improvement target (C2): an old title beyond the 40-title profile budget
/// still shapes picks when its metadata is available locally.
#[test]
#[ignore = "improvement target C2: fails on the baseline (40-title cutoff)"]
fn target_a_decisive_title_beyond_the_old_cutoff_contributes() {
    let words = [
        "Lark", "Mesa", "Nook", "Opal", "Pike", "Quay", "Reef", "Sage",
    ];
    let mut profiles = HashMap::new();
    let mut history = Vec::new();
    for i in 0..60usize {
        let p = movie(
            &format!("tt95{i:05}"),
            &format!("{} {}", words[i % 8], words[(i / 8) % 8]),
            &["Comedy"],
            &format!("Comic {}", i % 9),
            &[],
        );
        history.push(HistoryEntry {
            signals: Signals {
                favorite: true,
                watched: true,
                last_activity: NOW - (i as i64 % 20 + 1) * 86_400,
                ..Signals::default()
            },
            ..watched(&p, 1)
        });
        profiles.insert(p.imdb_id.clone(), p);
    }
    let old = movie(
        "tt9600001",
        "Dust Creek",
        &["Western"],
        "Old Master",
        &["gold rush"],
    );
    history.push(watched(&old, 900));
    profiles.insert(old.imdb_id.clone(), old);
    let target = movie(
        "tt9600002",
        "Silver Ridge",
        &["Western"],
        "Old Master",
        &["gold rush"],
    );
    let mut candidates = vec![(target, ())];
    for i in 0..30usize {
        candidates.push((
            movie(
                &format!("tt97{i:05}"),
                &format!("Joke {i}"),
                &["Comedy"],
                "Stranger",
                &[],
            ),
            (),
        ));
    }
    let picks = rank_offline(
        &history,
        &profiles,
        ContentKind::Movie,
        NOW,
        Vec::new(),
        &phoenix_recommend::RecommendSettings::default(),
        candidates,
        30,
    );
    assert!(
        picks.iter().any(|s| s.profile.imdb_id == "tt9600002"),
        "the old Western fan's Western never surfaces"
    );
}

fn pos(picks: &[phoenix_recommend::rank::Scored<()>], id: &str) -> Option<usize> {
    picks.iter().position(|s| s.profile.imdb_id == id)
}

/// Four equally liked dramas, each with its own director and subject, plus a
/// filler pool. Returns (history, profiles).
fn four_dramas(second_in_franchise: bool) -> (Vec<HistoryEntry>, HashMap<String, TitleProfile>) {
    let liked = [
        movie(
            "tt9800001",
            "Beacon",
            &["Drama"],
            "Pia One",
            &["lighthouse"],
        ),
        movie("tt9800002", "Gambit", &["Drama"], "Pia Two", &["chess"]),
        if second_in_franchise {
            movie("tt9800003", "Gambit 2", &["Drama"], "Pia Two", &["chess"])
        } else {
            movie("tt9800003", "Big Top", &["Drama"], "Pia Three", &["circus"])
        },
        movie("tt9800004", "Aria", &["Drama"], "Pia Four", &["opera"]),
    ];
    let history = liked.iter().map(|p| watched(p, 10)).collect();
    let profiles = liked.into_iter().map(|p| (p.imdb_id.clone(), p)).collect();
    (history, profiles)
}

fn pool(extra: Vec<TitleProfile>) -> Vec<(TitleProfile, ())> {
    let mut c: Vec<_> = extra.into_iter().map(|p| (p, ())).collect();
    for i in 0..20usize {
        c.push((
            movie(
                &format!("tt98{i:05}"),
                &format!("Plain {i}"),
                &["Drama"],
                "Nobody",
                &[],
            ),
            (),
        ));
    }
    c
}

/// Improvement target (C3): two independent, moderately strong matches
/// outrank one famous near match of a single title. On the baseline the
/// famous title wins (only the nearest liked title feeds the direct term).
#[test]
#[ignore = "improvement target C3: fails on the baseline (nearest title only)"]
fn target_two_independent_matches_beat_one_famous_near_match() {
    let (history, profiles) = four_dramas(false);
    let mut famous = movie(
        "tt9810001",
        "Tidewatch",
        &["Drama"],
        "Pia One",
        &["lighthouse"],
    );
    famous.popularity = Some(400_000.0);
    let two = movie(
        "tt9810002",
        "Ringmaster's Gambit",
        &["Drama"],
        "Pia Two",
        &["circus"],
    );
    let picks = rank_offline(
        &history,
        &profiles,
        ContentKind::Movie,
        NOW,
        Vec::new(),
        &phoenix_recommend::RecommendSettings::default(),
        pool(vec![famous, two]),
        30,
    );
    let (a, b) = (pos(&picks, "tt9810001"), pos(&picks, "tt9810002"));
    println!("famous near match {a:?}, two independent matches {b:?}");
    assert!(
        b.is_some() && (a.is_none() || b < a),
        "famous {a:?} vs two {b:?}"
    );
}

/// Two links into the same franchise are one piece of evidence, not two:
/// they must not beat a famous near match by counting twice.
#[test]
fn same_franchise_links_do_not_count_as_independent_support() {
    let (history, profiles) = four_dramas(true);
    let mut famous = movie(
        "tt9810001",
        "Tidewatch",
        &["Drama"],
        "Pia One",
        &["lighthouse"],
    );
    famous.popularity = Some(400_000.0);
    // Matches Gambit and Gambit 2 (one franchise) through the same director.
    let twice = movie("tt9810003", "Endgame Hall", &["Drama"], "Pia Two", &[]);
    let picks = rank_offline(
        &history,
        &profiles,
        ContentKind::Movie,
        NOW,
        Vec::new(),
        &phoenix_recommend::RecommendSettings::default(),
        pool(vec![famous, twice]),
        30,
    );
    let (a, b) = (pos(&picks, "tt9810001"), pos(&picks, "tt9810003"));
    println!("famous near match {a:?}, same-franchise double link {b:?}");
    assert!(
        a.is_some() && (b.is_none() || a < b),
        "famous {a:?} vs franchise {b:?}"
    );
}

/// Retrieval replay (Legacy path): the real `Recommender` against the canned
/// catalog addon. Reports whether each target reached the candidate pool at
/// all (served in a listing, search or meta), the end-to-end metrics of the
/// returned picks (retrieval misses count as misses) and the request count.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn development_retrieval_report_matches_the_blessed_baseline() {
    let all = catalog();
    let mut out = String::new();
    let mut pool_recall = Vec::new();
    let mut ndcg = Vec::new();
    let mut requests = Vec::new();
    for case in cases().iter().filter(|c| c.split == Split::Dev) {
        let server = eval_data::server::start().await;
        let client =
            phoenix_catalog::CatalogClient::with_options(Some(&server.base), None).unwrap();
        let rec = phoenix_recommend::Recommender::new(std::sync::Arc::new(client));
        let picks = rec
            .for_you_with_activity(case.kind, &case.history, NOW, LIMIT, case.activity.clone())
            .await;
        let picks: Vec<(String, String, f32)> = picks
            .iter()
            .map(|r| (r.title.imdb_id().to_owned(), r.reason.label(), 0.0))
            .collect();
        let log = server.log.lock().unwrap();
        let targets: Vec<&str> = case
            .judged
            .iter()
            .filter(|(_, g)| *g == 2)
            .map(|(id, _)| *id)
            .collect();
        let reached = targets.iter().filter(|t| log.served.contains(**t)).count();
        #[allow(clippy::cast_precision_loss)]
        let recall = reached as f64 / targets.len() as f64;
        let m = metrics(case, &picks, &all);
        let _ = writeln!(
            out,
            "legacy {} {}: pool-recall {recall:.3} hit10 {:.0} recall20 {:.3} rr {:.3} ndcg10 {:.3} negatives10 {:.0} picks {} requests {}",
            kind_name(case.kind),
            case.name,
            m.hit10,
            m.recall20,
            m.rr,
            m.ndcg10,
            m.negatives10,
            picks.len(),
            log.requests.len()
        );
        for (i, (id, reason, _)) in picks.iter().take(10).enumerate() {
            let _ = writeln!(out, "  {:>2}. {id} {reason}", i + 1);
        }
        pool_recall.push(recall);
        ndcg.push(m.ndcg10);
        requests.push(log.requests.len());
    }
    #[allow(clippy::cast_precision_loss)]
    let n = ndcg.len() as f64;
    let _ = writeln!(
        out,
        "\nmacro (Dev, legacy retrieval) n {} pool-recall {:.3} ndcg10 {:.3} requests total {} max {}",
        ndcg.len(),
        pool_recall.iter().sum::<f64>() / n,
        ndcg.iter().sum::<f64>() / n,
        requests.iter().sum::<usize>(),
        requests.iter().max().copied().unwrap_or(0)
    );
    println!("{out}");
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/recommend_retrieval_baseline.txt"
    );
    if std::env::var_os("PHOENIX_EVAL_BLESS").is_some() {
        std::fs::write(path, &out).unwrap();
        return;
    }
    let blessed = std::fs::read_to_string(path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        blessed == out,
        "the retrieval report changed; review it and bless with PHOENIX_EVAL_BLESS=1"
    );
}

/// Every weight is effective: the candidate that matches the history only
/// through one signal (plus the shared genre it needs to be a candidate at
/// all) scores higher at Most than at Standard, and higher at Standard than
/// at Off (where it may drop out).
#[test]
fn each_signal_weight_moves_its_matching_candidate() {
    use phoenix_recommend::{RecommendSettings, SignalWeights};
    type Set = fn(&mut SignalWeights, f32);
    let mut liked = movie(
        "tt9900001",
        "Harbor Light",
        &["Drama"],
        "Rhea Calder",
        &["lighthouse"],
    );
    liked.cast = vec!["Otto Brenn".into()];
    liked.year = Some(1975);
    liked.rating = Some(8.0);
    let liked2 = TitleProfile {
        imdb_id: "tt9900002".into(),
        title: "Quiet Tide".into(),
        ..liked.clone()
    };
    let history = vec![watched(&liked, 5), watched(&liked2, 9)];
    let profiles: HashMap<_, _> = [liked, liked2]
        .into_iter()
        .map(|p| (p.imdb_id.clone(), p))
        .collect();
    let plain = |id: &str| {
        let mut p = movie(id, id, &["Drama"], "Someone Else", &[]);
        p.year = Some(2024);
        p.rating = Some(6.6);
        p.popularity = Some(500.0);
        p
    };
    let mut cases: Vec<(&str, TitleProfile, Set)> = Vec::new();
    let mut c = plain("tt9910001");
    c.themes = vec!["lighthouse".into()];
    cases.push(("themes", c, |w, v| w.themes = v));
    cases.push(("genres", plain("tt9910002"), |w, v| w.genres = v));
    let mut c = plain("tt9910003");
    c.directors = vec!["Rhea Calder".into()];
    cases.push(("makers", c, |w, v| w.makers = v));
    let mut c = plain("tt9910004");
    c.cast = vec!["Otto Brenn".into()];
    cases.push(("cast", c, |w, v| w.cast = v));
    let mut c = plain("tt9910005");
    c.year = Some(1976);
    cases.push(("era", c, |w, v| w.era = v));
    let mut c = plain("tt9910006");
    c.rating = Some(8.4);
    cases.push(("rating", c, |w, v| w.rating = v));
    let mut c = plain("tt9910007");
    c.popularity = Some(90_000.0);
    cases.push(("familiarity", c, |w, v| w.familiarity = v - 1.0));
    for (name, candidate, set) in cases {
        let id = candidate.imdb_id.clone();
        let score_at = |v: f32| {
            let mut settings = RecommendSettings::default();
            set(&mut settings.weights, v);
            let mut pool = pool(vec![candidate.clone()]);
            for (p, ()) in &mut pool {
                p.popularity = Some(500.0);
                p.year = Some(2024);
            }
            pool[0].0 = candidate.clone();
            rank_offline(
                &history,
                &profiles,
                ContentKind::Movie,
                NOW,
                Vec::new(),
                &settings,
                pool,
                30,
            )
            .into_iter()
            .find(|s| s.profile.imdb_id == id)
            .map_or(f32::NEG_INFINITY, |s| s.score)
        };
        let (off, standard, most) = (score_at(0.0), score_at(1.0), score_at(2.0));
        println!("{name}: off {off} standard {standard} most {most}");
        assert!(
            off < standard && standard < most,
            "{name}: {off} / {standard} / {most}"
        );
    }
}

/// Ignore removes a title's influence but it stays seen (never recommended).
#[test]
fn ignored_titles_shape_nothing_and_stay_excluded() {
    let all = catalog();
    let profiles: HashMap<String, TitleProfile> = all
        .iter()
        .map(|t| (t.id.to_owned(), t.profile(Shape::Tmdb)))
        .collect();
    let candidates = || -> Vec<(TitleProfile, ())> {
        all.iter()
            .filter(|t| t.kind == ContentKind::Movie)
            .map(|t| (t.profile(Shape::Tmdb), ()))
            .collect()
    };
    let history = vec![eval_data::w("tt9100001", 1), eval_data::w("tt9100301", 3)];
    let mut settings = phoenix_recommend::RecommendSettings::default();
    let before = rank_offline(
        &history,
        &profiles,
        ContentKind::Movie,
        NOW,
        Vec::new(),
        &settings,
        candidates(),
        30,
    );
    assert!(
        before.iter().any(|s| s.profile.imdb_id == "tt9100002"),
        "space pick"
    );
    settings.ignored.insert("tt9100001".into());
    let after = rank_offline(
        &history,
        &profiles,
        ContentKind::Movie,
        NOW,
        Vec::new(),
        &settings,
        candidates(),
        30,
    );
    assert!(
        !after.iter().any(|s| s.profile.imdb_id == "tt9100001"),
        "still seen"
    );
    let pos = |v: &[phoenix_recommend::rank::Scored<()>], id: &str| {
        v.iter().position(|s| s.profile.imdb_id == id)
    };
    assert!(
        pos(&after, "tt9100002") > pos(&before, "tt9100002") || pos(&after, "tt9100002").is_none(),
        "the ignored space film no longer pulls space picks up"
    );
    settings.ignored.insert("tt9100301".into());
    let none = rank_offline(
        &history,
        &profiles,
        ContentKind::Movie,
        NOW,
        Vec::new(),
        &settings,
        candidates(),
        30,
    );
    assert!(none.is_empty(), "nothing left to learn from");
}

/// The preview re-ranks Home's frozen inputs: with the saved settings it is
/// exactly Home's list (all 30), it makes no requests, and a draft that
/// changes a weight changes the order without touching the network.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preview_with_saved_settings_equals_home_and_makes_no_requests() {
    use phoenix_recommend::{RecommendSettings, Recommender};
    let mut changed = 0;
    for case in cases().iter().filter(|c| c.split == Split::Dev) {
        let server = eval_data::server::start().await;
        let client =
            phoenix_catalog::CatalogClient::with_options(Some(&server.base), None).unwrap();
        let rec = Recommender::new(std::sync::Arc::new(client));
        let saved = RecommendSettings::default();
        let home = rec
            .for_you_with_settings(
                case.kind,
                &case.history,
                NOW,
                LIMIT,
                case.activity.clone(),
                &saved,
            )
            .await;
        let (captured, snapshot) = rec
            .preview_snapshot(
                case.kind,
                &case.history,
                NOW,
                LIMIT,
                case.activity.clone(),
                &saved,
            )
            .await;
        let ids = |v: &[phoenix_recommend::Recommendation]| -> Vec<String> {
            v.iter().map(|r| r.title.imdb_id().to_owned()).collect()
        };
        assert_eq!(
            ids(&home),
            ids(&captured),
            "{}: capture differs from Home",
            case.name
        );
        let before = server.log.lock().unwrap().requests.len();
        let preview = snapshot.rank(&saved, LIMIT);
        assert_eq!(
            ids(&home),
            ids(&preview.picks),
            "{}: preview differs from Home",
            case.name
        );
        let reasons = |v: &[phoenix_recommend::Recommendation]| -> Vec<String> {
            v.iter().map(|r| r.reason.label()).collect()
        };
        assert_eq!(
            reasons(&home),
            reasons(&preview.picks),
            "{}: reasons differ",
            case.name
        );
        let mut draft = RecommendSettings::default();
        draft.weights.genres = 0.0;
        draft.weights.makers = 2.0;
        draft.weights.familiarity = -1.0;
        if ids(&snapshot.rank(&draft, LIMIT).picks) != ids(&home) {
            changed += 1;
        }
        assert_eq!(
            server.log.lock().unwrap().requests.len(),
            before,
            "{}: preview fetched",
            case.name
        );
    }
    assert!(
        changed >= 12,
        "a draft changed only {changed} of 16 previews"
    );
}
