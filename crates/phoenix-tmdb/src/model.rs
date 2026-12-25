//! TMDB v3 response models (only the fields Phoenix reads; unknown fields are
//! ignored, missing ones default).

use serde::Deserialize;

/// Movie or TV.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// `/movie`.
    Movie,
    /// `/tv`.
    Tv,
}

impl Kind {
    /// The path segment (`movie` / `tv`).
    #[must_use]
    pub fn path(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Tv => "tv",
        }
    }
}

/// One page of a list, discover or search answer.
#[derive(Debug, Clone, Deserialize)]
pub struct Page<T> {
    /// 1-based page.
    #[serde(default)]
    pub page: u32,
    /// Rows. Always there, also when empty; an error report has none.
    pub results: Vec<T>,
    /// Number of pages TMDB has (it serves at most 500).
    #[serde(default)]
    pub total_pages: u32,
    /// Number of rows TMDB has in all.
    #[serde(default)]
    pub total_results: u32,
}

/// A movie, show or (in multi search) person row.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ListItem {
    /// TMDB id.
    pub id: u64,
    /// `movie`, `tv` or `person` (multi search, trending all, credits).
    #[serde(default)]
    pub media_type: Option<String>,
    /// Movie title.
    #[serde(default)]
    pub title: Option<String>,
    /// Show name.
    #[serde(default)]
    pub name: Option<String>,
    /// Language code it was made in.
    #[serde(default)]
    pub original_language: Option<String>,
    /// `YYYY-MM-DD` (movies).
    #[serde(default)]
    pub release_date: Option<String>,
    /// `YYYY-MM-DD` (shows).
    #[serde(default)]
    pub first_air_date: Option<String>,
    /// TMDB genre ids.
    #[serde(default)]
    pub genre_ids: Vec<u32>,
    /// Poster path (`/abc.jpg`).
    #[serde(default)]
    pub poster_path: Option<String>,
    /// Backdrop path.
    #[serde(default)]
    pub backdrop_path: Option<String>,
    /// TMDB user score, 0–10.
    #[serde(default)]
    pub vote_average: Option<f32>,
    /// Number of votes.
    #[serde(default)]
    pub vote_count: Option<u32>,
    /// TMDB popularity.
    #[serde(default)]
    pub popularity: Option<f64>,
    /// Plot.
    #[serde(default)]
    pub overview: Option<String>,
    /// Crew job (person credits).
    #[serde(default)]
    pub job: Option<String>,
    /// Adult flag (`true` is always filtered out).
    #[serde(default)]
    pub adult: Option<bool>,
    /// Billing order (person cast credits).
    #[serde(default)]
    pub order: Option<u32>,
}

impl ListItem {
    /// Title or name.
    #[must_use]
    pub fn display_title(&self) -> &str {
        self.title
            .as_deref()
            .or(self.name.as_deref())
            .unwrap_or_default()
    }

    /// The row's kind: its `media_type`, else `fallback`.
    #[must_use]
    pub fn kind_or(&self, fallback: Kind) -> Option<Kind> {
        match self.media_type.as_deref() {
            Some("movie") => Some(Kind::Movie),
            Some("tv") => Some(Kind::Tv),
            Some(_) => None,
            None => Some(fallback),
        }
    }
}

/// An id with a name (genres, companies, networks, collections, people).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct NamedId {
    /// TMDB id.
    #[serde(default)]
    pub id: u64,
    /// Name.
    #[serde(default)]
    pub name: String,
}

/// A keyword.
pub type Keyword = NamedId;

/// A production country.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Country {
    /// ISO 3166-1 code.
    #[serde(default)]
    pub iso_3166_1: String,
    /// English name.
    #[serde(default)]
    pub name: String,
}

/// External ids.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ExternalIds {
    /// IMDb id (`tt…`), when TMDB knows it.
    #[serde(default)]
    pub imdb_id: Option<String>,
}

/// Movie keywords (`keywords.keywords`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MovieKeywords {
    /// Keywords.
    #[serde(default)]
    pub keywords: Vec<Keyword>,
}

/// Show keywords (`keywords.results`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct TvKeywords {
    /// Keywords.
    #[serde(default)]
    pub results: Vec<Keyword>,
}

/// A cast member.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CastMember {
    /// Person id.
    #[serde(default)]
    pub id: u64,
    /// Name.
    #[serde(default)]
    pub name: String,
    /// Billing order (lower = bigger part).
    #[serde(default)]
    pub order: Option<u32>,
}

/// One job of a crew member in `aggregate_credits`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CrewJob {
    /// Job ("Director", "Writer", …).
    #[serde(default)]
    pub job: String,
}

/// A crew member.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CrewMember {
    /// Person id.
    #[serde(default)]
    pub id: u64,
    /// Name.
    #[serde(default)]
    pub name: String,
    /// Job (`credits`).
    #[serde(default)]
    pub job: Option<String>,
    /// Jobs (`aggregate_credits`).
    #[serde(default)]
    pub jobs: Vec<CrewJob>,
}

impl CrewMember {
    /// Whether this person did `job` (either credits shape).
    #[must_use]
    pub fn did(&self, job: &str) -> bool {
        self.job.as_deref() == Some(job) || self.jobs.iter().any(|j| j.job == job)
    }
}

/// Cast and crew.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Credits {
    /// Cast, billing order.
    #[serde(default)]
    pub cast: Vec<CastMember>,
    /// Crew.
    #[serde(default)]
    pub crew: Vec<CrewMember>,
}

/// A video (trailer, teaser, …).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Video {
    /// Site ("YouTube").
    #[serde(default)]
    pub site: String,
    /// Site key (YouTube video id).
    #[serde(default)]
    pub key: String,
    /// "Trailer", "Teaser", …
    #[serde(default, rename = "type")]
    pub kind: String,
    /// Official upload.
    #[serde(default)]
    pub official: bool,
    /// Language of the video.
    #[serde(default)]
    pub iso_639_1: Option<String>,
}

/// `videos`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Videos {
    /// Videos.
    #[serde(default)]
    pub results: Vec<Video>,
}

impl Videos {
    /// The best YouTube trailer: official English trailers first, then any
    /// trailer, then a teaser.
    #[must_use]
    pub fn youtube_trailer(&self) -> Option<String> {
        let yt = self
            .results
            .iter()
            .filter(|v| v.site == "YouTube" && !v.key.is_empty());
        let score = |v: &Video| {
            let mut s = 0;
            if v.kind == "Trailer" {
                s += 4;
            } else if v.kind == "Teaser" {
                s += 1;
            } else {
                return -1;
            }
            if v.official {
                s += 2;
            }
            if v.iso_639_1.as_deref().is_none_or(|l| l == "en") {
                s += 1;
            }
            s
        };
        yt.filter(|v| score(v) >= 0)
            .max_by_key(|v| score(v))
            .map(|v| format!("https://www.youtube.com/watch?v={}", v.key))
    }
}

/// One release of a movie in one country.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Release {
    /// Certification ("PG-13"), may be empty.
    #[serde(default)]
    pub certification: String,
    /// Release type (1 premiere, 2 limited, 3 theatrical, 4 digital, 5 physical, 6 TV).
    #[serde(default, rename = "type")]
    pub kind: u8,
    /// ISO date-time.
    #[serde(default)]
    pub release_date: String,
}

/// Releases in one country.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CountryReleases {
    /// Country.
    #[serde(default)]
    pub iso_3166_1: String,
    /// Releases.
    #[serde(default)]
    pub release_dates: Vec<Release>,
}

/// `release_dates`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ReleaseDates {
    /// Per country.
    #[serde(default)]
    pub results: Vec<CountryReleases>,
}

impl ReleaseDates {
    /// The US certification, if any.
    #[must_use]
    pub fn us_certification(&self) -> Option<String> {
        self.results
            .iter()
            .find(|c| c.iso_3166_1 == "US")?
            .release_dates
            .iter()
            .map(|r| r.certification.trim())
            .find(|c| !c.is_empty())
            .map(str::to_owned)
    }
}

/// One rating of a show in one country.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ContentRating {
    /// Country.
    #[serde(default)]
    pub iso_3166_1: String,
    /// Rating ("TV-MA").
    #[serde(default)]
    pub rating: String,
}

/// `content_ratings`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ContentRatings {
    /// Per country.
    #[serde(default)]
    pub results: Vec<ContentRating>,
}

impl ContentRatings {
    /// The US rating, if any.
    #[must_use]
    pub fn us_rating(&self) -> Option<String> {
        self.results
            .iter()
            .find(|c| c.iso_3166_1 == "US")
            .map(|c| c.rating.trim().to_owned())
            .filter(|r| !r.is_empty())
    }
}

/// `/movie/{id}` with `external_ids,keywords,credits,release_dates,videos` appended.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MovieDetails {
    /// TMDB id.
    pub id: u64,
    /// IMDb id (top level on movies).
    #[serde(default)]
    pub imdb_id: Option<String>,
    /// Title.
    #[serde(default)]
    pub title: String,
    /// Language code it was made in.
    #[serde(default)]
    pub original_language: Option<String>,
    /// Slogan ("Your mind is the scene of the crime.").
    #[serde(default)]
    pub tagline: Option<String>,
    /// Plot.
    #[serde(default)]
    pub overview: Option<String>,
    /// `YYYY-MM-DD`.
    #[serde(default)]
    pub release_date: Option<String>,
    /// Minutes.
    #[serde(default)]
    pub runtime: Option<u32>,
    /// Genres.
    #[serde(default)]
    pub genres: Vec<NamedId>,
    /// User score.
    #[serde(default)]
    pub vote_average: Option<f32>,
    /// Votes.
    #[serde(default)]
    pub vote_count: Option<u32>,
    /// Popularity.
    #[serde(default)]
    pub popularity: Option<f64>,
    /// Poster.
    #[serde(default)]
    pub poster_path: Option<String>,
    /// Backdrop.
    #[serde(default)]
    pub backdrop_path: Option<String>,
    /// Collection (franchise).
    #[serde(default)]
    pub belongs_to_collection: Option<NamedId>,
    /// Studios.
    #[serde(default)]
    pub production_companies: Vec<NamedId>,
    /// Countries.
    #[serde(default)]
    pub production_countries: Vec<Country>,
    /// "Released", "Post Production", …
    #[serde(default)]
    pub status: Option<String>,
    /// Appended external ids.
    #[serde(default)]
    pub external_ids: Option<ExternalIds>,
    /// Appended keywords.
    #[serde(default)]
    pub keywords: Option<MovieKeywords>,
    /// Appended credits.
    #[serde(default)]
    pub credits: Option<Credits>,
    /// Appended release dates.
    #[serde(default)]
    pub release_dates: Option<ReleaseDates>,
    /// Appended videos.
    #[serde(default)]
    pub videos: Option<Videos>,
}

impl MovieDetails {
    /// The IMDb id from the top level or `external_ids`.
    #[must_use]
    pub fn imdb(&self) -> Option<&str> {
        self.imdb_id
            .as_deref()
            .or_else(|| self.external_ids.as_ref()?.imdb_id.as_deref())
            .map(str::trim)
            .filter(|s| s.starts_with("tt"))
    }

    /// Keywords (empty when not appended).
    #[must_use]
    pub fn keyword_list(&self) -> &[Keyword] {
        self.keywords.as_ref().map_or(&[], |k| &k.keywords)
    }
}

/// A season as listed in `/tv/{id}` (`seasons`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SeasonSummary {
    /// Season number (0 = specials).
    #[serde(default)]
    pub season_number: u32,
    /// Episodes in it.
    #[serde(default)]
    pub episode_count: u32,
}

/// An episode.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct EpisodeItem {
    /// Episode number.
    #[serde(default)]
    pub episode_number: u32,
    /// Season number.
    #[serde(default)]
    pub season_number: u32,
    /// Title.
    #[serde(default)]
    pub name: String,
    /// Plot.
    #[serde(default)]
    pub overview: Option<String>,
    /// `YYYY-MM-DD`.
    #[serde(default)]
    pub air_date: Option<String>,
    /// Still image.
    #[serde(default)]
    pub still_path: Option<String>,
}

/// `/tv/{id}/season/{n}` (or an appended `season/N`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Season {
    /// Season number.
    #[serde(default)]
    pub season_number: u32,
    /// Episodes.
    #[serde(default)]
    pub episodes: Vec<EpisodeItem>,
}

/// `/tv/{id}` with `external_ids,keywords,credits,content_ratings,videos`
/// appended, and `season/N` objects from [`crate::urls::tv_seasons`].
#[derive(Debug, Clone, Default, Deserialize)]
pub struct TvDetails {
    /// TMDB id.
    pub id: u64,
    /// Name.
    #[serde(default)]
    pub name: String,
    /// Language code it was made in.
    #[serde(default)]
    pub original_language: Option<String>,
    /// Slogan ("Your mind is the scene of the crime.").
    #[serde(default)]
    pub tagline: Option<String>,
    /// Plot.
    #[serde(default)]
    pub overview: Option<String>,
    /// `YYYY-MM-DD`.
    #[serde(default)]
    pub first_air_date: Option<String>,
    /// Genres.
    #[serde(default)]
    pub genres: Vec<NamedId>,
    /// User score.
    #[serde(default)]
    pub vote_average: Option<f32>,
    /// Votes.
    #[serde(default)]
    pub vote_count: Option<u32>,
    /// Popularity.
    #[serde(default)]
    pub popularity: Option<f64>,
    /// Poster.
    #[serde(default)]
    pub poster_path: Option<String>,
    /// Backdrop.
    #[serde(default)]
    pub backdrop_path: Option<String>,
    /// Creators.
    #[serde(default)]
    pub created_by: Vec<NamedId>,
    /// Networks.
    #[serde(default)]
    pub networks: Vec<NamedId>,
    /// Studios.
    #[serde(default)]
    pub production_companies: Vec<NamedId>,
    /// Origin country codes.
    #[serde(default)]
    pub origin_country: Vec<String>,
    /// Production countries.
    #[serde(default)]
    pub production_countries: Vec<Country>,
    /// "Returning Series", "Ended", …
    #[serde(default)]
    pub status: Option<String>,
    /// Episode runtimes (minutes).
    #[serde(default)]
    pub episode_run_time: Vec<u32>,
    /// Seasons (summaries).
    #[serde(default)]
    pub seasons: Vec<SeasonSummary>,
    /// Number of seasons.
    #[serde(default)]
    pub number_of_seasons: Option<u32>,
    /// Appended external ids.
    #[serde(default)]
    pub external_ids: Option<ExternalIds>,
    /// Appended keywords.
    #[serde(default)]
    pub keywords: Option<TvKeywords>,
    /// Appended credits (the current season's cast).
    #[serde(default)]
    pub credits: Option<Credits>,
    /// Appended content ratings.
    #[serde(default)]
    pub content_ratings: Option<ContentRatings>,
    /// Appended videos.
    #[serde(default)]
    pub videos: Option<Videos>,
    /// Appended `season/N` objects (filled by [`crate::parse_tv`]).
    #[serde(skip)]
    pub season_details: Vec<Season>,
}

impl TvDetails {
    /// The IMDb id from `external_ids`.
    #[must_use]
    pub fn imdb(&self) -> Option<&str> {
        self.external_ids
            .as_ref()?
            .imdb_id
            .as_deref()
            .map(str::trim)
            .filter(|s| s.starts_with("tt"))
    }

    /// Keywords (empty when not appended).
    #[must_use]
    pub fn keyword_list(&self) -> &[Keyword] {
        self.keywords.as_ref().map_or(&[], |k| &k.results)
    }

    /// Season numbers TMDB lists, specials included.
    #[must_use]
    pub fn season_numbers(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.seasons.iter().map(|s| s.season_number).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// `/find/{imdb}?external_source=imdb_id`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FindResult {
    /// Movies. Always there, also when empty; an error report has none.
    pub movie_results: Vec<ListItem>,
    /// Shows.
    pub tv_results: Vec<ListItem>,
}

/// A person search row.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PersonHit {
    /// Person id.
    pub id: u64,
    /// Name.
    #[serde(default)]
    pub name: String,
    /// "Acting", "Directing", …
    #[serde(default)]
    pub known_for_department: Option<String>,
    /// Popularity.
    #[serde(default)]
    pub popularity: Option<f64>,
}

/// `/person/{id}/combined_credits`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PersonCredits {
    /// Acting credits. Always there, also when empty; an error report has none.
    pub cast: Vec<ListItem>,
    /// Crew credits.
    pub crew: Vec<ListItem>,
}

/// `/collection/{id}`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Collection {
    /// Id.
    #[serde(default)]
    pub id: u64,
    /// Name.
    #[serde(default)]
    pub name: String,
    /// Movies in it. Always there, also when empty; an error report has none.
    pub parts: Vec<ListItem>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommendations_page_parses_adult_and_media_type() {
        let json = r#"{
            "page": 1,
            "total_pages": 2,
            "total_results": 3,
            "results": [
                {"id": 10, "media_type": "movie", "title": "Sintel", "adult": false, "genre_ids": [16, 14], "vote_count": 420},
                {"id": 11, "media_type": "movie", "title": "Adult Sample", "adult": true, "genre_ids": [18]},
                {"id": 12, "media_type": "tv", "name": "Other Kind", "genre_ids": [18], "unknown_extra": 99}
            ]
        }"#;
        let Ok(page) = serde_json::from_str::<Page<ListItem>>(json) else {
            panic!("valid recommendations page");
        };
        assert_eq!(page.page, 1);
        assert_eq!(page.results.len(), 3);
        assert_eq!(page.results[0].adult, Some(false));
        assert_eq!(page.results[0].kind_or(Kind::Movie), Some(Kind::Movie));
        assert_eq!(page.results[1].adult, Some(true));
        assert_eq!(page.results[2].adult, None);
        assert_eq!(page.results[2].kind_or(Kind::Movie), Some(Kind::Tv));
    }
}
