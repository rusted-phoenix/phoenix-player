//! Catalog calls for the UI.

use super::app::{run, state};
use super::types::{
    GenreItem, MovieCollectionItem, MovieItem, MoviePage, ShowDetail, ShowItem, ShowPage, SortBy,
    SourceItem, SourceResultsItem, StudioItem,
};
use anyhow::Result;
use phoenix_catalog::{CatalogError, ListQuery, Section};
use phoenix_core::ContentKind;
use phoenix_store::{AppStore, MediaKind, StoredMedia, WatchProgress};
use std::collections::HashSet;

/// Where titles, posters and ratings come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetadataSource {
    /// TMDB.
    Tmdb,
    /// The default Stremio catalog (Cinemeta).
    Cinemeta,
    /// A catalog addon chosen in Sources & Addons.
    CustomCatalog,
}

/// The active metadata source and when it last changed.
#[derive(Debug, Clone)]
pub struct MetadataProviderInfo {
    /// Active source.
    pub source: MetadataSource,
    /// Changes whenever the source changes (reload catalog lists then).
    pub generation: u64,
    /// TMDB rejected the built-in token in this run.
    pub tmdb_rejected: bool,
}

fn provider_info(catalog: &phoenix_catalog::CatalogClient) -> MetadataProviderInfo {
    MetadataProviderInfo {
        source: match catalog.provider() {
            phoenix_catalog::MetadataProvider::Tmdb => MetadataSource::Tmdb,
            phoenix_catalog::MetadataProvider::Cinemeta => MetadataSource::Cinemeta,
            phoenix_catalog::MetadataProvider::CustomCatalog => MetadataSource::CustomCatalog,
        },
        generation: catalog.generation(),
        tmdb_rejected: catalog.tmdb_rejected(),
    }
}

/// The active metadata source.
#[flutter_rust_bridge::frb(sync)]
pub fn metadata_provider() -> Result<MetadataProviderInfo> {
    Ok(provider_info(&state()?.catalog))
}

/// Resolves once the metadata source differs from `known_generation`
/// (at once if it already does).
pub async fn wait_metadata_provider_change(known_generation: u64) -> Result<MetadataProviderInfo> {
    let catalog = state()?.catalog.clone();
    run(async move {
        while catalog.generation() == known_generation {
            tokio::time::sleep(std::time::Duration::from_millis(750)).await;
        }
        Ok(provider_info(&catalog))
    })
    .await
}

/// What TMDB said about a token the user entered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TmdbTokenCheck {
    /// Accepted and saved.
    Accepted,
    /// Rejected; nothing saved.
    Rejected,
    /// TMDB could not be reached; saved anyway, checked again when used.
    Unchecked,
}

/// Whether this build has a TMDB token built in (the default source).
#[flutter_rust_bridge::frb(sync)]
pub fn tmdb_built_in() -> bool {
    !super::app::TMDB_TOKEN.trim().is_empty()
}

/// Whether the user saved their own TMDB token.
#[flutter_rust_bridge::frb(sync)]
pub fn has_tmdb_own_token() -> Result<bool> {
    let st = state()?;
    Ok(st
        .secrets
        .get(super::app::TMDB_OWN_TOKEN_KEY)?
        .is_some_and(|t| !t.trim().is_empty()))
}

/// Checks the user's own TMDB API Read Access Token with TMDB and saves it in
/// the OS keychain unless TMDB rejects it. Used at once when "TMDB with your
/// token" is the chosen source. The token never leaves the keychain except as
/// the `Authorization` header of TMDB requests.
pub async fn save_tmdb_own_token(token: String) -> Result<TmdbTokenCheck> {
    let st = state()?;
    let token = token.trim().to_owned();
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        return Ok(TmdbTokenCheck::Rejected);
    }
    let catalog = st.catalog.clone();
    let probe = token.clone();
    let check = run(async move { Ok(catalog.check_tmdb_token(&probe).await) }).await?;
    let result = match check {
        Ok(true) => TmdbTokenCheck::Accepted,
        Ok(false) => return Ok(TmdbTokenCheck::Rejected),
        Err(_) => TmdbTokenCheck::Unchecked,
    };
    st.secrets.set(super::app::TMDB_OWN_TOKEN_KEY, &token)?;
    let source = st.store.load_settings().metadata_source;
    if source == phoenix_store::MetadataSource::TmdbOwnToken {
        super::app::apply_metadata_source(st, source);
    }
    Ok(result)
}

/// Deletes the user's own TMDB token. While "TMDB with your token" stays
/// chosen, metadata then comes from the Stremio catalog.
pub fn clear_tmdb_own_token() -> Result<()> {
    let st = state()?;
    st.secrets.delete(super::app::TMDB_OWN_TOKEN_KEY)?;
    let source = st.store.load_settings().metadata_source;
    if source == phoenix_store::MetadataSource::TmdbOwnToken {
        super::app::apply_metadata_source(st, source);
    }
    Ok(())
}

/// Checks and saves the user's TMDB token (phone setup page) and, unless TMDB
/// refuses it, uses it from now on, also when Cinemeta was chosen before.
pub(crate) async fn use_tmdb_own_token(token: String) -> Result<TmdbTokenCheck> {
    let check = save_tmdb_own_token(token).await?;
    if check != TmdbTokenCheck::Rejected {
        choose_metadata_source(phoenix_store::MetadataSource::TmdbOwnToken)?;
    }
    Ok(check)
}

/// Deletes the user's TMDB token (phone setup page); if it was in use, TMDB
/// goes on with the app's own token.
pub(crate) fn drop_tmdb_own_token() -> Result<()> {
    if state()?.store.load_settings().metadata_source == phoenix_store::MetadataSource::TmdbOwnToken
    {
        choose_metadata_source(phoenix_store::MetadataSource::Tmdb)?;
    }
    clear_tmdb_own_token()
}

fn choose_metadata_source(source: phoenix_store::MetadataSource) -> Result<()> {
    let st = state()?;
    let previous = st.store.load_settings();
    let mut settings = previous.clone();
    settings.metadata_source = source;
    st.store.save_settings(settings.clone())?;
    super::app::apply_sources_settings(st, &previous, &settings);
    Ok(())
}

fn query(
    page: u32,
    sort: SortBy,
    keywords: Option<String>,
    genre: Option<String>,
    year: Option<String>,
    studio: Option<String>,
) -> ListQuery {
    ListQuery {
        page,
        sort: sort.into(),
        keywords,
        genre,
        year,
        studio,
        ..ListQuery::default()
    }
}

/// One page of movies. Pass 1 first, then the returned `next_page`.
pub async fn list_movies(
    page: u32,
    sort: SortBy,
    keywords: Option<String>,
    genre: Option<String>,
    year: Option<String>,
    studio: Option<String>,
) -> Result<MoviePage> {
    let catalog = state()?.catalog.clone();
    let q = query(page, sort, keywords, genre, year, studio);
    run(async move {
        let movies = catalog.movies(&q).await?;
        Ok(MoviePage {
            items: movies.items.into_iter().map(MovieItem::from).collect(),
            next_page: movies.next_page,
        })
    })
    .await
}

/// One page of shows. Pass 1 first, then the returned `next_page`.
pub async fn list_shows(
    page: u32,
    sort: SortBy,
    keywords: Option<String>,
    genre: Option<String>,
    year: Option<String>,
    studio: Option<String>,
) -> Result<ShowPage> {
    let catalog = state()?.catalog.clone();
    let q = query(page, sort, keywords, genre, year, studio);
    run(async move {
        let shows = catalog.shows(&q).await?;
        Ok(ShowPage {
            items: shows.items.into_iter().map(ShowItem::from).collect(),
            next_page: shows.next_page,
        })
    })
    .await
}

/// A single movie with full metadata and torrents by IMDb id.
pub async fn movie_detail(imdb_id: String) -> Result<MovieItem> {
    let catalog = state()?.catalog.clone();
    run(async move { Ok(catalog.movie(&imdb_id).await?.into()) }).await
}

/// A show with all its episodes.
pub async fn show_detail(imdb_id: String) -> Result<ShowDetail> {
    let catalog = state()?.catalog.clone();
    run(async move { Ok(catalog.show(&imdb_id).await?.into()) }).await
}

/// How many "More Like This" titles the details screens show.
const SIMILAR_LIMIT: usize = 20;

/// IMDb ids "More Like This" leaves out: titles marked watched (movies, and
/// shows marked watched as a whole) and movies played to the end (>= 90 %).
/// Half-watched movies and partly watched shows stay.
fn watched_ids(watched: Vec<StoredMedia>, progress: Vec<WatchProgress>) -> HashSet<String> {
    let mut ids: HashSet<String> = watched.into_iter().map(|m| m.imdb_id).collect();
    ids.extend(
        progress
            .into_iter()
            .filter(|p| p.media.kind == MediaKind::Movie && p.season.is_none() && p.is_completed())
            .map(|p| p.media.imdb_id),
    );
    ids
}

/// The current watched set from the store.
fn current_watched_ids() -> Result<HashSet<String>> {
    let store = &state()?.store;
    let mut ids = watched_ids(store.list_watched(), store.list_all_progress());
    ids.extend(store.hidden_recommendations());
    Ok(ids)
}

/// "More Like This" movies for a movie, best match first (genres, themes,
/// director, cast, franchise, year, rating; see
/// `phoenix_catalog::CatalogClient::similar_movies`), without watched titles.
pub async fn similar_movies(imdb_id: String) -> Result<Vec<MovieItem>> {
    let st = state()?;
    let catalog = st.catalog.clone();
    let exclude = current_watched_ids()?;
    let settings = super::recommendations::engine_settings(
        &st.store.recommendation_preferences(),
        ContentKind::Movie,
    );
    let prefs = st.recommender.similar_preferences_with_settings(
        &super::discover::history()?,
        ContentKind::Movie,
        super::discover::now_unix(),
        &settings,
    );
    run(async move {
        let movies = catalog
            .similar_movies_for(&imdb_id, &exclude, SIMILAR_LIMIT, &prefs)
            .await;
        Ok(known(movies)?.into_iter().map(MovieItem::from).collect())
    })
    .await
}

/// A title the catalog doesn't know has no similar ones; that is an answer,
/// not a failure to try again.
fn known<T>(similar: Result<Vec<T>, CatalogError>) -> Result<Vec<T>, CatalogError> {
    match similar {
        Err(CatalogError::NotFound) => Ok(Vec::new()),
        other => other,
    }
}

/// "More Like This" shows for a show, best match first (genres, themes,
/// creators, cast, franchise, year, rating; see
/// `phoenix_catalog::CatalogClient::similar_shows`), without shows marked watched.
pub async fn similar_shows(imdb_id: String) -> Result<Vec<ShowItem>> {
    let st = state()?;
    let catalog = st.catalog.clone();
    let exclude = current_watched_ids()?;
    let settings = super::recommendations::engine_settings(
        &st.store.recommendation_preferences(),
        ContentKind::Show,
    );
    let prefs = st.recommender.similar_preferences_with_settings(
        &super::discover::history()?,
        ContentKind::Show,
        super::discover::now_unix(),
        &settings,
    );
    run(async move {
        let shows = catalog
            .similar_shows_for(&imdb_id, &exclude, SIMILAR_LIMIT, &prefs)
            .await;
        Ok(known(shows)?.into_iter().map(ShowItem::from).collect())
    })
    .await
}

/// Looks up, in the background, what the titles on screen are about, so
/// opening one shows "More Like This" without waiting (see
/// `phoenix_catalog::CatalogClient::prefetch_themes`). Returns at once.
pub async fn prefetch_themes(imdb_ids: Vec<String>, movies: bool) -> Result<()> {
    let catalog = state()?.catalog.clone();
    let kind = if movies {
        ContentKind::Movie
    } else {
        ContentKind::Show
    };
    run(async move {
        catalog.prefetch_themes(&imdb_ids, kind);
        Ok(())
    })
    .await
}

/// The year menu for movies (`movies == true`) or shows, newest first; pass
/// one as `year`. Cinemeta: the years of its Newest list (one at a time; empty
/// when the catalog has none). TMDB: the last ten years, then decades ("2010s").
pub async fn list_years(movies: bool) -> Result<Vec<String>> {
    let catalog = state()?.catalog.clone();
    let section = if movies {
        Section::Movies
    } else {
        Section::Shows
    };
    run(async move { Ok(catalog.years(section).await?) }).await
}

/// The collection a movie belongs to ("Dune": its films in release order,
/// the movie itself included), for its page. TMDB mode only: `None` in Legacy
/// mode, for a movie without one, or when TMDB fails.
pub async fn movie_collection(imdb_id: String) -> Result<Option<MovieCollectionItem>> {
    let catalog = state()?.catalog.clone();
    let found = run(async move { Ok(catalog.movie_collection(&imdb_id).await?) }).await?;
    Ok(found.map(|c| MovieCollectionItem {
        name: c.name,
        movies: c.movies.into_iter().map(MovieItem::from).collect(),
    }))
}

/// The Studio menu for movies (`movies == true`) or shows, in menu order; pass
/// a `key` as `studio`. Empty with Cinemeta (TMDB only).
pub fn list_studios(movies: bool) -> Result<Vec<StudioItem>> {
    let section = if movies {
        Section::Movies
    } else {
        Section::Shows
    };
    Ok(state()?
        .catalog
        .studios(section)
        .into_iter()
        .map(StudioItem::from)
        .collect())
}

/// Genres for movies (`movies == true`) or shows (`movies == false`), largest first.
pub async fn list_genres(movies: bool) -> Result<Vec<GenreItem>> {
    let catalog = state()?.catalog.clone();
    let section = if movies {
        Section::Movies
    } else {
        Section::Shows
    };
    run(async move {
        let genres = catalog.genres(section, "en").await?;
        Ok(genres.into_iter().map(GenreItem::from).collect())
    })
    .await
}

/// Fetches aggregated, deduplicated, peer-sorted torrent sources for a movie
/// from all user-configured providers in parallel.
pub async fn fetch_movie_sources(imdb_id: String) -> Result<SourceResultsItem> {
    let sources = state()?.sources.clone();
    run(async move {
        let list = sources.movie_sources(&imdb_id).await?;
        Ok(list.into())
    })
    .await
}

/// Fetches aggregated, deduplicated, peer-sorted torrent sources for a TV episode
/// from all user-configured providers in parallel.
pub async fn fetch_episode_sources(
    imdb_id: String,
    season: u32,
    episode: u32,
) -> Result<SourceResultsItem> {
    let sources = state()?.sources.clone();
    run(async move {
        let list = sources.episode_sources(&imdb_id, season, episode).await?;
        Ok(list.into())
    })
    .await
}

/// The source to play by default (see `phoenix_core::best_source`).
#[flutter_rust_bridge::frb(sync)]
pub fn pick_best_source(sources: Vec<SourceItem>, max_height: u32) -> Option<SourceItem> {
    let core: Vec<_> = sources.iter().map(SourceItem::to_core).collect();
    phoenix_core::best_source(&core, max_height).map(SourceItem::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(id: &str, kind: MediaKind) -> StoredMedia {
        StoredMedia {
            imdb_id: id.into(),
            kind,
            title: String::new(),
            year: None,
            num_seasons: 0,
            rating: None,
            poster: None,
            fanart: None,
            added_at: 0,
            release: phoenix_core::Release::default(),
        }
    }

    fn progress(id: &str, kind: MediaKind, season: Option<u32>, pos: u64) -> WatchProgress {
        WatchProgress {
            key: format!("{id}#abc"),
            media: media(id, kind),
            season,
            episode: season.map(|_| 1),
            info_hash: None,
            magnet: None,
            file_index: None,
            source_label: None,
            position_secs: pos,
            duration_secs: 100,
            updated_at: 0,
        }
    }

    #[test]
    fn watched_set_has_watched_titles_and_finished_movies_only() {
        let ids = watched_ids(
            vec![
                media("tt1", MediaKind::Movie),
                media("tt2", MediaKind::Show),
            ],
            vec![
                progress("tt3", MediaKind::Movie, None, 95),   // finished
                progress("tt4", MediaKind::Movie, None, 40),   // half-watched: stays
                progress("tt5", MediaKind::Show, Some(1), 99), // one episode: show stays
            ],
        );
        let mut ids: Vec<_> = ids.into_iter().collect();
        ids.sort();
        assert_eq!(ids, ["tt1", "tt2", "tt3"]);
    }
}
