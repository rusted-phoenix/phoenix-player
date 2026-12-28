//! TMDB answers → Phoenix types (`Movie`, `Show`, `TitleProfile`, …).

use super::Details;
use super::keywords::relevance;
use crate::cinemeta::parse_iso_unix;
use crate::plot::Plot;
use crate::{ProfiledTitle, Title, TitleProfile, themes};
use phoenix_core::{Day, Episode, Images, Movie, Release, Show, ShowSummary};
use phoenix_tmdb::{Credits, Kind, ListItem, MovieDetails, TvDetails, genres, images};

/// Top-billed cast kept per title (Cinemeta lists about as many).
const CAST: usize = 4;

/// Year of a `YYYY-MM-DD` date.
pub(crate) fn year(date: Option<&str>) -> Option<u16> {
    let y = date?.get(..4)?;
    y.parse().ok().filter(|y| (1870..=2200).contains(y))
}

/// Unix seconds of a `YYYY-MM-DD` date.
pub(crate) fn unix(date: Option<&str>) -> Option<i64> {
    date.filter(|d| d.len() >= 10).and_then(parse_iso_unix)
}

/// TMDB's score, when anyone voted.
pub(crate) fn rating(average: Option<f32>, votes: Option<u32>) -> Option<f32> {
    let a = average.filter(|a| *a > 0.0 && a.is_finite())?;
    (votes.unwrap_or(0) > 0).then_some((a * 10.0).round() / 10.0)
}

fn names<'a>(it: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in it {
        let n = n.trim();
        if !n.is_empty() && !out.iter().any(|o| o == n) {
            out.push(n.to_owned());
        }
    }
    out
}

fn cast(credits: Option<&Credits>) -> Vec<String> {
    let Some(c) = credits else { return Vec::new() };
    let mut cast: Vec<_> = c.cast.iter().collect();
    cast.sort_by_key(|m| m.order.unwrap_or(u32::MAX));
    names(cast.into_iter().map(|m| m.name.as_str()))
        .into_iter()
        .take(CAST)
        .collect()
}

fn crew(credits: Option<&Credits>, jobs: &[&str]) -> Vec<String> {
    let Some(c) = credits else { return Vec::new() };
    names(
        c.crew
            .iter()
            .filter(|m| jobs.iter().any(|j| m.did(j)))
            .map(|m| m.name.as_str()),
    )
}

fn genre_keys(kind: Kind, genres: &[phoenix_tmdb::NamedId]) -> Vec<String> {
    let ids = genres.iter().filter_map(|g| u32::try_from(g.id).ok());
    genres::phoenix_keys_of(kind, ids)
}

/// A first showing at a festival or gala, before the public can see a movie.
const PREMIERE: u8 = 1;
/// What TMDB calls a movie that is not finished.
const IN_THE_MAKING: [&str; 4] = ["Rumored", "Planned", "In Production", "Post Production"];

/// When people can first watch a movie: its first release anywhere that is not
/// just a premiere. TMDB's own date and "Released" can also mean the premiere.
pub(crate) fn release(d: &MovieDetails) -> Release {
    let countries = d.release_dates.iter().flat_map(|r| &r.results);
    let public = countries
        .flat_map(|c| &c.release_dates)
        .filter(|r| r.kind != PREMIERE)
        .filter_map(|r| Day::parse(&r.release_date))
        .min();
    Release {
        date: public.or_else(|| d.release_date.as_deref().and_then(Day::parse)),
        in_the_making: d
            .status
            .as_deref()
            .is_some_and(|s| IN_THE_MAKING.contains(&s)),
    }
}

/// What a list row says about when a movie comes out: a day, or only a year.
pub(crate) fn row_release(row: &ListItem) -> (Release, Option<u16>) {
    let date = row.release_date.as_deref();
    let release = Release {
        date: date.and_then(Day::parse),
        in_the_making: false,
    };
    (release, year(date))
}

/// A movie for the details screen and lists.
pub(crate) fn movie(d: &MovieDetails) -> Option<Movie> {
    let imdb_id = d.imdb()?.to_owned();
    Some(Movie {
        imdb_id,
        tmdb_id: Some(d.id),
        title: d.title.clone(),
        year: year(d.release_date.as_deref()),
        release: release(d),
        synopsis: d.overview.clone().unwrap_or_default(),
        runtime_minutes: d.runtime.filter(|r| *r > 0),
        genres: genre_keys(Kind::Movie, &d.genres),
        rating: rating(d.vote_average, d.vote_count),
        certification: d.release_dates.as_ref().and_then(|r| r.us_certification()),
        trailer: d.videos.as_ref().and_then(|v| v.youtube_trailer()),
        directors: crew(d.credits.as_ref(), &["Director"]),
        cast: cast(d.credits.as_ref()),
        images: Images {
            poster: images::poster(d.poster_path.as_deref()),
            fanart: images::backdrop(d.backdrop_path.as_deref()),
        },
        torrents: Vec::new(),
    })
}

fn regular_seasons(d: &TvDetails) -> u32 {
    let n = d.seasons.iter().filter(|s| s.season_number > 0).count();
    u32::try_from(n)
        .ok()
        .filter(|n| *n > 0)
        .or(d.number_of_seasons)
        .unwrap_or(0)
}

/// TMDB's Animation genre id.
pub(crate) const ANIMATION_GENRE_ID: u64 = 16;

/// Whether a TMDB TV list row has both Animation (16) and original language `ja`.
pub(crate) fn list_item_is_likely_anime(row: &ListItem) -> bool {
    row.genre_ids.contains(&(ANIMATION_GENRE_ID as u32))
        && row
            .original_language
            .as_deref()
            .is_some_and(|l| l.trim().eq_ignore_ascii_case("ja"))
}

/// Whether TMDB TV details have both Animation (16) and original language `ja`.
pub(crate) fn tv_details_is_likely_anime(d: &TvDetails) -> bool {
    d.genres.iter().any(|g| g.id == ANIMATION_GENRE_ID)
        && d.original_language
            .as_deref()
            .is_some_and(|l| l.trim().eq_ignore_ascii_case("ja"))
}

/// When hydrated details omit genres or original language, keep a positive
/// anime classification already present on the list row.
pub(crate) fn preserve_list_anime(d: &TvDetails, list_anime: bool, summary: &mut ShowSummary) {
    if list_anime
        && (d.genres.is_empty()
            || d.original_language
                .as_deref()
                .is_none_or(|l| l.trim().is_empty()))
    {
        summary.likely_anime = true;
    }
}

/// A show as listed (no episodes).
pub(crate) fn show_summary(d: &TvDetails) -> Option<ShowSummary> {
    Some(ShowSummary {
        imdb_id: d.imdb()?.to_owned(),
        title: d.name.clone(),
        year: year(d.first_air_date.as_deref()),
        num_seasons: regular_seasons(d),
        rating: rating(d.vote_average, d.vote_count),
        synopsis: d.overview.as_deref().and_then(crate::cinemeta::plot),
        images: Images {
            poster: images::poster(d.poster_path.as_deref()),
            fanart: images::backdrop(d.backdrop_path.as_deref()),
        },
        likely_anime: tv_details_is_likely_anime(d),
    })
}

fn creators(d: &TvDetails) -> Vec<String> {
    let made = names(d.created_by.iter().map(|p| p.name.as_str()));
    if made.is_empty() {
        crew(d.credits.as_ref(), &["Executive Producer"])
            .into_iter()
            .take(2)
            .collect()
    } else {
        made
    }
}

/// A show with the episodes of every loaded season.
pub(crate) fn show(d: &TvDetails) -> Option<Show> {
    let summary = show_summary(d)?;
    let mut episodes: Vec<Episode> = d
        .season_details
        .iter()
        .flat_map(|s| s.episodes.iter())
        .filter(|e| e.episode_number > 0)
        .map(|e| Episode {
            season: e.season_number,
            episode: e.episode_number,
            title: if e.name.trim().is_empty() {
                format!("Episode {}", e.episode_number)
            } else {
                e.name.clone()
            },
            overview: e.overview.clone().unwrap_or_default(),
            first_aired: unix(e.air_date.as_deref()),
            thumbnail: images::still(e.still_path.as_deref()),
            torrents: Vec::new(),
        })
        .collect();
    episodes.sort_by_key(|e| (e.season, e.episode));
    episodes.dedup_by_key(|e| (e.season, e.episode));
    Some(Show {
        summary,
        synopsis: d.overview.clone().unwrap_or_default(),
        genres: genre_keys(Kind::Tv, &d.genres),
        status: d.status.clone().filter(|s| !s.trim().is_empty()),
        network: d.networks.first().map(|n| n.name.clone()),
        creators: creators(d),
        cast: cast(d.credits.as_ref()),
        episodes,
    })
}

fn countries(list: &[phoenix_tmdb::Country]) -> Vec<String> {
    names(list.iter().map(|c| c.name.as_str()))
}

fn theme_keys(
    keywords: &[phoenix_tmdb::Keyword],
    title: &str,
    overview: Option<&str>,
) -> Vec<String> {
    let keywords = keywords.iter().map(|k| (k.id, k.name.as_str()));
    themes::sorted(themes::taste_keys(keywords, title, overview))
}

/// [`story`] of a title.
pub(super) fn story_of(d: &Details) -> Plot {
    match d {
        Details::Movie(d) => story(&d.title, &d.tagline, d.keyword_list(), &d.overview),
        Details::Tv(d) => story(&d.name, &d.tagline, d.keyword_list(), &d.overview),
    }
}

/// What tells what a title is like in words: its name, slogan, the keywords
/// that describe it and its plot.
fn story(
    title: &str,
    tagline: &Option<String>,
    keywords: &[phoenix_tmdb::Keyword],
    overview: &Option<String>,
) -> Plot {
    let mut text = format!("{title}. {}. ", tagline.as_deref().unwrap_or_default());
    for k in keywords.iter().filter(|k| relevance(&k.name) >= 0.5) {
        text.push_str(&k.name);
        text.push_str(". ");
    }
    text.push_str(overview.as_deref().unwrap_or_default());
    Plot::new(&text)
}

/// How well known a title is, for the rankers' popularity (log-normalised
/// within each pool): its vote count. TMDB's own `popularity` is current
/// interest, so a famous film from a few years ago would rank as unknown
/// beside this month's releases (and be called a "Hidden gem").
fn how_known(votes: Option<u32>) -> Option<f64> {
    votes.filter(|&v| v > 0).map(f64::from)
}

/// What the rankers read about a movie.
pub(crate) fn movie_profile(d: &MovieDetails) -> Option<TitleProfile> {
    Some(TitleProfile {
        imdb_id: d.imdb()?.to_owned(),
        title: d.title.clone(),
        plot: story(&d.title, &d.tagline, d.keyword_list(), &d.overview),
        year: year(d.release_date.as_deref()),
        genres: genre_keys(Kind::Movie, &d.genres),
        rating: rating(d.vote_average, d.vote_count),
        popularity: how_known(d.vote_count),
        directors: crew(d.credits.as_ref(), &["Director"]),
        writers: crew(d.credits.as_ref(), &["Screenplay", "Writer"]),
        cast: cast(d.credits.as_ref()),
        countries: countries(&d.production_countries),
        themes: theme_keys(d.keyword_list(), &d.title, d.overview.as_deref()),
    })
}

/// What the rankers read about a show.
pub(crate) fn tv_profile(d: &TvDetails) -> Option<TitleProfile> {
    Some(TitleProfile {
        imdb_id: d.imdb()?.to_owned(),
        title: d.name.clone(),
        plot: story(&d.name, &d.tagline, d.keyword_list(), &d.overview),
        year: year(d.first_air_date.as_deref()),
        genres: genre_keys(Kind::Tv, &d.genres),
        rating: rating(d.vote_average, d.vote_count),
        popularity: how_known(d.vote_count),
        directors: creators(d),
        writers: crew(d.credits.as_ref(), &["Writer"]),
        cast: cast(d.credits.as_ref()),
        countries: countries(&d.production_countries),
        themes: theme_keys(d.keyword_list(), &d.name, d.overview.as_deref()),
    })
}

/// A listed title with its ranking metadata.
pub(crate) fn profiled(d: &Details) -> Option<ProfiledTitle> {
    match d {
        Details::Movie(m) => Some(ProfiledTitle {
            profile: movie_profile(m)?,
            released_unix: unix(m.release_date.as_deref()),
            title: Title::Movie(movie(m)?),
        }),
        Details::Tv(t) => Some(ProfiledTitle {
            profile: tv_profile(t)?,
            released_unix: unix(t.first_air_date.as_deref()),
            title: Title::Show(show_summary(t)?),
        }),
    }
}

/// A Phoenix list item made from hydrated details.
pub(crate) trait FromDetails: Sized {
    /// `None` for the other kind or a title without an IMDb id.
    fn from_details(d: &Details) -> Option<Self>;

    /// Like [`Self::from_details`], preserving list-row anime evidence when
    /// hydrated TV details omit genres or original language.
    fn from_details_with_row(d: &Details, row: &ListItem) -> Option<Self> {
        let _ = row;
        Self::from_details(d)
    }
}

impl FromDetails for Movie {
    fn from_details(d: &Details) -> Option<Self> {
        match d {
            Details::Movie(m) => movie(m),
            Details::Tv(_) => None,
        }
    }
}

impl FromDetails for ShowSummary {
    fn from_details(d: &Details) -> Option<Self> {
        match d {
            Details::Tv(t) => show_summary(t),
            Details::Movie(_) => None,
        }
    }

    fn from_details_with_row(d: &Details, row: &ListItem) -> Option<Self> {
        match d {
            Details::Tv(t) => {
                let mut summary = show_summary(t)?;
                preserve_list_anime(t, list_item_is_likely_anime(row), &mut summary);
                Some(summary)
            }
            Details::Movie(_) => None,
        }
    }
}

/// `(kind, id)` of the rows that are movies or shows (persons left out).
pub(crate) fn row_ids(rows: &[ListItem], fallback: Kind) -> Vec<(Kind, u64)> {
    let mut seen = std::collections::HashSet::new();
    rows.iter()
        .filter_map(|r| r.kind_or(fallback).map(|k| (k, r.id)))
        .filter(|key| seen.insert(*key))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_movie_is_out_once_the_public_can_see_it() {
        let day = |text: &str| Day::parse(text).unwrap();
        let today = day("2026-12-24");
        let movie = |date: &str, status: &str, releases: &[(u8, &str)]| -> Movie {
            let releases: Vec<String> = releases
                .iter()
                .map(|(kind, at)| {
                    format!(r#"{{"type":{kind},"release_date":"{at}T00:00:00.000Z"}}"#)
                })
                .collect();
            let json = format!(
                r#"{{"id":1,"imdb_id":"tt0000001","title":"Sintel","release_date":"{date}","status":"{status}",
                "release_dates":{{"results":[{{"iso_3166_1":"US","release_dates":[{}]}}]}}}}"#,
                releases.join(",")
            );
            super::movie(&serde_json::from_str(&json).unwrap()).unwrap()
        };
        // "Released" on TMDB, but only a festival has shown it so far.
        let festival = movie(
            "2026-09-10",
            "Released",
            &[(1, "2026-09-10"), (3, "2027-01-14")],
        );
        assert!(festival.is_upcoming(today));
        assert_eq!(festival.out_from(), Some(day("2027-01-14")));
        // Out in one country already, whatever the main date says.
        let abroad = movie(
            "2026-12-31",
            "Released",
            &[(4, "2026-11-05"), (3, "2026-12-31")],
        );
        assert!(!abroad.is_upcoming(today));
        // Put off: the new date counts. Without any, the status does.
        assert!(movie("2027-05-01", "Post Production", &[]).is_upcoming(today));
        assert!(movie("", "In Production", &[]).is_upcoming(today));
        // The status is behind, or nothing is known at all.
        assert!(!movie("2026-12-24", "Post Production", &[]).is_upcoming(today));
        assert!(!movie("", "Canceled", &[]).is_upcoming(today));
        assert!(!movie("", "", &[]).is_upcoming(today));
        // An old film back in cinemas is no new one.
        assert!(
            !movie(
                "1942-11-26",
                "Released",
                &[(1, "1942-11-26"), (3, "2027-02-14")]
            )
            .is_upcoming(today)
        );
    }

    fn movie_json() -> MovieDetails {
        serde_json::from_str(
            r#"{"id":45745,"imdb_id":"tt1727587","title":"Sintel","overview":"A lonely young woman searches for a baby dragon.",
            "release_date":"2010-09-27","runtime":15,"genres":[{"id":16,"name":"Animation"},{"id":14,"name":"Fantasy"}],
            "vote_average":7.234,"vote_count":900,"popularity":4.2,"poster_path":"/p.jpg","backdrop_path":"/b.jpg",
            "production_countries":[{"iso_3166_1":"NL","name":"Netherlands"}],
            "keywords":{"keywords":[{"id":12554,"name":"dragon"},{"id":9715,"name":"duringcreditsstinger"},{"id":777,"name":"lost friend"}]},
            "credits":{"cast":[{"id":2,"name":"B","order":1},{"id":1,"name":"A","order":0}],"crew":[{"id":3,"name":"Colin Levy","job":"Director"},{"id":4,"name":"W","job":"Screenplay"}]},
            "release_dates":{"results":[{"iso_3166_1":"US","release_dates":[{"certification":"","type":3},{"certification":"PG","type":4}]}]},
            "videos":{"results":[{"site":"YouTube","key":"teaser1","type":"Teaser","official":true},{"site":"YouTube","key":"trailer1","type":"Trailer","official":true}]}}"#,
        )
        .unwrap()
    }

    #[test]
    fn profile_popularity_is_how_known_not_current_interest() {
        let p = movie_profile(&movie_json()).unwrap();
        assert_eq!(p.popularity, Some(900.0));
    }

    #[test]
    fn maps_movie_fields() {
        let m = movie(&movie_json()).unwrap();
        assert_eq!(m.imdb_id, "tt1727587");
        assert_eq!(m.tmdb_id, Some(45745));
        assert_eq!(m.year, Some(2010));
        assert_eq!(m.runtime_minutes, Some(15));
        assert_eq!(m.genres, vec!["Animation", "Fantasy"]);
        assert_eq!(m.rating, Some(7.2));
        assert_eq!(m.certification.as_deref(), Some("PG"));
        assert_eq!(
            m.trailer.as_deref(),
            Some("https://www.youtube.com/watch?v=trailer1")
        );
        assert_eq!(m.directors, vec!["Colin Levy"]);
        assert_eq!(m.cast, vec!["A", "B"]);
        assert_eq!(
            m.images.poster.as_deref(),
            Some("https://image.tmdb.org/t/p/w500/p.jpg")
        );
    }

    #[test]
    fn profile_themes_from_keywords() {
        let p = movie_profile(&movie_json()).unwrap();
        assert!(p.themes.contains(&"kw:777".to_owned()), "{:?}", p.themes);
        assert!(
            !p.themes.iter().any(|t| t == "kw:9715"),
            "credits stinger is no theme"
        );
        assert_eq!(p.writers, vec!["W"]);
        assert_eq!(p.countries, vec!["Netherlands"]);
    }

    #[test]
    fn list_item_without_imdb_is_dropped() {
        let mut d = movie_json();
        d.imdb_id = None;
        assert!(movie(&d).is_none());
        assert!(movie_profile(&d).is_none());
        assert!(profiled(&Details::Movie(Box::new(d))).is_none());
    }

    #[test]
    fn maps_show_episodes_and_specials() {
        let mut d: TvDetails = serde_json::from_str(
            r#"{"id":1396,"name":"Show","first_air_date":"2008-01-20","external_ids":{"imdb_id":"tt0903747"},
            "genres":[{"id":10765,"name":"Sci-Fi & Fantasy"}],"created_by":[{"id":1,"name":"Maker"}],
            "networks":[{"id":2,"name":"AMC"}],"status":"Ended",
            "seasons":[{"season_number":0},{"season_number":1},{"season_number":2}]}"#,
        )
        .unwrap();
        let seasons = phoenix_tmdb::parse_tv(
            br#"{"id":1396,"season/0":{"season_number":0,"episodes":[{"episode_number":1,"season_number":0,"name":"Special","air_date":"2009-02-17"}]},
            "season/1":{"season_number":1,"episodes":[{"episode_number":2,"season_number":1,"name":""},{"episode_number":1,"season_number":1,"name":"Pilot","air_date":"2008-01-20","still_path":"/s.jpg"}]}}"#,
        )
        .unwrap();
        d.season_details = seasons.season_details;
        let s = show(&d).unwrap();
        assert_eq!(s.summary.num_seasons, 2);
        assert_eq!(s.genres, vec!["Sci-Fi", "Fantasy"]);
        assert_eq!(s.network.as_deref(), Some("AMC"));
        assert_eq!(s.creators, vec!["Maker"]);
        let eps: Vec<_> = s.episodes.iter().map(|e| (e.season, e.episode)).collect();
        assert_eq!(eps, vec![(0, 1), (1, 1), (1, 2)]);
        assert_eq!(s.episodes[1].title, "Pilot");
        assert_eq!(s.episodes[2].title, "Episode 2");
        assert_eq!(s.episodes[1].first_aired, Some(1_200_787_200));
        assert!(
            s.episodes[1]
                .thumbnail
                .as_deref()
                .unwrap()
                .ends_with("/w300/s.jpg")
        );
    }

    #[test]
    fn a_listed_show_keeps_its_synopsis() {
        let mut d: TvDetails = serde_json::from_str(
            r#"{"id":1,"name":"Open Series","external_ids":{"imdb_id":"tt9000021"},"overview":"Friends make open films."}"#,
        )
        .unwrap();
        let listed = show_summary(&d).unwrap();
        assert_eq!(listed.synopsis.as_deref(), Some("Friends make open films."));

        d.overview = Some("  ".into());
        assert_eq!(show_summary(&d).unwrap().synopsis, None);
    }

    #[test]
    fn rating_needs_votes() {
        assert_eq!(rating(Some(8.0), Some(0)), None);
        assert_eq!(rating(Some(0.0), Some(10)), None);
        assert_eq!(rating(Some(8.04), Some(10)), Some(8.0));
    }

    #[test]
    fn tmdb_anime_classification_requires_animation_16_and_ja() {
        let tv = |json: &str| -> ShowSummary {
            let d: TvDetails = serde_json::from_str(json).unwrap();
            show_summary(&d).unwrap()
        };
        assert!(
            tv(
                r#"{"id":1,"name":"Anime","original_language":"ja","genres":[{"id":16,"name":"Animation"},{"id":18,"name":"Drama"}],"external_ids":{"imdb_id":"tt9100001"}}"#
            )
            .likely_anime
        );
        // Mixed case and surrounding whitespace on original_language.
        assert!(
            tv(
                r#"{"id":2,"name":"Anime WS","original_language":" JA ","genres":[{"id":16,"name":"Animation"}],"external_ids":{"imdb_id":"tt9100002"}}"#
            )
            .likely_anime
        );
        // Japanese live-action stays visible.
        assert!(
            !tv(
                r#"{"id":3,"name":"J-Drama","original_language":"ja","genres":[{"id":18,"name":"Drama"}],"external_ids":{"imdb_id":"tt9100003"}}"#
            )
            .likely_anime
        );
        // Western animation stays visible.
        assert!(
            !tv(
                r#"{"id":4,"name":"Cartoon","original_language":"en","genres":[{"id":16,"name":"Animation"}],"external_ids":{"imdb_id":"tt9100004"}}"#
            )
            .likely_anime
        );
        // Missing language or missing genres stays visible.
        assert!(
            !tv(
                r#"{"id":5,"name":"No Lang","genres":[{"id":16,"name":"Animation"}],"external_ids":{"imdb_id":"tt9100005"}}"#
            )
            .likely_anime
        );
        assert!(
            !tv(
                r#"{"id":6,"name":"No Genres","original_language":"ja","external_ids":{"imdb_id":"tt9100006"}}"#
            )
            .likely_anime
        );
        // ListItem conversion matches the same rule.
        let anime_row = ListItem {
            id: 10,
            genre_ids: vec![16, 10759],
            original_language: Some(" ja ".into()),
            ..ListItem::default()
        };
        assert!(list_item_is_likely_anime(&anime_row));
        assert!(!list_item_is_likely_anime(&ListItem {
            original_language: Some("en".into()),
            ..anime_row.clone()
        }));
        assert!(!list_item_is_likely_anime(&ListItem {
            genre_ids: vec![18],
            ..anime_row.clone()
        }));
        assert!(!list_item_is_likely_anime(&ListItem {
            original_language: None,
            ..anime_row
        }));
        // Partial TvDetails inherits positive list-row fact when details omit language/genres.
        let partial: TvDetails = serde_json::from_str(
            r#"{"id":7,"name":"Partial","external_ids":{"imdb_id":"tt9100007"}}"#,
        )
        .unwrap();
        let mut s = show_summary(&partial).unwrap();
        assert!(!s.likely_anime);
        preserve_list_anime(&partial, true, &mut s);
        assert!(s.likely_anime);
        // Complete non-anime TvDetails is not overridden.
        let complete_en: TvDetails = serde_json::from_str(
            r#"{"id":8,"name":"English","original_language":"en","genres":[{"id":16,"name":"Animation"}],"external_ids":{"imdb_id":"tt9100008"}}"#,
        )
        .unwrap();
        let mut s_en = show_summary(&complete_en).unwrap();
        preserve_list_anime(&complete_en, true, &mut s_en);
        assert!(!s_en.likely_anime);
    }
}
