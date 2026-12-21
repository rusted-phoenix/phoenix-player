//! Canned local 127.0.0.1 TMDB v3 HTTP server for end-to-end TMDB retrieval
//! replay (Home cold, Home warmed after Details, Details More Like This, and
//! `/recommendations` toggled OFF vs ON under identical conditions).
#![allow(dead_code, clippy::unwrap_used)]

use super::fresh::{FreshTitle, fresh_catalog};
use phoenix_core::ContentKind;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Default)]
pub struct TmdbRequestLog {
    pub requests: Vec<String>,
}

pub struct CannedTmdbServer {
    pub base: String,
    pub log: Arc<Mutex<TmdbRequestLog>>,
    _task: tokio::task::JoinHandle<()>,
}

impl Drop for CannedTmdbServer {
    fn drop(&mut self) {
        self._task.abort();
    }
}

fn jstr(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn genre_id(name: &str, is_tv: bool) -> u32 {
    match name.to_lowercase().as_str() {
        "action" => {
            if is_tv {
                10759
            } else {
                28
            }
        }
        "adventure" => {
            if is_tv {
                10759
            } else {
                12
            }
        }
        "animation" => 16,
        "comedy" => 35,
        "crime" => 80,
        "documentary" => 99,
        "drama" => 18,
        "family" => 10751,
        "fantasy" => {
            if is_tv {
                10765
            } else {
                14
            }
        }
        "history" => 36,
        "horror" => 27,
        "mystery" => 9648,
        "romance" => 10749,
        "sci-fi" => {
            if is_tv {
                10765
            } else {
                878
            }
        }
        "thriller" => 53,
        "war" => {
            if is_tv {
                10768
            } else {
                10752
            }
        }
        "western" => 37,
        _ => 18,
    }
}

fn keyword_id(concept: &str) -> u64 {
    let mut h = 10_000u64;
    for b in concept.as_bytes() {
        h = h.wrapping_mul(31).wrapping_add(u64::from(*b));
    }
    (h % 90_000) + 10_000
}

fn person_id(name: &str) -> u64 {
    let mut h = 1_000u64;
    for b in name.to_lowercase().as_bytes() {
        h = h.wrapping_mul(33).wrapping_add(u64::from(*b));
    }
    (h % 80_000) + 1_000
}

fn list_item_json(t: &FreshTitle, job: Option<&str>) -> String {
    let is_tv = t.kind == ContentKind::Show;
    let gids: Vec<String> = t
        .genres
        .iter()
        .map(|g| genre_id(g, is_tv).to_string())
        .collect();
    let vote_avg = t
        .rating
        .map_or_else(|| "null".to_owned(), |r| format!("{r:.1}"));
    let pop = f64::from(t.votes) / 100.0;
    let title_field = if is_tv { "name" } else { "title" };
    let date_field = if is_tv {
        "first_air_date"
    } else {
        "release_date"
    };
    let date_val = t
        .year
        .map_or_else(|| "null".to_owned(), |y| jstr(&format!("{y}-06-15")));
    let mut out = format!(
        r#"{{"id":{},"media_type":{},"adult":false,{}:{},{}:{},"genre_ids":[{}],"vote_average":{},"vote_count":{},"popularity":{:.2},"overview":{}"#,
        t.tmdb_id,
        jstr(if is_tv { "tv" } else { "movie" }),
        jstr(title_field),
        jstr(&t.title),
        jstr(date_field),
        date_val,
        gids.join(","),
        vote_avg,
        t.votes,
        pop,
        jstr(t.plot),
    );
    if let Some(j) = job {
        let _ = write!(out, r#","job":{}"#, jstr(j));
    }
    out.push('}');
    out
}

fn details_json(t: &FreshTitle) -> String {
    let is_tv = t.kind == ContentKind::Show;
    let genres: Vec<String> = t
        .genres
        .iter()
        .map(|g| format!(r#"{{"id":{},"name":{}}}"#, genre_id(g, is_tv), jstr(g)))
        .collect();
    let cast: Vec<String> = t
        .cast
        .iter()
        .enumerate()
        .map(|(i, n)| {
            format!(
                r#"{{"id":{},"name":{},"order":{i}}}"#,
                person_id(n),
                jstr(n)
            )
        })
        .collect();
    let crew: Vec<String> = if is_tv {
        Vec::new()
    } else {
        t.makers
            .iter()
            .map(|n| {
                format!(
                    r#"{{"id":{},"name":{},"job":"Director"}}"#,
                    person_id(n),
                    jstr(n)
                )
            })
            .collect()
    };
    let created_by: Vec<String> = if is_tv {
        t.makers
            .iter()
            .map(|n| format!(r#"{{"id":{},"name":{}}}"#, person_id(n), jstr(n)))
            .collect()
    } else {
        Vec::new()
    };
    let kws: Vec<String> = t
        .concepts
        .iter()
        .chain(t.niche.iter())
        .map(|k| {
            format!(
                r#"{{"id":{},"name":{}}}"#,
                keyword_id(k),
                jstr(&k.replace('-', " "))
            )
        })
        .collect();
    let countries: Vec<String> = t
        .countries
        .iter()
        .map(|c| {
            format!(
                r#"{{"iso_3166_1":{},"name":{}}}"#,
                jstr(&c[..c.len().min(2)].to_uppercase()),
                jstr(c)
            )
        })
        .collect();
    let date_val = t
        .year
        .map_or_else(|| "null".to_owned(), |y| jstr(&format!("{y}-06-15")));
    let vote_avg = t
        .rating
        .map_or_else(|| "null".to_owned(), |r| format!("{r:.1}"));
    let pop = f64::from(t.votes) / 100.0;
    if is_tv {
        format!(
            r#"{{"id":{},"name":{},"first_air_date":{},"overview":{},"genres":[{}],"vote_average":{},"vote_count":{},"popularity":{:.2},"created_by":[{}],"credits":{{"cast":[{}],"crew":[{}]}},"external_ids":{{"imdb_id":{}}},"keywords":{{"results":[{}]}},"production_countries":[{}],"seasons":[{{"season_number":1,"episode_count":8}}]}}"#,
            t.tmdb_id,
            jstr(&t.title),
            date_val,
            jstr(t.plot),
            genres.join(","),
            vote_avg,
            t.votes,
            pop,
            created_by.join(","),
            cast.join(","),
            crew.join(","),
            jstr(t.id),
            kws.join(","),
            countries.join(","),
        )
    } else {
        format!(
            r#"{{"id":{},"imdb_id":{},"title":{},"release_date":{},"runtime":112,"overview":{},"genres":[{}],"vote_average":{},"vote_count":{},"popularity":{:.2},"credits":{{"cast":[{}],"crew":[{}]}},"external_ids":{{"imdb_id":{}}},"keywords":{{"keywords":[{}]}},"production_countries":[{}]}}"#,
            t.tmdb_id,
            jstr(t.id),
            jstr(&t.title),
            date_val,
            jstr(t.plot),
            genres.join(","),
            vote_avg,
            t.votes,
            pop,
            cast.join(","),
            crew.join(","),
            jstr(t.id),
            kws.join(","),
            countries.join(","),
        )
    }
}

fn parse_query(path: &str) -> (&str, HashMap<String, String>) {
    let (route, q) = path.split_once('?').unwrap_or((path, ""));
    let mut map = HashMap::new();
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(k.to_owned(), urlencoding_decode(v));
        }
    }
    (route, map)
}

fn urlencoding_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(val) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(val);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub async fn start_tmdb(enable_recommendations: bool) -> CannedTmdbServer {
    let items: Arc<Vec<FreshTitle>> = Arc::new(fresh_catalog());
    let log = Arc::new(Mutex::new(TmdbRequestLog::default()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let log_bg = Arc::clone(&log);
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let items = Arc::clone(&items);
            let log = Arc::clone(&log_bg);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let Ok(n) = sock.read(&mut buf).await else {
                    return;
                };
                let req = String::from_utf8_lossy(&buf[..n]);
                let raw_path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                log.lock().unwrap().requests.push(raw_path.to_owned());
                let (route, params) = parse_query(raw_path);
                let (status, body) = handle_route(route, &params, &items, enable_recommendations);
                let resp = format!(
                    "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    CannedTmdbServer {
        base: format!("http://{addr}/3"),
        log,
        _task: task,
    }
}

fn page_json(page: usize, total_pages: usize, total_results: usize, rows: &[String]) -> String {
    format!(
        r#"{{"page":{page},"total_pages":{total_pages},"total_results":{total_results},"results":[{}]}}"#,
        rows.join(",")
    )
}

fn handle_route(
    route: &str,
    params: &HashMap<String, String>,
    items: &[FreshTitle],
    enable_recommendations: bool,
) -> (u16, String) {
    if let Some(imdb) = route.strip_prefix("/3/find/") {
        let mut movie_results = Vec::new();
        let mut tv_results = Vec::new();
        for t in items {
            if t.id == imdb {
                if t.kind == ContentKind::Movie {
                    movie_results.push(list_item_json(t, None));
                } else {
                    tv_results.push(list_item_json(t, None));
                }
            }
        }
        return (
            200,
            format!(
                r#"{{"movie_results":[{}],"tv_results":[{}]}}"#,
                movie_results.join(","),
                tv_results.join(",")
            ),
        );
    }

    if let Some(rest) = route
        .strip_prefix("/3/movie/")
        .or_else(|| route.strip_prefix("/3/tv/"))
    {
        let kind = if route.starts_with("/3/tv/") {
            ContentKind::Show
        } else {
            ContentKind::Movie
        };
        if let Some((id_str, sub)) = rest.split_once('/') {
            let Ok(id) = id_str.parse::<u64>() else {
                return (404, r#"{"status_code":34}"#.to_owned());
            };
            if sub == "recommendations" {
                if !enable_recommendations {
                    return (200, page_json(1, 1, 0, &[]));
                }
                let Some(seed) = items.iter().find(|t| t.tmdb_id == id && t.kind == kind) else {
                    return (200, page_json(1, 1, 0, &[]));
                };
                let rows: Vec<String> = seed
                    .tmdb_recs
                    .iter()
                    .filter_map(|rid| items.iter().find(|t| t.tmdb_id == *rid && t.kind == kind))
                    .map(|t| list_item_json(t, None))
                    .collect();
                return (200, page_json(1, 1, rows.len(), &rows));
            }
            return (404, r#"{"status_code":34}"#.to_owned());
        }
        if let Ok(id) = rest.parse::<u64>()
            && let Some(t) = items.iter().find(|t| t.tmdb_id == id && t.kind == kind)
        {
            return (200, details_json(t));
        }
        return (404, r#"{"status_code":34}"#.to_owned());
    }

    if route == "/3/trending/movie/week" || route == "/3/trending/tv/week" {
        let kind = if route.contains("/tv/") {
            ContentKind::Show
        } else {
            ContentKind::Movie
        };
        return paginate(items, kind, params);
    }

    if route == "/3/discover/movie" || route == "/3/discover/tv" {
        let kind = if route.ends_with("/tv") {
            ContentKind::Show
        } else {
            ContentKind::Movie
        };
        return paginate(items, kind, params);
    }

    if route == "/3/search/person" {
        let q = params
            .get("query")
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        let mut seen = std::collections::HashSet::new();
        let mut results = Vec::new();
        for t in items {
            for name in t.makers.iter().chain(t.cast.iter()) {
                if name.to_lowercase().contains(&q) && seen.insert(*name) {
                    results.push(format!(
                        r#"{{"id":{},"name":{},"known_for_department":"Directing","popularity":20.0}}"#,
                        person_id(name),
                        jstr(name)
                    ));
                }
            }
        }
        return (200, page_json(1, 1, results.len(), &results));
    }

    if let Some(rest) = route.strip_prefix("/3/person/")
        && let Some(id_str) = rest.strip_suffix("/combined_credits")
        && let Ok(pid) = id_str.parse::<u64>()
    {
        let mut cast = Vec::new();
        let mut crew = Vec::new();
        for t in items {
            if t.cast.iter().any(|n| person_id(n) == pid) {
                cast.push(list_item_json(t, None));
            }
            if t.makers.iter().any(|n| person_id(n) == pid) {
                crew.push(list_item_json(t, Some("Director")));
            }
        }
        return (
            200,
            format!(
                r#"{{"cast":[{}],"crew":[{}]}}"#,
                cast.join(","),
                crew.join(",")
            ),
        );
    }

    if route == "/3/search/movie" || route == "/3/search/tv" || route == "/3/search/multi" {
        let q = params
            .get("query")
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        let want_kind = match route {
            "/3/search/movie" => Some(ContentKind::Movie),
            "/3/search/tv" => Some(ContentKind::Show),
            _ => None,
        };
        let rows: Vec<String> = items
            .iter()
            .filter(|t| {
                want_kind.is_none_or(|k| t.kind == k) && t.title.to_lowercase().contains(&q)
            })
            .map(|t| list_item_json(t, None))
            .collect();
        return (200, page_json(1, 1, rows.len(), &rows));
    }

    (404, r#"{"status_code":34}"#.to_owned())
}

fn paginate(
    items: &[FreshTitle],
    kind: ContentKind,
    params: &HashMap<String, String>,
) -> (u16, String) {
    let is_tv = kind == ContentKind::Show;
    let page: usize = params
        .get("page")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .max(1);
    let want_genres: Vec<u32> = params
        .get("with_genres")
        .map(|s| {
            s.split([',', '|'])
                .filter_map(|p| p.parse::<u32>().ok())
                .collect()
        })
        .unwrap_or_default();
    let all_genres = params.get("with_genres").is_some_and(|s| s.contains(','));
    let want_kw: Vec<u64> = params
        .get("with_keywords")
        .map(|s| {
            s.split(['|', ','])
                .filter_map(|p| p.parse::<u64>().ok())
                .collect()
        })
        .unwrap_or_default();

    let mut matched: Vec<&FreshTitle> = items
        .iter()
        .filter(|t| t.kind == kind)
        .filter(|t| {
            if want_genres.is_empty() {
                return true;
            }
            let gids: Vec<u32> = t.genres.iter().map(|g| genre_id(g, is_tv)).collect();
            if all_genres {
                want_genres.iter().all(|w| gids.contains(w))
            } else {
                want_genres.iter().any(|w| gids.contains(w))
            }
        })
        .filter(|t| {
            if want_kw.is_empty() {
                return true;
            }
            t.concepts
                .iter()
                .chain(t.niche.iter())
                .any(|k| want_kw.contains(&keyword_id(k)))
        })
        .collect();
    matched.sort_by(|a, b| {
        b.votes
            .cmp(&a.votes)
            .then_with(|| a.tmdb_id.cmp(&b.tmdb_id))
    });

    const PAGE_SIZE: usize = 20;
    let total_results = matched.len();
    let total_pages = total_results.div_ceil(PAGE_SIZE).max(1);
    let rows: Vec<String> = matched
        .into_iter()
        .skip((page - 1) * PAGE_SIZE)
        .take(PAGE_SIZE)
        .map(|t| list_item_json(t, None))
        .collect();
    (200, page_json(page, total_pages, total_results, &rows))
}
