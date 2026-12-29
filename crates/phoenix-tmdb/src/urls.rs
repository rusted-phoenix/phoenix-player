//! Request URLs. Every URL is the full address; none carries the token.

use crate::{API_BASE, Kind};

/// Most `append_to_response` items TMDB accepts in one request.
pub const MAX_APPEND: usize = 20;

/// Language of titles and plots (Phoenix shows English metadata, as before).
const LANGUAGE: &str = "en-US";

fn build(path: &str, params: &[(&str, String)]) -> String {
    let mut url = format!("{API_BASE}{path}");
    let mut first = true;
    for (k, v) in params {
        url.push(if first { '?' } else { '&' });
        first = false;
        url.push_str(k);
        url.push('=');
        url.extend(url::form_urlencoded::byte_serialize(v.as_bytes()));
    }
    url
}

fn joined<T: ToString>(ids: &[T], sep: &str) -> String {
    ids.iter().map(T::to_string).collect::<Vec<_>>().join(sep)
}

/// `/authentication`: checks the token.
#[must_use]
pub fn authentication() -> String {
    build("/authentication", &[])
}

/// `/trending/{kind}/week`: what people watch right now, steadier than a day.
#[must_use]
pub fn trending(kind: Kind, page: u32) -> String {
    build(
        &format!("/trending/{}/week", kind.path()),
        &[
            ("language", LANGUAGE.into()),
            ("page", page.max(1).to_string()),
        ],
    )
}

/// `/discover/{kind}` filters. Dates are `YYYY-MM-DD`; for shows the date
/// bounds apply to the first air date.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Discover {
    /// 1-based page.
    pub page: u32,
    /// These genres: any of them (`|`), or all when [`Self::all_genres`].
    pub genres: Vec<u32>,
    /// Every genre in [`Self::genres`] must match (`,`).
    pub all_genres: bool,
    /// `popularity.desc`, `vote_average.desc`, `primary_release_date.desc`, …
    pub sort: &'static str,
    /// Released on or after.
    pub date_gte: Option<String>,
    /// Released on or before.
    pub date_lte: Option<String>,
    /// Release year (movies: primary release year; shows: first air year).
    pub year: Option<u16>,
    /// Minimum number of votes.
    pub vote_count_gte: Option<u32>,
    /// Maximum number of votes.
    pub vote_count_lte: Option<u32>,
    /// Minimum TMDB score in tenths (75 = 7.5).
    pub vote_average_gte_tenths: Option<u8>,
    /// None of these genres.
    pub without_genres: Vec<u32>,
    /// Made by any of these companies (`|`).
    pub with_companies: Vec<u64>,
    /// Aired on any of these networks (`|`; shows only).
    pub with_networks: Vec<u64>,
    /// With any of these actors (`|`; movies only).
    pub with_cast: Vec<u64>,
    /// With any of these crew members (`|`; movies only).
    pub with_crew: Vec<u64>,
    /// With any of these people (`|`; movies only).
    pub with_people: Vec<u64>,
    /// With any of these keywords (`|`).
    pub with_keywords: Vec<u64>,
    /// Release types, `|`-joined (movies, e.g. `"2|3"` = limited or theatrical).
    pub release_types: Option<&'static str>,
    /// Minimum runtime in minutes (movies only; leaves out shorts).
    pub runtime_gte: Option<u32>,
}

/// `/discover/{kind}`.
#[must_use]
pub fn discover(kind: Kind, d: &Discover) -> String {
    let mut p: Vec<(&str, String)> = vec![
        ("include_adult", "false".into()),
        ("language", LANGUAGE.into()),
        ("page", d.page.max(1).to_string()),
        (
            "sort_by",
            if d.sort.is_empty() {
                "popularity.desc".into()
            } else {
                d.sort.into()
            },
        ),
    ];
    let (gte, lte, year) = match kind {
        Kind::Movie => (
            "primary_release_date.gte",
            "primary_release_date.lte",
            "primary_release_year",
        ),
        Kind::Tv => (
            "first_air_date.gte",
            "first_air_date.lte",
            "first_air_date_year",
        ),
    };
    if let Some(v) = &d.date_gte {
        p.push((gte, v.clone()));
    }
    if let Some(v) = &d.date_lte {
        p.push((lte, v.clone()));
    }
    if let Some(y) = d.year {
        p.push((year, y.to_string()));
    }
    if let Some(n) = d.vote_count_gte {
        p.push(("vote_count.gte", n.to_string()));
    }
    if let Some(n) = d.vote_count_lte {
        p.push(("vote_count.lte", n.to_string()));
    }
    if let Some(v) = d.vote_average_gte_tenths {
        p.push(("vote_average.gte", format!("{}.{}", v / 10, v % 10)));
    }
    if !d.without_genres.is_empty() {
        p.push(("without_genres", joined(&d.without_genres, ",")));
    }
    if !d.with_companies.is_empty() {
        p.push(("with_companies", joined(&d.with_companies, "|")));
    }
    if kind == Kind::Tv && !d.with_networks.is_empty() {
        p.push(("with_networks", joined(&d.with_networks, "|")));
    }
    if !d.genres.is_empty() {
        let sep = if d.all_genres { "," } else { "|" };
        p.push(("with_genres", joined(&d.genres, sep)));
    }
    if kind == Kind::Movie {
        if !d.with_cast.is_empty() {
            p.push(("with_cast", joined(&d.with_cast, "|")));
        }
        if !d.with_crew.is_empty() {
            p.push(("with_crew", joined(&d.with_crew, "|")));
        }
        if !d.with_people.is_empty() {
            p.push(("with_people", joined(&d.with_people, "|")));
        }
        if let Some(t) = d.release_types {
            p.push(("with_release_type", t.into()));
        }
        if let Some(n) = d.runtime_gte {
            p.push(("with_runtime.gte", n.to_string()));
        }
    }
    if !d.with_keywords.is_empty() {
        p.push(("with_keywords", joined(&d.with_keywords, "|")));
    }
    build(&format!("/discover/{}", kind.path()), &p)
}

/// `/search/{kind}`.
#[must_use]
pub fn search(kind: Kind, query: &str, page: u32) -> String {
    build(
        &format!("/search/{}", kind.path()),
        &[
            ("query", query.trim().into()),
            ("include_adult", "false".into()),
            ("language", LANGUAGE.into()),
            ("page", page.max(1).to_string()),
        ],
    )
}

/// `/search/person`.
#[must_use]
pub fn search_person(query: &str) -> String {
    build(
        "/search/person",
        &[
            ("query", query.trim().into()),
            ("include_adult", "false".into()),
            ("language", LANGUAGE.into()),
        ],
    )
}

/// `/person/{id}/combined_credits`.
#[must_use]
pub fn person_credits(person_id: u64) -> String {
    build(
        &format!("/person/{person_id}/combined_credits"),
        &[("language", LANGUAGE.into())],
    )
}

/// `/{kind}/{id}/recommendations`: TMDB's recommendation list for one title
/// (never `/similar`, which is broad genre/keyword noise).
#[must_use]
pub fn recommendations(kind: Kind, id: u64, page: u32) -> String {
    build(
        &format!("/{}/{id}/recommendations", kind.path()),
        &[
            ("language", LANGUAGE.into()),
            ("page", page.max(1).to_string()),
        ],
    )
}

/// `/movie/{id}` with everything Phoenix shows appended.
#[must_use]
pub fn movie_details(id: u64) -> String {
    build(
        &format!("/movie/{id}"),
        &[
            ("language", LANGUAGE.into()),
            (
                "append_to_response",
                "external_ids,keywords,credits,release_dates,videos".into(),
            ),
        ],
    )
}

/// `/tv/{id}` with the show's extras appended (no seasons; see [`tv_seasons`]).
#[must_use]
pub fn tv_details(id: u64) -> String {
    build(
        &format!("/tv/{id}"),
        &[
            ("language", LANGUAGE.into()),
            (
                "append_to_response",
                "external_ids,keywords,credits,content_ratings,videos".into(),
            ),
        ],
    )
}

/// `/tv/{id}` requests that append only `season/N`, [`MAX_APPEND`] seasons
/// at a time, covering every season in `seasons`.
#[must_use]
pub fn tv_seasons(id: u64, seasons: &[u32]) -> Vec<String> {
    seasons
        .chunks(MAX_APPEND)
        .map(|chunk| {
            let append = chunk
                .iter()
                .map(|n| format!("season/{n}"))
                .collect::<Vec<_>>()
                .join(",");
            build(
                &format!("/tv/{id}"),
                &[
                    ("language", LANGUAGE.into()),
                    ("append_to_response", append),
                ],
            )
        })
        .collect()
}

/// `/{kind}/{id}/external_ids`: only the IMDb id, without the details.
#[must_use]
pub fn external_ids(kind: Kind, id: u64) -> String {
    build(&format!("/{}/{id}/external_ids", kind.path()), &[])
}

/// `/find/{imdb}` by IMDb id.
#[must_use]
pub fn find_imdb(imdb_id: &str) -> String {
    let id: String = url::form_urlencoded::byte_serialize(imdb_id.trim().as_bytes()).collect();
    build(
        &format!("/find/{id}"),
        &[
            ("external_source", "imdb_id".into()),
            ("language", LANGUAGE.into()),
        ],
    )
}

/// `/collection/{id}`.
#[must_use]
pub fn collection(id: u64) -> String {
    build(
        &format!("/collection/{id}"),
        &[("language", LANGUAGE.into())],
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn season_chunks_of_twenty() {
        let seasons: Vec<u32> = (0..=35).collect();
        assert!(!tv_details(1396).contains("season"));
        let urls = tv_seasons(1396, &seasons);
        // 36 seasons (specials included): 20 + 16.
        assert_eq!(urls.len(), 2);
        assert!(urls[0].contains("season%2F0%2C") && urls[1].ends_with("season%2F35"));
        for u in &urls {
            let n = u
                .split("append_to_response=")
                .nth(1)
                .unwrap()
                .split("%2C")
                .count();
            assert!(n <= MAX_APPEND);
        }
    }

    #[test]
    fn discover_builds_home_row_filters() {
        let gems = discover(
            Kind::Movie,
            &Discover {
                vote_count_gte: Some(100),
                vote_count_lte: Some(1500),
                vote_average_gte_tenths: Some(75),
                without_genres: vec![99, 10402],
                with_companies: vec![41077],
                with_networks: vec![49],
                ..Discover::default()
            },
        );
        for part in [
            "vote_count.gte=100",
            "vote_count.lte=1500",
            "vote_average.gte=7.5",
            "without_genres=99%2C10402",
            "with_companies=41077",
        ] {
            assert!(gems.contains(part), "{part} in {gems}");
        }
        assert!(!gems.contains("with_networks"), "networks are for shows");
        let tv = discover(
            Kind::Tv,
            &Discover {
                with_networks: vec![49, 213],
                ..Discover::default()
            },
        );
        assert!(tv.contains("with_networks=49%7C213"), "{tv}");
    }

    #[test]
    fn discover_builds_movie_and_tv_filters() {
        let d = Discover {
            page: 2,
            genres: vec![28, 12],
            sort: "vote_average.desc",
            vote_count_gte: Some(5000),
            with_cast: vec![1],
            with_keywords: vec![9715, 4565],
            release_types: Some("2|3"),
            date_lte: Some("2026-12-19".into()),
            ..Discover::default()
        };
        let m = discover(Kind::Movie, &d);
        assert!(m.starts_with("https://api.themoviedb.org/3/discover/movie?include_adult=false"));
        for part in [
            "page=2",
            "sort_by=vote_average.desc",
            "vote_count.gte=5000",
            "with_genres=28%7C12",
            "with_cast=1",
            "with_keywords=9715%7C4565",
            "with_release_type=2%7C3",
            "primary_release_date.lte=2026-12-19",
        ] {
            assert!(m.contains(part), "{part} missing in {m}");
        }
        let t = discover(Kind::Tv, &d);
        assert!(t.contains("first_air_date.lte=2026-12-19"));
        assert!(!t.contains("with_cast") && !t.contains("with_release_type"));
    }

    #[test]
    fn urls_never_contain_a_key() {
        let all = [
            authentication(),
            trending(Kind::Movie, 1),
            discover(Kind::Tv, &Discover::default()),
            search(Kind::Movie, "sintel", 1),
            search_person("Christopher Nolan"),
            person_credits(525),
            movie_details(45745),
            tv_details(1396),
            find_imdb("tt1727587"),
            collection(10),
            recommendations(Kind::Movie, 45745, 1),
            recommendations(Kind::Tv, 1396, 1),
        ];
        for u in all {
            assert!(u.starts_with(API_BASE), "{u}");
            assert!(!u.contains("api_key") && !u.contains("Bearer"), "{u}");
        }
        assert_eq!(
            recommendations(Kind::Movie, 42, 1),
            "https://api.themoviedb.org/3/movie/42/recommendations?language=en-US&page=1"
        );
        assert_eq!(
            recommendations(Kind::Tv, 99, 0),
            "https://api.themoviedb.org/3/tv/99/recommendations?language=en-US&page=1"
        );
        assert!(search(Kind::Movie, "a b&c", 1).contains("query=a+b%26c"));
    }
}
