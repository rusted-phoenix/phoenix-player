//! A canned Stremio catalog addon serving the frozen evaluation catalog on
//! 127.0.0.1, so retrieval can be replayed end to end without the network.
//! Listings are rich (genres, people, rating), searches are thin (id, name,
//! year) like the public catalog, and every request and every id it hands
//! out is recorded.
#![allow(dead_code)]

use super::{Shape, Title, catalog};
use phoenix_core::ContentKind;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Listing page size of the public catalog.
const PAGE: usize = 50;
const SEARCH_TAKE: usize = 20;

#[derive(Default)]
pub struct Log {
    /// Request paths in arrival order.
    pub requests: Vec<String>,
    /// Ids handed out in any listing, search or meta response.
    pub served: HashSet<String>,
}

pub struct Server {
    pub base: String,
    pub log: Arc<Mutex<Log>>,
}

/// Starts a server for the Legacy shape of the frozen catalog.
pub async fn start() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Log::default()));
    let titles = Arc::new(catalog());
    let shared = log.clone();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let log = shared.clone();
            let titles = titles.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&buf);
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let (status, body) = respond(&decode(&path), &titles, &log);
                let reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(reply.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    Server { base, log }
}

fn decode(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(v) = u8::from_str_radix(&path[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn kind_of(segment: &str) -> Option<ContentKind> {
    match segment {
        "movie" => Some(ContentKind::Movie),
        "series" => Some(ContentKind::Show),
        _ => None,
    }
}

fn respond(path: &str, titles: &[Title], log: &Mutex<Log>) -> (&'static str, String) {
    let mut log = log.lock().unwrap();
    log.requests.push(path.to_owned());
    if path == "/manifest.json" {
        let extra = r#"[{"name":"genre"},{"name":"skip"},{"name":"search"}]"#;
        return (
            "200 OK",
            format!(
                r#"{{"id":"eval.catalog","version":"1.0.0","name":"Eval","resources":["catalog","meta"],"types":["movie","series"],"catalogs":[{{"type":"movie","id":"top","extra":{extra}}},{{"type":"series","id":"top","extra":{extra}}}]}}"#
            ),
        );
    }
    let parts: Vec<&str> = path
        .trim_start_matches('/')
        .trim_end_matches(".json")
        .split('/')
        .collect();
    match parts.as_slice() {
        ["meta", kind, id] => {
            let Some(t) = titles
                .iter()
                .find(|t| t.id == *id && Some(t.kind) == kind_of(kind))
            else {
                return ("404 Not Found", "{}".into());
            };
            log.served.insert(t.id.to_owned());
            ("200 OK", format!(r#"{{"meta":{}}}"#, meta(t, true)))
        }
        ["catalog", kind, _catalog, rest @ ..] => {
            let Some(kind) = kind_of(kind) else {
                return ("404 Not Found", "{}".into());
            };
            let (mut genre, mut skip, mut search) = (None, 0usize, None);
            for pair in rest.first().map_or("", |s| *s).split('&') {
                match pair.split_once('=') {
                    Some(("genre", g)) => genre = Some(g.to_lowercase()),
                    Some(("skip", s)) => skip = s.parse().unwrap_or(0),
                    Some(("search", q)) => search = Some(q.to_lowercase()),
                    _ => {}
                }
            }
            let mut hits: Vec<&Title> = titles.iter().filter(|t| t.kind == kind).collect();
            let thin = search.is_some();
            if let Some(q) = &search {
                hits.retain(|t| {
                    t.title.to_lowercase().contains(q.as_str())
                        || t.makers
                            .iter()
                            .chain(t.cast)
                            .any(|p| p.to_lowercase() == *q)
                });
            }
            if let Some(g) = &genre {
                hits.retain(|t| t.genres.iter().any(|x| x.to_lowercase() == *g));
            }
            hits.sort_by(|a, b| b.votes.cmp(&a.votes).then_with(|| a.id.cmp(b.id)));
            let take = if thin { SEARCH_TAKE } else { PAGE };
            let page: Vec<&Title> = hits.into_iter().skip(skip).take(take).collect();
            let mut body = String::from(r#"{"metas":["#);
            for (i, t) in page.iter().enumerate() {
                log.served.insert(t.id.to_owned());
                if i > 0 {
                    body.push(',');
                }
                body.push_str(&meta(t, !thin));
            }
            body.push_str("]}");
            ("200 OK", body)
        }
        _ => ("404 Not Found", "{}".into()),
    }
}

fn json_str(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_list(v: &[&str]) -> String {
    let items: Vec<String> = v.iter().map(|s| json_str(s)).collect();
    format!("[{}]", items.join(","))
}

/// A Cinemeta-shaped meta object; `rich` adds genres, people and ratings.
fn meta(t: &Title, rich: bool) -> String {
    let p = t.profile(Shape::Legacy);
    let kind = match t.kind {
        ContentKind::Movie => "movie",
        ContentKind::Show => "series",
    };
    let mut m = format!(
        r#"{{"id":"{id}","imdb_id":"{id}","type":"{kind}","name":{name},"releaseInfo":"{year}","year":{year}"#,
        id = t.id,
        name = json_str(&t.title),
        year = t.year,
    );
    if rich {
        let _ = write!(
            m,
            r#","genres":{},"description":{},"cast":{},"country":{}"#,
            json_list(t.genres),
            json_str(t.plot),
            json_list(t.cast),
            json_str(&t.countries.join(", ")),
        );
        let people = json_list(t.makers);
        match t.kind {
            ContentKind::Movie => {
                let _ = write!(m, r#","director":{people}"#);
            }
            ContentKind::Show => {
                let _ = write!(m, r#","writer":{people}"#);
            }
        }
        if let Some(r) = p.rating {
            let _ = write!(m, r#","imdbRating":"{r:.1}""#);
        }
        if let Some(pop) = p.popularity {
            let _ = write!(m, r#","popularity":{pop:.4}"#);
        }
    }
    m.push('}');
    m
}
