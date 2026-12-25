//! Home "New episodes": one card per followed show once a new episode is out.
//!
//! - An episode is *out* one day after its air date ([`OUT_DELAY_SECS`]): air
//!   dates carry no time zone, and sources need time to appear. An episode
//!   without an air date never counts.
//! - Only regular seasons count (season 0, the specials, never does).
//! - A started show (any watched or in-progress episode) gets a card for the
//!   next episode to watch: the first out, unwatched episode after the highest
//!   watched one, else the first out, unwatched one (the show page opens the
//!   same way). It needs at least one out, unwatched episode that came out in
//!   the last [`NEW_WINDOW_SECS`] (an old backlog alone isn't new), and no card
//!   when that next episode is already in Continue Watching.
//! - A show not started yet gets a card only for a season premiere (episode 1)
//!   that came out in that window.

use phoenix_core::Episode;
use std::collections::HashSet;

/// How long after its air date an episode counts as out (1 day).
pub const OUT_DELAY_SECS: i64 = 86_400;
/// How recently an episode must have come out to make its show "new" (30 days).
pub const NEW_WINDOW_SECS: i64 = 30 * 86_400;
/// A show counts as followed while an episode was watched in this window
/// (90 days); favorites always do.
pub const FOLLOW_WINDOW_SECS: i64 = 90 * 86_400;

/// What the user has done with one show, as `(season, episode)` pairs.
#[derive(Debug, Clone, Default)]
pub struct ShowProgress {
    /// Episodes marked watched (any age).
    pub watched: HashSet<(u32, u32)>,
    /// Episodes in Continue Watching (started, not finished).
    pub in_progress: HashSet<(u32, u32)>,
}

impl ShowProgress {
    fn started(&self) -> bool {
        !self.watched.is_empty() || !self.in_progress.is_empty()
    }
}

/// One show's card in the "New episodes" row.
#[derive(Debug, Clone, PartialEq)]
pub struct NewEpisode {
    /// Season of the episode to open.
    pub season: u32,
    /// Episode number of the episode to open.
    pub episode: u32,
    /// Its title.
    pub title: String,
    /// Its still image, when the catalog has one.
    pub thumbnail: Option<String>,
    /// Its air date (unix seconds).
    pub first_aired: Option<i64>,
    /// Order key: air date of the newest out, unwatched episode in the new
    /// window (a premiere card: the premiere's own).
    pub came_out: i64,
    /// Out, unwatched episodes after this one.
    pub more_count: u32,
    /// A season premiere of a show not started yet.
    pub premiere: bool,
}

/// The card for one show, or `None` when it has nothing new for the user.
pub fn new_episode(episodes: &[Episode], progress: &ShowProgress, now: i64) -> Option<NewEpisode> {
    let out_at = |e: &Episode| {
        e.first_aired
            .map(|t| t.saturating_add(OUT_DELAY_SECS))
            .filter(|&t| t <= now)
    };
    let is_new = |e: &Episode| out_at(e).is_some_and(|t| t >= now - NEW_WINDOW_SECS);
    let mut regular: Vec<&Episode> = episodes.iter().filter(|e| e.season > 0).collect();
    regular.sort_by_key(|e| (e.season, e.episode));

    if !progress.started() {
        let premiere = regular
            .iter()
            .filter(|e| e.episode == 1 && is_new(e))
            .max_by_key(|e| (e.first_aired, e.season))?;
        return Some(card(premiere, premiere.first_aired.unwrap_or(now), 0, true));
    }

    let unwatched =
        |e: &&&Episode| out_at(e).is_some() && !progress.watched.contains(&(e.season, e.episode));
    let newest = regular
        .iter()
        .filter(unwatched)
        .filter(|e| is_new(e))
        .filter_map(|e| e.first_aired)
        .max()?;
    // The user's position: the furthest watched or started episode. Started and
    // not finished means it sits in Continue Watching, which already offers it.
    let reached = |e: &&Episode| {
        let key = (e.season, e.episode);
        progress.watched.contains(&key) || progress.in_progress.contains(&key)
    };
    let highest = regular.iter().rposition(reached);
    if let Some(i) = highest {
        let key = (regular[i].season, regular[i].episode);
        if !progress.watched.contains(&key) {
            return None;
        }
    }
    let after_highest = highest.map_or(0, |i| i + 1);
    let next_idx = (after_highest..regular.len())
        .chain(0..after_highest)
        .find(|&i| unwatched(&&regular[i]))?;
    let next = regular[next_idx];
    if progress.in_progress.contains(&(next.season, next.episode)) {
        return None;
    }
    let more = regular[next_idx + 1..].iter().filter(unwatched).count();
    Some(card(
        next,
        newest,
        u32::try_from(more).unwrap_or(u32::MAX),
        false,
    ))
}

fn card(e: &Episode, came_out: i64, more_count: u32, premiere: bool) -> NewEpisode {
    NewEpisode {
        season: e.season,
        episode: e.episode,
        title: e.title.clone(),
        thumbnail: e.thumbnail.clone(),
        first_aired: e.first_aired,
        came_out,
        more_count,
        premiere,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;
    const DAY: i64 = 86_400;

    fn ep(season: u32, episode: u32, days_ago: Option<i64>) -> Episode {
        Episode {
            season,
            episode,
            title: format!("S{season}E{episode}"),
            overview: String::new(),
            first_aired: days_ago.map(|d| NOW - d * DAY),
            thumbnail: None,
            torrents: Vec::new(),
        }
    }

    fn at(season: u32, episode: u32, secs_ago: i64) -> Episode {
        Episode {
            first_aired: Some(NOW - secs_ago),
            ..ep(season, episode, None)
        }
    }

    fn watched(eps: &[(u32, u32)]) -> ShowProgress {
        ShowProgress {
            watched: eps.iter().copied().collect(),
            in_progress: HashSet::new(),
        }
    }

    fn pick(card: Option<NewEpisode>) -> Option<(u32, u32, u32)> {
        card.map(|c| (c.season, c.episode, c.more_count))
    }

    #[test]
    fn aired_today_is_not_out_yet() {
        let p = watched(&[(1, 1)]);
        let half_day = [ep(1, 1, Some(10)), at(1, 2, DAY / 2)];
        assert_eq!(new_episode(&half_day, &p, NOW), None);
        let one_day = [ep(1, 1, Some(10)), at(1, 2, DAY)];
        assert_eq!(pick(new_episode(&one_day, &p, NOW)), Some((1, 2, 0)));
    }

    #[test]
    fn episode_without_date_never_counts() {
        let eps = [ep(1, 1, Some(10)), ep(1, 2, None)];
        assert_eq!(new_episode(&eps, &watched(&[(1, 1)]), NOW), None);
    }

    #[test]
    fn caught_up_has_no_card() {
        let eps = [ep(1, 1, Some(10)), ep(1, 2, Some(3)), ep(1, 3, Some(-4))];
        assert_eq!(new_episode(&eps, &watched(&[(1, 1), (1, 2)]), NOW), None);
    }

    #[test]
    fn next_follows_highest_watched_and_counts_the_rest() {
        let eps = [
            ep(1, 1, Some(40)),
            ep(1, 2, Some(33)),
            ep(1, 3, Some(26)),
            ep(1, 4, Some(10)),
            ep(1, 5, Some(3)),
            ep(1, 6, Some(-4)),
        ];
        let card = new_episode(&eps, &watched(&[(1, 1), (1, 2), (1, 3)]), NOW).unwrap();
        assert_eq!((card.season, card.episode, card.more_count), (1, 4, 1));
        assert_eq!(card.came_out, NOW - 3 * DAY);
        assert_eq!(card.title, "S1E4");
        assert!(!card.premiere);
    }

    #[test]
    fn old_backlog_alone_is_not_new() {
        let eps = [ep(1, 1, Some(70)), ep(1, 2, Some(60))];
        assert_eq!(new_episode(&eps, &watched(&[(1, 1)]), NOW), None);
    }

    #[test]
    fn far_behind_with_new_season_starts_at_oldest_unwatched() {
        let mut eps: Vec<Episode> = (1..=3).map(|e| ep(1, e, Some(2000))).collect();
        eps.extend((4..=10).map(|e| ep(1, e, Some(1900))));
        eps.push(ep(4, 1, Some(3)));
        let card = new_episode(&eps, &watched(&[(1, 1), (1, 2), (1, 3)]), NOW);
        assert_eq!(pick(card), Some((1, 4, 7)));
    }

    #[test]
    fn wraps_to_first_unwatched() {
        let eps = [ep(1, 1, Some(400)), ep(1, 2, Some(2)), ep(1, 3, Some(400))];
        assert_eq!(
            pick(new_episode(&eps, &watched(&[(1, 3)]), NOW)),
            Some((1, 1, 1))
        );
    }

    #[test]
    fn specials_never_count() {
        let eps = [ep(1, 1, Some(10)), ep(0, 1, Some(3))];
        assert_eq!(new_episode(&eps, &watched(&[(1, 1)]), NOW), None);
    }

    #[test]
    fn next_in_continue_watching_gives_no_card() {
        let eps = [ep(1, 1, Some(10)), ep(1, 2, Some(3))];
        let p = ShowProgress {
            watched: [(1, 1)].into_iter().collect(),
            in_progress: [(1, 2)].into_iter().collect(),
        };
        assert_eq!(new_episode(&eps, &p, NOW), None);
    }

    #[test]
    fn in_progress_only_show_is_covered_by_continue_watching() {
        // Started at S4E1 (in Continue Watching, nothing marked watched); S4E2 is new.
        let mut eps: Vec<Episode> = (1..=3).map(|e| ep(1, e, Some(2000))).collect();
        eps.extend([ep(4, 1, Some(10)), ep(4, 2, Some(3))]);
        let p = ShowProgress {
            watched: HashSet::new(),
            in_progress: [(4, 1)].into_iter().collect(),
        };
        assert_eq!(new_episode(&eps, &p, NOW), None);
    }

    #[test]
    fn position_counts_the_furthest_in_progress_episode() {
        // Watched S1E1, then started S1E3 (in progress); S1E4 is new: S1E3 is
        // in Continue Watching, so no card (and never a wrap back to S1E2).
        let eps = [
            ep(1, 1, Some(40)),
            ep(1, 2, Some(33)),
            ep(1, 3, Some(26)),
            ep(1, 4, Some(3)),
        ];
        let p = ShowProgress {
            watched: [(1, 1)].into_iter().collect(),
            in_progress: [(1, 3)].into_iter().collect(),
        };
        assert_eq!(new_episode(&eps, &p, NOW), None);
    }

    #[test]
    fn unstarted_show_only_for_premiere() {
        let none = ShowProgress::default();
        let mid_season = [ep(3, 1, Some(40)), ep(3, 2, Some(3))];
        assert_eq!(new_episode(&mid_season, &none, NOW), None);
        let premiere = [ep(2, 8, Some(300)), ep(3, 1, Some(5)), ep(3, 2, Some(3))];
        let card = new_episode(&premiere, &none, NOW).unwrap();
        assert_eq!((card.season, card.episode, card.more_count), (3, 1, 0));
        assert!(card.premiere);
        assert_eq!(card.came_out, NOW - 5 * DAY);
    }

    #[test]
    fn unstarted_premiere_outside_window() {
        let eps = [ep(3, 1, Some(40)), ep(3, 2, Some(33))];
        assert_eq!(new_episode(&eps, &ShowProgress::default(), NOW), None);
    }
}
