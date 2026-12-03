//! Catalog calls for the UI.

use super::app::{run, state};
use super::types::{
    GenreItem, MovieItem, MoviePage, ShowDetail, ShowItem, ShowPage, SortBy, SourceItem,
};
use anyhow::Result;
use phoenix_catalog::{ListQuery, Section};

fn query(page: u32, sort: SortBy, keywords: Option<String>, genre: Option<String>) -> ListQuery {
    ListQuery {
        page,
        sort: sort.into(),
        keywords,
        genre,
        ..ListQuery::default()
    }
}

/// One page of movies. Pass 1 first, then the returned `next_page`.
pub async fn list_movies(
    page: u32,
    sort: SortBy,
    keywords: Option<String>,
    genre: Option<String>,
) -> Result<MoviePage> {
    let catalog = state()?.catalog.clone();
    let q = query(page, sort, keywords, genre);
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
) -> Result<ShowPage> {
    let catalog = state()?.catalog.clone();
    let q = query(page, sort, keywords, genre);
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

/// "More Like This" movies for a movie, best match first (genres, director,
/// cast, franchise, year, rating; see `phoenix_catalog::CatalogClient::similar_movies`).
pub async fn similar_movies(imdb_id: String) -> Result<Vec<MovieItem>> {
    let catalog = state()?.catalog.clone();
    run(async move {
        let movies = catalog.similar_movies(&imdb_id, SIMILAR_LIMIT).await?;
        Ok(movies.into_iter().map(MovieItem::from).collect())
    })
    .await
}

/// "More Like This" shows for a show, best match first (genres, creators, cast,
/// franchise, year, rating; see `phoenix_catalog::CatalogClient::similar_shows`).
pub async fn similar_shows(imdb_id: String) -> Result<Vec<ShowItem>> {
    let catalog = state()?.catalog.clone();
    run(async move {
        let shows = catalog.similar_shows(&imdb_id, SIMILAR_LIMIT).await?;
        Ok(shows.into_iter().map(ShowItem::from).collect())
    })
    .await
}

/// The years the Newest list offers for movies (`movies == true`) or shows,
/// newest first, from the catalog's manifest. Newest shows one year at a time
/// (pass it as `genre`); empty when the catalog has no Newest list.
pub async fn list_years(movies: bool) -> Result<Vec<String>> {
    let catalog = state()?.catalog.clone();
    let section = if movies {
        Section::Movies
    } else {
        Section::Shows
    };
    run(async move { Ok(catalog.years(section).await?) }).await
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
pub async fn fetch_movie_sources(imdb_id: String) -> Result<Vec<SourceItem>> {
    let sources = state()?.sources.clone();
    run(async move {
        let list = sources.movie_sources(&imdb_id).await?;
        Ok(list.iter().map(SourceItem::from).collect())
    })
    .await
}

/// Fetches aggregated, deduplicated, peer-sorted torrent sources for a TV episode
/// from all user-configured providers in parallel.
pub async fn fetch_episode_sources(
    imdb_id: String,
    season: u32,
    episode: u32,
) -> Result<Vec<SourceItem>> {
    let sources = state()?.sources.clone();
    run(async move {
        let list = sources.episode_sources(&imdb_id, season, episode).await?;
        Ok(list.iter().map(SourceItem::from).collect())
    })
    .await
}

/// The source to play by default (see `phoenix_core::best_source`).
#[flutter_rust_bridge::frb(sync)]
pub fn pick_best_source(sources: Vec<SourceItem>, max_height: u32) -> Option<SourceItem> {
    let core: Vec<_> = sources.iter().map(SourceItem::to_core).collect();
    phoenix_core::best_source(&core, max_height).map(SourceItem::from)
}
