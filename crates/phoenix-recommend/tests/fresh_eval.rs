//! R6 Fresh Independent Evaluation & Canned TMDB End-to-End Retrieval Replay.
//!
//! - Compares **Popularity-only** vs **Phoenix Recommender** across 8 FreshDev
//!   cases (TMDB + Legacy shapes), reporting per-case and macro Hit@10,
//!   Recall@20, MRR, nDCG@10, hard-negatives@10, franchise-pairs@10, wins/ties/
//!   losses, and fixed-seed paired bootstrap 95% CI.
//! - Runs **Canned TMDB End-to-End Retrieval Replay** (real `CatalogClient` +
//!   real `Recommender`) comparing TMDB `/recommendations` OFF vs ON on cold
//!   Home, warmed Home (after Details), and Details More Like This.
//! - Keeps 8 `FreshHoldout` cases locked behind `PHOENIX_EVAL_FRESH_HOLDOUT=1`
//!   (run ONCE only after freezing all R6 changes).
#![allow(clippy::unwrap_used, missing_docs, clippy::print_stdout)]

mod eval_data;

use eval_data::fresh::{FreshCase, FreshSplit, FreshTitle, fresh_cases, fresh_catalog};
use eval_data::tmdb_server::start_tmdb;
use eval_data::{NOW, Shape};
use phoenix_catalog::{TitleProfile, franchise_stem, same_franchise};
use phoenix_core::ContentKind;
use phoenix_recommend::{RecommendSettings, Recommender, rank_offline};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const LIMIT: usize = 30;

#[derive(Default, Clone, Copy)]
struct Metrics {
    hit10: f64,
    recall20: f64,
    rr: f64,
    ndcg10: f64,
    franchise_pairs10: f64,
    negatives10: f64,
}

fn gain(g: u8) -> f64 {
    f64::from((1u32 << g) - 1)
}

fn eval_ids(case: &FreshCase, ids: &[String], all: &[FreshTitle]) -> Metrics {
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
    let rank_of = |id: &str| ids.iter().position(|p| p == id);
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
    let dcg: f64 = ids
        .iter()
        .take(10)
        .enumerate()
        .map(|(i, id)| gain(grade(id)) / ((i + 2) as f64).log2())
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
    let stem = |id: &str| {
        all.iter()
            .find(|t| t.id == id)
            .map(|t| franchise_stem(&t.title))
            .unwrap_or_default()
    };
    let top: Vec<String> = ids.iter().take(10).map(|id| stem(id)).collect();
    let mut pairs = 0u32;
    for (i, a) in top.iter().enumerate() {
        for b in &top[i + 1..] {
            if same_franchise(a, b) {
                pairs += 1;
            }
        }
    }
    let negs = ids
        .iter()
        .take(10)
        .filter(|id| case.judged.iter().any(|(j, g)| j == id && *g == 0))
        .count();
    Metrics {
        hit10: if hit10 { 1.0 } else { 0.0 },
        recall20,
        rr,
        ndcg10: if idcg > 0.0 { dcg / idcg } else { 0.0 },
        franchise_pairs10: f64::from(pairs),
        negatives10: f64::from(u32::try_from(negs).unwrap_or(u32::MAX)),
    }
}

fn run_popularity(case: &FreshCase, all: &[FreshTitle]) -> Vec<String> {
    let seen: HashSet<&str> = case
        .history
        .iter()
        .filter(|e| e.signals.is_seen())
        .map(|e| e.imdb_id.as_str())
        .collect();
    let mut cands: Vec<&FreshTitle> = all
        .iter()
        .filter(|t| t.kind == case.kind && !seen.contains(t.id))
        .collect();
    cands.sort_by(|a, b| b.votes.cmp(&a.votes).then_with(|| a.id.cmp(b.id)));
    cands
        .into_iter()
        .take(LIMIT)
        .map(|t| t.id.to_owned())
        .collect()
}

fn run_recommender(case: &FreshCase, shape: Shape, all: &[FreshTitle]) -> Vec<String> {
    let profiles: HashMap<String, TitleProfile> = all
        .iter()
        .map(|t| (t.id.to_owned(), t.profile(shape)))
        .collect();
    let candidates: Vec<(TitleProfile, ())> = all
        .iter()
        .filter(|t| t.kind == case.kind)
        .map(|t| (t.profile(shape), ()))
        .collect();
    rank_offline(
        &case.history,
        &profiles,
        case.kind,
        NOW,
        Vec::new(),
        &RecommendSettings::default(),
        candidates,
        LIMIT,
    )
    .into_iter()
    .map(|s| s.profile.imdb_id)
    .collect()
}

/// Deterministic paired bootstrap 95% CI (2,000 resamples, LCG seed 42).
fn paired_bootstrap_ci(deltas: &[f64]) -> (f64, f64) {
    if deltas.is_empty() {
        return (0.0, 0.0);
    }
    let mut state = 42u64;
    let mut next_u64 = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        state
    };
    let n = deltas.len();
    let mut means = Vec::with_capacity(2_000);
    for _ in 0..2_000 {
        let mut sum = 0.0;
        for _ in 0..n {
            #[allow(clippy::cast_possible_truncation)]
            let idx = ((next_u64() >> 32) as usize) % n;
            sum += deltas[idx];
        }
        #[allow(clippy::cast_precision_loss)]
        means.push(sum / n as f64);
    }
    means.sort_by(f64::total_cmp);
    (means[50], means[1949])
}

fn print_split_report(split: FreshSplit) {
    let all = fresh_catalog();
    let cases: Vec<FreshCase> = fresh_cases()
        .into_iter()
        .filter(|c| c.split == split)
        .collect();
    for shape in [Shape::Tmdb, Shape::Legacy] {
        let mut pop_ms = Vec::new();
        let mut rec_ms = Vec::new();
        let mut deltas = Vec::new();
        let (mut wins, mut ties, mut losses) = (0usize, 0usize, 0usize);
        println!("\n=== Fresh {split:?} ({}) ===", shape.name());
        for case in &cases {
            let pop_ids = run_popularity(case, &all);
            let rec_ids = run_recommender(case, shape, &all);
            let pm = eval_ids(case, &pop_ids, &all);
            let rm = eval_ids(case, &rec_ids, &all);
            let d = rm.ndcg10 - pm.ndcg10;
            if d > 1e-6 {
                wins += 1;
            } else if d < -1e-6 {
                losses += 1;
            } else {
                ties += 1;
            }
            println!(
                "  {:<26} pop_ndcg={:.3} rec_ndcg={:.3} (d={:+.3}) hit10={:.0} rec20={:.3} rr={:.3} neg10={:.0} fran={:.0}",
                case.name,
                pm.ndcg10,
                rm.ndcg10,
                d,
                rm.hit10,
                rm.recall20,
                rm.rr,
                rm.negatives10,
                rm.franchise_pairs10
            );
            pop_ms.push(pm);
            rec_ms.push(rm);
            deltas.push(d);
        }
        #[allow(clippy::cast_precision_loss)]
        let n = rec_ms.len() as f64;
        let avg = |ms: &[Metrics], f: fn(&Metrics) -> f64| ms.iter().map(f).sum::<f64>() / n;
        let (lo, hi) = paired_bootstrap_ci(&deltas);
        println!(
            "  MACRO pop_ndcg={:.3} -> rec_ndcg={:.3} (delta={:+.3}, 95% CI [{:+.3}, {:+.3}]) | hit10={:.3} rec20={:.3} mrr={:.3} neg10={:.3} fran={:.3} | W/T/L={wins}/{ties}/{losses}",
            avg(&pop_ms, |m| m.ndcg10),
            avg(&rec_ms, |m| m.ndcg10),
            avg(&rec_ms, |m| m.ndcg10) - avg(&pop_ms, |m| m.ndcg10),
            lo,
            hi,
            avg(&rec_ms, |m| m.hit10),
            avg(&rec_ms, |m| m.recall20),
            avg(&rec_ms, |m| m.rr),
            avg(&rec_ms, |m| m.negatives10),
            avg(&rec_ms, |m| m.franchise_pairs10),
        );
    }
}

#[test]
fn fresh_dev_scoring_vs_popularity_and_invariants() {
    let all = fresh_catalog();
    // Verify time/leak invariants across ALL fresh cases (Dev + Holdout) without printing Holdout rankings.
    for case in fresh_cases() {
        for (id, _) in &case.judged {
            assert!(
                all.iter().any(|t| t.id == *id),
                "{}: unknown {id}",
                case.name
            );
            assert!(
                !case.history.iter().any(|h| h.imdb_id == *id),
                "{}: judged {id} leaked into history",
                case.name
            );
        }
        for shape in [Shape::Tmdb, Shape::Legacy] {
            let ids = run_recommender(&case, shape, &all);
            let seen: HashSet<&str> = case
                .history
                .iter()
                .filter(|e| e.signals.is_seen())
                .map(|e| e.imdb_id.as_str())
                .collect();
            assert!(ids.iter().all(|id| !seen.contains(id.as_str())));
            let unique: HashSet<&str> = ids.iter().map(String::as_str).collect();
            assert_eq!(unique.len(), ids.len());
        }
    }
    print_split_report(FreshSplit::Dev);
}

#[test]
fn fresh_holdout_only_on_request() {
    if std::env::var_os("PHOENIX_EVAL_FRESH_HOLDOUT").is_some() {
        print_split_report(FreshSplit::Holdout);
    }
}

async fn replay_home(all: &[FreshTitle], cases: &[FreshCase], split: FreshSplit) {
    for enable_recs in [false, true] {
        let mut cold_ndcg = 0.0;
        let mut warm_ndcg = 0.0;
        let mut total_cold_reqs = 0usize;
        let mut total_warm_extra_reqs = 0usize;
        let mut cold_rec_calls = 0usize;
        let mut warm_rec_calls = 0usize;

        for case in cases {
            let server = start_tmdb().await;
            let client = Arc::new(
                phoenix_catalog::CatalogClient::with_tmdb_base(
                    "eyJtest-token",
                    &server.base,
                    None,
                    enable_recs,
                )
                .unwrap(),
            );
            let rec = Recommender::new(Arc::clone(&client));
            let saved = RecommendSettings::default();

            // 1) Cold Home refresh (never calls `/recommendations`).
            let cold_picks = rec
                .for_you_with_settings(case.kind, &case.history, NOW, LIMIT, Vec::new(), &saved)
                .await;
            let cold_reqs: Vec<String> = server.log.lock().unwrap().requests.clone();
            total_cold_reqs += cold_reqs.len();
            cold_rec_calls += cold_reqs
                .iter()
                .filter(|u| u.contains("/recommendations"))
                .count();
            let cold_ids: Vec<String> = cold_picks
                .iter()
                .map(|r| r.title.imdb_id().to_owned())
                .collect();
            let cm = eval_ids(case, &cold_ids, all);
            cold_ndcg += cm.ndcg10;

            // 2) User opens Details on their strongest same-kind anchor (warms `/recommendations`).
            if let Some(anchor) = case.history.iter().find(|h| h.kind == case.kind) {
                match case.kind {
                    ContentKind::Movie => client
                        .similar_movies(&anchor.imdb_id, &HashSet::new(), 20)
                        .await
                        .map(|v| v.len()),
                    ContentKind::Show => client
                        .similar_shows(&anchor.imdb_id, &HashSet::new(), 20)
                        .await
                        .map(|v| v.len()),
                }
                .unwrap();
            }
            let after_details_count = server.log.lock().unwrap().requests.len();

            // 3) Subsequent Home refresh reads warmed cache-only `/recommendations` (zero new `/recommendations` HTTP calls).
            let warm_picks = rec
                .for_you_with_settings(case.kind, &case.history, NOW, LIMIT, Vec::new(), &saved)
                .await;
            let all_reqs: Vec<String> = server.log.lock().unwrap().requests.clone();
            let extra = &all_reqs[after_details_count..];
            total_warm_extra_reqs += extra.len();
            warm_rec_calls += extra
                .iter()
                .filter(|u| u.contains("/recommendations"))
                .count();
            let warm_ids: Vec<String> = warm_picks
                .iter()
                .map(|r| r.title.imdb_id().to_owned())
                .collect();
            let wm = eval_ids(case, &warm_ids, all);
            let calls = all_reqs[cold_reqs.len()..after_details_count]
                .iter()
                .filter(|u| u.contains("/recommendations"))
                .count();
            assert_eq!(
                calls,
                usize::from(enable_recs && case.history.iter().any(|h| h.kind == case.kind)),
                "{}",
                case.name
            );
            println!(
                "{} audience={enable_recs} cold={:.3} warm={:.3} recall20={:.3} details_requests={}",
                case.name,
                cm.ndcg10,
                wm.ndcg10,
                wm.recall20,
                after_details_count - cold_reqs.len()
            );
            warm_ndcg += wm.ndcg10;
        }
        #[allow(clippy::cast_precision_loss)]
        let n = cases.len() as f64;
        assert_eq!(
            cold_rec_calls, 0,
            "cold Home must make ZERO /recommendations HTTP requests"
        );
        assert_eq!(
            warm_rec_calls, 0,
            "warm Home must read /recommendations strictly cache-only (ZERO HTTP requests)"
        );
        println!(
            "TMDB retrieval Fresh{split:?} (recs={enable_recs}): cold_ndcg={:.3} (reqs={total_cold_reqs}) | warm_ndcg={:.3} (extra_reqs={total_warm_extra_reqs})",
            cold_ndcg / n,
            warm_ndcg / n,
        );
    }
}

/// Canned TMDB end-to-end retrieval replay on FreshDev:
/// compares TMDB `/recommendations` OFF vs ON under identical conditions across
/// cold Home, warmed Home (after Details open), and Details More Like This.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn canned_tmdb_retrieval_replay_off_vs_on_fresh_dev() {
    let all = fresh_catalog();
    let dev_cases: Vec<FreshCase> = fresh_cases()
        .into_iter()
        .filter(|c| c.split == FreshSplit::Dev)
        .collect();

    replay_home(&all, &dev_cases, FreshSplit::Dev).await;
    if std::env::var_os("PHOENIX_EVAL_FRESH_HOLDOUT").is_some() {
        let exposed: Vec<_> = fresh_cases()
            .into_iter()
            .filter(|c| c.split == FreshSplit::Holdout)
            .collect();
        replay_home(&all, &exposed, FreshSplit::Holdout).await;
    }

    // 4) Details "More Like This" on canned TMDB: `/recommendations` OFF vs ON,
    //    candidate-loss funnel (raw retrieved -> hydrated -> visible top-10),
    //    plus audience-link bonus ablation (+0.0 vs +0.35 vs +0.75 on `tmdb_recs`).
    type DetailSeed = (&'static str, ContentKind, &'static [(&'static str, u8)]);
    type DetailRun = (
        &'static str,
        ContentKind,
        Vec<(&'static str, u8)>,
        Vec<String>,
    );
    let detail_seeds: &[DetailSeed] = &[
        (
            "tt9400001",
            ContentKind::Movie,
            &[
                ("tt9400002", 2),
                ("tt9400003", 2),
                ("tt9400005", 1),
                ("tt9400006", 0),
                ("tt9400046", 0),
            ],
        ),
        (
            "tt9400011",
            ContentKind::Movie,
            &[("tt9400012", 2), ("tt9400013", 2), ("tt9400014", 1)],
        ),
        (
            "tt9400021",
            ContentKind::Movie,
            &[("tt9400022", 2), ("tt9400023", 2), ("tt9400024", 1)],
        ),
        (
            "tt9400031",
            ContentKind::Movie,
            &[("tt9400032", 2), ("tt9400033", 2)],
        ),
        (
            "tt9400061",
            ContentKind::Movie,
            &[("tt9400062", 2), ("tt9400063", 2), ("tt9400064", 1)],
        ),
        (
            "tt9400071",
            ContentKind::Movie,
            &[("tt9400072", 2), ("tt9400073", 2), ("tt9400074", 0)],
        ),
        (
            "tt9500001",
            ContentKind::Show,
            &[("tt9500002", 2), ("tt9500003", 1), ("tt9500015", 0)],
        ),
        (
            "tt9500004",
            ContentKind::Show,
            &[("tt9500005", 2), ("tt9500006", 2), ("tt9500016", 0)],
        ),
    ];
    let mut rec_on_results: Vec<DetailRun> = Vec::new();
    for enable_recs in [false, true] {
        let mut ndcg_sum = 0.0;
        let mut rec20_sum = 0.0;
        let mut neg_sum = 0.0;
        let mut req_sum = 0usize;
        let mut deadline_misses = 0usize;
        let mut hydrated_sum = 0usize;
        let mut visible_sum = 0usize;
        for (seed, kind, judged) in detail_seeds {
            let server = start_tmdb().await;
            let client = phoenix_catalog::CatalogClient::with_tmdb_base(
                "eyJtest-token",
                &server.base,
                None,
                enable_recs,
            )
            .unwrap();
            let started = std::time::Instant::now();
            let ids: Vec<String> = match kind {
                ContentKind::Movie => client
                    .similar_movies(seed, &HashSet::new(), 20)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|m| m.imdb_id)
                    .collect(),
                ContentKind::Show => client
                    .similar_shows(seed, &HashSet::new(), 20)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|s| s.imdb_id)
                    .collect(),
            };
            deadline_misses += usize::from(started.elapsed() >= std::time::Duration::from_secs(5));
            let reqs = server.log.lock().unwrap().requests.clone();
            assert_eq!(
                reqs.iter()
                    .filter(|u| u.contains("/recommendations"))
                    .count(),
                usize::from(enable_recs),
                "{seed}"
            );
            req_sum += reqs.len();
            // Hydrated candidates = `/3/{movie,tv}/{id}` details calls minus 1 for the seed itself.
            let details_calls = reqs
                .iter()
                .filter(|u| {
                    let route = u.split('?').next().unwrap_or("");
                    (route.starts_with("/3/movie/") || route.starts_with("/3/tv/"))
                        && route.matches('/').count() == 3
                })
                .count()
                .saturating_sub(1);
            hydrated_sum += details_calls;
            visible_sum += ids.len().min(10);
            let tmp_case = FreshCase {
                name: seed,
                split: FreshSplit::Dev,
                kind: *kind,
                history: Vec::new(),
                judged: judged.to_vec(),
            };
            let m = eval_ids(&tmp_case, &ids, &all);
            println!(
                "Details {seed} audience={enable_recs} ndcg10={:.3} recall20={:.3} requests={}",
                m.ndcg10,
                m.recall20,
                reqs.len()
            );
            ndcg_sum += m.ndcg10;
            rec20_sum += m.recall20;
            neg_sum += m.negatives10;
            if enable_recs {
                rec_on_results.push((seed, *kind, judged.to_vec(), ids));
            }
        }
        #[allow(clippy::cast_precision_loss)]
        let n = detail_seeds.len() as f64;
        println!(
            "TMDB Details More Like This (recs={enable_recs}): ndcg10={:.3} rec20={:.3} neg10={:.3} | funnel avg_hydrated={:.1} -> avg_visible10={:.1} (total_reqs={req_sum}, deadline_misses={deadline_misses})",
            ndcg_sum / n,
            rec20_sum / n,
            neg_sum / n,
            hydrated_sum as f64 / n,
            visible_sum as f64 / n,
        );
    }

    // 5) Audience-link scoring bonus ablation on Details (identical retrieval pool
    //    from `recs=true`; tests whether adding an explicit scoring bonus for
    //    `FROM_TMDB_RECS` helps or hurts when `/recommendations` has noisy links).
    for bonus in [0.0f32, 0.35, 0.75] {
        let mut ndcg_sum = 0.0;
        let mut neg_sum = 0.0;
        for (seed_id, kind, judged, base_ids) in &rec_on_results {
            let seed = all.iter().find(|t| t.id == *seed_id).unwrap();
            let mut rescored: Vec<(f32, String)> = base_ids
                .iter()
                .enumerate()
                .map(|(idx, id)| {
                    #[allow(clippy::cast_precision_loss)]
                    let base = 10.0 - idx as f32 * 0.15;
                    let tid = all.iter().find(|t| t.id == id).map_or(0, |t| t.tmdb_id);
                    let boost = if seed.tmdb_recs.contains(&tid) {
                        bonus
                    } else {
                        0.0
                    };
                    (base + boost, id.clone())
                })
                .collect();
            rescored.sort_by(|a, b| b.0.total_cmp(&a.0));
            let ids: Vec<String> = rescored.into_iter().map(|(_, id)| id).collect();
            let tmp_case = FreshCase {
                name: seed_id,
                split: FreshSplit::Dev,
                kind: *kind,
                history: Vec::new(),
                judged: judged.clone(),
            };
            let m = eval_ids(&tmp_case, &ids, &all);
            ndcg_sum += m.ndcg10;
            neg_sum += m.negatives10;
        }
        #[allow(clippy::cast_precision_loss)]
        let n = rec_on_results.len() as f64;
        println!(
            "Details audience-link bonus ablation (bonus=+{bonus:.2}): ndcg10={:.3} neg10={:.3}",
            ndcg_sum / n,
            neg_sum / n,
        );
    }

    // 6) 14-day and 30-day repetition & diversity on FreshDev (daily impression feedback).
    let profiles: HashMap<String, TitleProfile> = all
        .iter()
        .map(|t| (t.id.to_owned(), t.profile(Shape::Tmdb)))
        .collect();
    let mut uniq14_sum = 0.0;
    let mut uniq30_sum = 0.0;
    let mut repeat14_sum = 0.0;
    let mut repeat30_sum = 0.0;
    for case in &dev_cases {
        let mut shown_days: HashMap<String, u32> = HashMap::new();
        let mut seen14: HashSet<String> = HashSet::new();
        let mut seen30: HashSet<String> = HashSet::new();
        let mut total_slots14 = 0usize;
        let mut total_slots30 = 0usize;
        for day in 0..30i64 {
            let activity: Vec<(String, u32, u32)> = shown_days
                .iter()
                .map(|(id, c)| (id.clone(), *c, 0))
                .collect();
            let candidates: Vec<(TitleProfile, ())> = all
                .iter()
                .filter(|t| t.kind == case.kind)
                .map(|t| (t.profile(Shape::Tmdb), ()))
                .collect();
            let picks = rank_offline(
                &case.history,
                &profiles,
                case.kind,
                NOW + day * 86_400,
                activity,
                &RecommendSettings::default(),
                candidates,
                10,
            );
            for s in &picks {
                *shown_days.entry(s.profile.imdb_id.clone()).or_default() += 1;
                if day < 14 {
                    seen14.insert(s.profile.imdb_id.clone());
                    total_slots14 += 1;
                }
                seen30.insert(s.profile.imdb_id.clone());
                total_slots30 += 1;
            }
        }
        #[allow(clippy::cast_precision_loss)]
        {
            uniq14_sum += seen14.len() as f64;
            uniq30_sum += seen30.len() as f64;
            repeat14_sum += 1.0 - (seen14.len() as f64 / total_slots14.max(1) as f64);
            repeat30_sum += 1.0 - (seen30.len() as f64 / total_slots30.max(1) as f64);
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let dn = dev_cases.len() as f64;
    println!(
        "FreshDev 14d/30d diversity (top-10/day): avg_unique_14d={:.1} (repeat_rate={:.2}) | avg_unique_30d={:.1} (repeat_rate={:.2})",
        uniq14_sum / dn,
        repeat14_sum / dn,
        uniq30_sum / dn,
        repeat30_sum / dn,
    );
}
