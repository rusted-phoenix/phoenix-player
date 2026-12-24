//! A movie's collection for its page: "Dune" with Dune, Dune: Part Two and
//! Dune: Part Three, in release order. TMDB only.

use super::{Details, STABLE_TTL, TmdbProvider, map};
use crate::{CatalogError, MovieCollection};
use phoenix_tmdb::{Collection, Kind, ListItem, urls};
use std::sync::Arc;

/// A collection's display name: "Dune Collection" → "Dune".
fn collection_name(name: &str) -> String {
    let name = name.trim();
    name.strip_suffix(" Collection")
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or(name)
        .to_owned()
}

impl TmdbProvider {
    /// The collection `imdb` belongs to with all its parts (the movie itself
    /// included) in release order, undated parts last; `None` when it has
    /// none, or only itself.
    pub(crate) async fn movie_collection(
        self: &Arc<Self>,
        imdb: &str,
    ) -> Result<Option<MovieCollection>, CatalogError> {
        let id = self.tmdb_id(Kind::Movie, imdb.trim()).await?;
        let d = self.movie_details(id).await?;
        let Some(c) = d.belongs_to_collection.as_ref().filter(|c| c.id > 0) else {
            return Ok(None);
        };
        let collection: Collection = self.get_json(&urls::collection(c.id), STABLE_TTL).await?;
        let mut parts: Vec<ListItem> = collection.parts;
        parts.sort_by(|a, b| {
            let date = |p: &ListItem| p.release_date.clone().filter(|d| !d.is_empty());
            match (date(a), date(b)) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => a.id.cmp(&b.id),
            }
        });
        self.note_days(Kind::Movie, &parts);
        let ids = map::row_ids(&parts, Kind::Movie);
        let (details, _) = self.hydrate(&ids, None).await;
        if details.is_empty() && !ids.is_empty() {
            return Err(CatalogError::Upstream("no film of the collection".into()));
        }
        let movies: Vec<_> = details
            .iter()
            .filter_map(|d| match d {
                Details::Movie(m) => map::movie(m),
                Details::Tv(_) => None,
            })
            .collect();
        Ok((movies.len() >= 2).then(|| MovieCollection {
            name: collection_name(&collection.name),
            movies,
        }))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::test_server::{Canned, start};
    use super::*;
    use phoenix_tmdb::TmdbToken;

    fn film(id: u64, date: &str, extra: &str) -> String {
        format!(
            r#"{{"id":{id},"imdb_id":"tt{id:07}","title":"Film {id}","release_date":"{date}",
            "genres":[{{"id":878,"name":"Science Fiction"}}],"vote_average":7.8,"vote_count":400{extra}}}"#
        )
    }

    fn find(id: u64) -> (String, u16, String) {
        (
            format!("/3/find/tt{id:07}"),
            200,
            format!(r#"{{"movie_results":[{{"id":{id}}}],"tv_results":[]}}"#),
        )
    }

    async fn provider(routes: Vec<(String, u16, String)>) -> Arc<TmdbProvider> {
        let canned = Arc::new(Canned {
            routes,
            ..Canned::default()
        });
        let base = start(Arc::clone(&canned)).await;
        Arc::new(TmdbProvider::with_base(
            TmdbToken::new("eyJtest-token").unwrap(),
            reqwest::Client::new(),
            None,
            &base,
        ))
    }

    #[test]
    fn collection_names_drop_the_suffix() {
        assert_eq!(collection_name("Dune Collection"), "Dune");
        assert_eq!(collection_name("Collection"), "Collection");
        assert_eq!(collection_name("The Matrix"), "The Matrix");
    }

    #[tokio::test]
    async fn a_movie_lists_its_collection_in_release_order_upcoming_parts_too() {
        let dune = r#","belongs_to_collection":{"id":10,"name":"Dune Collection"}"#;
        let p = provider(vec![
            find(2),
            ("/3/movie/1?".into(), 200, film(1, "2021-09-15", dune)),
            ("/3/movie/2?".into(), 200, film(2, "2024-02-27", dune)),
            ("/3/movie/3?".into(), 200, film(3, "2026-12-16", dune)),
            ("/3/movie/4?".into(), 200, film(4, "", dune)),
            (
                "/3/collection/10".into(),
                200,
                r#"{"id":10,"name":"Dune Collection","parts":[
                    {"id":4,"release_date":""},{"id":3,"release_date":"2026-12-16"},
                    {"id":2,"release_date":"2024-02-27"},{"id":1,"release_date":"2021-09-15"}]}"#
                    .into(),
            ),
        ])
        .await;
        let c = p.movie_collection("tt0000002").await.unwrap().unwrap();
        assert_eq!(c.name, "Dune");
        let ids: Vec<&str> = c.movies.iter().map(|m| m.imdb_id.as_str()).collect();
        assert_eq!(ids, ["tt0000001", "tt0000002", "tt0000003", "tt0000004"]);
    }

    #[tokio::test]
    async fn no_collection_or_only_itself_is_none() {
        let solo = r#","belongs_to_collection":{"id":20,"name":"Solo Collection"}"#;
        let p = provider(vec![
            find(1),
            find(5),
            ("/3/movie/1?".into(), 200, film(1, "2000-01-01", "")),
            ("/3/movie/5?".into(), 200, film(5, "2001-01-01", solo)),
            (
                "/3/collection/20".into(),
                200,
                r#"{"id":20,"name":"Solo Collection","parts":[{"id":5,"release_date":"2001-01-01"}]}"#
                    .into(),
            ),
        ])
        .await;
        assert!(p.movie_collection("tt0000001").await.unwrap().is_none());
        assert!(p.movie_collection("tt0000005").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_failed_lookup_is_not_the_same_as_no_collection() {
        let dune = r#","belongs_to_collection":{"id":10,"name":"Dune Collection"}"#;
        let list = r#"{"id":10,"name":"Dune Collection","parts":[
            {"id":2,"release_date":"2024-02-27"},{"id":3,"release_date":"2026-12-16"}]}"#;
        let mut routes = vec![
            find(1),
            ("/3/movie/1?".into(), 200, film(1, "2021-09-15", dune)),
            ("/3/collection/10".into(), 500, String::new()),
        ];
        let p = provider(routes.clone()).await;
        assert!(p.movie_collection("tt0000001").await.is_err());

        // The list arrives, its films don't.
        routes[2] = ("/3/collection/10".into(), 200, list.into());
        routes.push(("/3/movie/2?".into(), 500, String::new()));
        routes.push(("/3/movie/3?".into(), 500, String::new()));
        let p = provider(routes).await;
        assert!(p.movie_collection("tt0000001").await.is_err());
    }
}
