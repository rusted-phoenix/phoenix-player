//! TMDB answers → Phoenix types (`Movie`, `Show`, `TitleProfile`, …).

use super::Details;
use super::keywords::relevance;
use crate::cinemeta::parse_iso_unix;
use crate::plot::Plot;
use crate::{ProfiledTitle, Title, TitleProfile, themes};
use phoenix_core::{Episode, Images, Movie, Show, ShowSummary};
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

/// A movie for the details screen and lists.
pub(crate) fn movie(d: &MovieDetails) -> Option<Movie> {
    let imdb_id = d.imdb()?.to_owned();
    Some(Movie {
        imdb_id,
        tmdb_id: Some(d.id),
        title: d.title.clone(),
        year: year(d.release_date.as_deref()),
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
}
