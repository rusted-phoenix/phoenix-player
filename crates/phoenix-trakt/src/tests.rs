#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::routing::{get, post};
use phoenix_secrets::MemorySecretStore;
use std::sync::Mutex;
use std::time::Instant;

/// Requests seen by the mock server: (path, trakt-api-key, authorization, body).
type Seen = Arc<Mutex<Vec<(String, String, String, Value)>>>;

#[derive(Clone)]
struct Mock {
    seen: Seen,
}

fn record(m: &Mock, path: &str, h: &HeaderMap, body: Value) {
    let hv = |k: &str| {
        h.get(k)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    m.seen.lock().unwrap().push((
        path.to_owned(),
        hv("trakt-api-key"),
        hv("authorization"),
        body,
    ));
}

async fn serve() -> (String, Mock) {
    let mock = Mock {
        seen: Arc::default(),
    };
    let app = Router::new()
        .route(
            "/oauth/token",
            post(
                |State(m): State<Mock>, h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
                    record(&m, "/oauth/token", &h, b.clone());
                    // Like Trakt for a revoked / used refresh token.
                    if b["refresh_token"] == "dead" {
                        return (
                            StatusCode::UNAUTHORIZED,
                            axum::Json(json!({ "error": "invalid_grant" })),
                        );
                    }
                    let grant = b["grant_type"].as_str().unwrap_or_default();
                    let (acc, ref_tok, exp) = if grant == "authorization_code" {
                        ("acc_pkce", "ref_pkce", 3600)
                    } else {
                        ("acc_refreshed", "ref_rotated", 7_776_000)
                    };
                    (
                        StatusCode::OK,
                        axum::Json(json!({
                            "access_token": acc, "refresh_token": ref_tok,
                            "expires_in": exp, "created_at": now_unix(), "token_type": "bearer"
                        })),
                    )
                },
            ),
        )
        .route(
            "/oauth/device/code",
            post(
                |State(m): State<Mock>, h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
                    record(&m, "/oauth/device/code", &h, b);
                    axum::Json(json!({
                        "device_code": "dev_secret", "user_code": "5055CC52",
                        "verification_url": "https://trakt.tv/activate",
                        "expires_in": 600, "interval": 1
                    }))
                },
            ),
        )
        .route(
            "/oauth/device/token",
            post(
                |State(m): State<Mock>, h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
                    record(&m, "/oauth/device/token", &h, b.clone());
                    let polls = m
                        .seen
                        .lock()
                        .unwrap()
                        .iter()
                        .filter(|(p, ..)| p == "/oauth/device/token")
                        .count();
                    if b["code"] == "denied_code" {
                        return (StatusCode::IM_A_TEAPOT, axum::Json(Value::Null));
                    }
                    // A connection that drops, then a server hiccup, then the approval.
                    if b["code"] == "flaky_code" {
                        match polls {
                            1 => panic!("the connection drops here (expected in this test)"),
                            2 => {
                                return (
                                    StatusCode::SERVICE_UNAVAILABLE,
                                    axum::Json(Value::Null),
                                );
                            }
                            _ => {}
                        }
                    }
                    if b["code"] == "unknown_code" {
                        return (StatusCode::NOT_FOUND, axum::Json(Value::Null));
                    }
                    // Like Trakt: 400 while the user hasn't approved yet.
                    if polls < 2 {
                        return (StatusCode::BAD_REQUEST, axum::Json(Value::Null));
                    }
                    (
                        StatusCode::OK,
                        axum::Json(json!({
                            "access_token": "acc_device", "refresh_token": "ref_device",
                            "expires_in": 7_776_000, "created_at": now_unix(), "token_type": "bearer"
                        })),
                    )
                },
            ),
        )
        .route(
            "/oauth/revoke",
            post(
                |State(m): State<Mock>, h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
                    record(&m, "/oauth/revoke", &h, b);
                    StatusCode::OK
                },
            ),
        )
        .route(
            "/users/settings",
            get(|State(m): State<Mock>, h: HeaderMap| async move {
                record(&m, "/users/settings", &h, Value::Null);
                // A token Trakt revoked before it expired.
                if h.get("authorization").is_some_and(|v| v == "Bearer revoked") {
                    return (StatusCode::UNAUTHORIZED, axum::Json(Value::Null));
                }
                (
                    StatusCode::OK,
                    axum::Json(json!({ "user": { "username": "phoenix_fan" } })),
                )
            }),
        )
        .route(
            "/scrobble/start",
            post(
                |State(m): State<Mock>, h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
                    record(&m, "/scrobble/start", &h, b);
                    (
                        StatusCode::CREATED,
                        axum::Json(json!({ "action": "start" })),
                    )
                },
            ),
        )
        .route(
            "/scrobble/stop",
            post(
                |State(m): State<Mock>, h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
                    record(&m, "/scrobble/stop", &h, b);
                    (
                        StatusCode::CONFLICT,
                        axum::Json(json!({ "watched_at": "now" })),
                    )
                },
            ),
        )
        .route(
            "/sync/watched/movies",
            get(
                |State(m): State<Mock>, h: HeaderMap, uri: axum::http::Uri| async move {
                    let q: std::collections::HashMap<String, String> = uri
                        .query()
                        .unwrap_or_default()
                        .split('&')
                        .filter_map(|kv| kv.split_once('='))
                        .map(|(k, v)| (k.to_owned(), v.to_owned()))
                        .collect();
                    record(&m, "/sync/watched/movies", &h, json!(q));
                    // Like Trakt: 5 watched movies, at most 2 per page whatever
                    // limit is asked for, and only page 1 when no page is given.
                    const PER_PAGE: usize = 2;
                    let all: Vec<Value> = (1..=5)
                        .map(|i| json!({ "plays": 1, "movie": { "title": format!("Film {i}"), "ids": { "imdb": format!("tt000000{i}") } } }))
                        .collect();
                    let page: usize = q.get("page").and_then(|p| p.parse().ok()).unwrap_or(1);
                    let items: Vec<Value> = all
                        .iter()
                        .skip((page - 1) * PER_PAGE)
                        .take(PER_PAGE)
                        .cloned()
                        .collect();
                    let pages = all.len().div_ceil(PER_PAGE);
                    (
                        [
                            ("x-pagination-page", page.to_string()),
                            ("x-pagination-limit", PER_PAGE.to_string()),
                            ("x-pagination-page-count", pages.to_string()),
                            ("x-pagination-item-count", all.len().to_string()),
                        ],
                        axum::Json(Value::Array(items)),
                    )
                },
            ),
        )
        .route(
            "/sync/watched/shows",
            get(
                |State(m): State<Mock>, h: HeaderMap, uri: axum::http::Uri| async move {
                    let query = uri.query().unwrap_or_default().to_owned();
                    record(&m, "/sync/watched/shows", &h, json!(query));
                    // Show snapshots: one without an IMDb id (Trakt id 42), one with.
                    let mut shows = json!([
                        { "plays": 1, "last_watched_at": "2026-12-13T18:47:00.000Z",
                          "show": { "title": "Snapshot Show", "aired_episodes": 1, "ids": { "trakt": 42, "imdb": null } },
                          "seasons": [{ "number": 1, "episodes": [{ "number": 1 }] }] },
                        { "plays": 1, "last_watched_at": "2026-12-13T18:47:00.000Z",
                          "show": { "title": "Listed Show", "aired_episodes": 10, "ids": { "trakt": 7, "imdb": "tt0000555" } },
                          "seasons": [{ "number": 2, "episodes": [{ "number": 3 }] }] }
                    ]);
                    // Like Trakt since July 2026: no seasons unless asked for.
                    if !query.split('&').any(|kv| kv == "extended=progress") {
                        for e in shows.as_array_mut().unwrap() {
                            e.as_object_mut().unwrap().remove("seasons");
                        }
                    }
                    axum::Json(shows)
                },
            ),
        )
        .route(
            "/shows/{id}/progress/watched",
            get(
                |State(m): State<Mock>,
                 h: HeaderMap,
                 axum::extract::Path(id): axum::extract::Path<String>| async move {
                    record(&m, "/shows/progress", &h, json!(id));
                    if id == "tt0000666" {
                        let v: Value = serde_json::from_str(include_str!(
                            "../tests/fixtures/show_progress_watched.json"
                        ))
                        .unwrap();
                        (StatusCode::OK, axum::Json(v))
                    } else {
                        (StatusCode::NOT_FOUND, axum::Json(Value::Null))
                    }
                },
            ),
        )
        .route(
            "/search/imdb/{id}",
            get(
                |State(m): State<Mock>,
                 h: HeaderMap,
                 axum::extract::Path(id): axum::extract::Path<String>| async move {
                    record(&m, "/search/imdb", &h, json!(id));
                    let hits = if id == "tt0000777" {
                        json!([{ "type": "show", "show": { "title": "Snapshot Show", "ids": { "trakt": 42, "imdb": "tt0000777" } } }])
                    } else if id == "tt0000998" {
                        json!({"error": "missing list"})
                    } else if id == "tt0000999" {
                        // A lookup that fails (Trakt down for a moment).
                        return (StatusCode::SERVICE_UNAVAILABLE, axum::Json(json!({}))).into_response();
                    } else {
                        json!([])
                    };
                    axum::Json(hits).into_response()
                },
            ),
        )
        .route(
            "/sync/history",
            post(
                |State(m): State<Mock>, h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
                    record(&m, "/sync/history", &h, b.clone());
                    // Trakt's documented shape; tt0000111 is a movie it doesn't know.
                    let unknown = |v: &Value| v["ids"]["imdb"] == "tt0000111";
                    let movies = b["movies"].as_array().cloned().unwrap_or_default();
                    let missing: Vec<Value> = movies.iter().filter(|v| unknown(v)).cloned().collect();
                    let episodes: usize = b["shows"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .flat_map(|s| s["seasons"].as_array().cloned().unwrap_or_default())
                        .map(|s| s["episodes"].as_array().map_or(0, Vec::len))
                        .sum();
                    (
                        StatusCode::CREATED,
                        axum::Json(json!({
                            "added": { "movies": movies.len() - missing.len(), "episodes": episodes },
                            "not_found": {
                                "movies": missing,
                                "shows": [], "seasons": [], "episodes": [], "ids": []
                            }
                        })),
                    )
                },
            ),
        )
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), mock)
}

fn cfg(base: &str) -> TraktConfig {
    TraktConfig {
        client_id: "cid".into(),
        api_base: base.into(),
        auth_base: "https://auth.trakt.tv".into(),
        write_gap: Duration::ZERO,
    }
}

#[test]
fn pkce_challenge_matches_rfc7636_test_vector() {
    // RFC 7636 Appendix B official test vector.
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    assert_eq!(
        pkce_s256_challenge(verifier),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
}

#[test]
fn pkce_request_builds_valid_authorize_url_and_redacts_debug() {
    let req = PkceAuthRequest::new("https://auth.trakt.tv", "my-cid", MOBILE_REDIRECT_URI).unwrap();
    assert!(req.code_verifier.len() >= 43 && req.code_verifier.len() <= 128);
    assert!(req.state.len() >= 24);

    let parsed = url::Url::parse(&req.authorize_url).unwrap();
    assert_eq!(parsed.scheme(), "https");
    assert_eq!(parsed.host_str(), Some("auth.trakt.tv"));
    assert_eq!(parsed.path(), "/oauth/authorize");

    let params: BTreeMap<String, String> = parsed.query_pairs().into_owned().collect();
    assert_eq!(
        params.get("response_type").map(String::as_str),
        Some("code")
    );
    assert_eq!(params.get("client_id").map(String::as_str), Some("my-cid"));
    assert_eq!(
        params.get("redirect_uri").map(String::as_str),
        Some(MOBILE_REDIRECT_URI)
    );
    assert_eq!(
        params.get("state").map(String::as_str),
        Some(req.state.as_str())
    );
    assert_eq!(
        params.get("code_challenge").map(String::as_str),
        Some(pkce_s256_challenge(&req.code_verifier).as_str())
    );
    assert_eq!(
        params.get("code_challenge_method").map(String::as_str),
        Some("S256")
    );

    let dbg = format!("{req:?}");
    assert!(!dbg.contains(&req.code_verifier));
    assert!(!dbg.contains(&req.state));
}

#[test]
fn parse_callback_url_validates_state_errors_and_code() {
    assert_eq!(
        parse_callback_url("phoenix://trakt/callback?code=abc123&state=st9", "st9").unwrap(),
        "abc123"
    );
    assert!(matches!(
        parse_callback_url("phoenix://trakt/callback?code=abc123&state=wrong", "st9"),
        Err(TraktError::AuthInvalidState)
    ));
    assert!(matches!(
        parse_callback_url("phoenix://trakt/callback?code=abc123", "st9"),
        Err(TraktError::AuthInvalidState)
    ));
    assert!(matches!(
        parse_callback_url(
            "phoenix://trakt/callback?error=access_denied&error_description=User+denied",
            "st9"
        ),
        Err(TraktError::AuthDenied(ref msg)) if msg == "User denied"
    ));
    assert!(matches!(
        parse_callback_url("phoenix://trakt/callback?state=st9", "st9"),
        Err(TraktError::AuthCallback(_))
    ));
}

#[tokio::test]
async fn desktop_loopback_pkce_flow_saves_tokens_and_username_without_secret() {
    let (base, mock) = serve().await;
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
    let acct = TraktAccount::new(cfg(&base), secrets.clone()).unwrap();
    assert!(!acct.is_connected().await);

    let (req, server) = acct.begin_desktop_pkce_auth(0).await.unwrap();
    assert!(req.redirect_uri.starts_with("http://127.0.0.1:"));
    assert!(req.redirect_uri.ends_with(DESKTOP_CALLBACK_PATH));

    let redirect_base = req.redirect_uri.clone();
    let state = req.state.clone();
    let browser = tokio::spawn(async move {
        let http = reqwest::Client::new();
        // Browser favicon request must not terminate the one-shot listener.
        let fav_url = redirect_base.replace(DESKTOP_CALLBACK_PATH, "/favicon.ico");
        let fav_resp = http.get(&fav_url).send().await.unwrap();
        assert_eq!(fav_resp.status(), StatusCode::NO_CONTENT);

        let cb_url = format!("{redirect_base}?code=authcode42&state={state}");
        let resp = http.get(&cb_url).send().await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        let html = resp.text().await.unwrap();
        assert!(html.contains("Connected to Trakt"));
    });

    let code = server.wait(Duration::from_secs(5)).await.unwrap();
    browser.await.unwrap();
    assert_eq!(code, "authcode42");

    let name = acct.finish_pkce_auth(&req, &code).await.unwrap();
    assert_eq!(name, "phoenix_fan");
    assert!(acct.is_connected().await);
    assert_eq!(acct.username().as_deref(), Some("phoenix_fan"));

    let saved: TraktTokens =
        serde_json::from_str(&secrets.get(TOKENS_KEY).unwrap().unwrap()).unwrap();
    assert_eq!(saved.access_token, "acc_pkce");
    assert_eq!(
        saved.redirect_uri.as_deref(),
        Some(req.redirect_uri.as_str())
    );

    let seen = mock.seen.lock().unwrap();
    assert!(seen.iter().all(|(_, key, _, _)| key == "cid"));
    let tok = seen.iter().find(|(p, ..)| p == "/oauth/token").unwrap();
    assert_eq!(tok.3["grant_type"], "authorization_code");
    assert_eq!(tok.3["code"], "authcode42");
    assert_eq!(tok.3["client_id"], "cid");
    assert_eq!(tok.3["redirect_uri"], req.redirect_uri);
    assert_eq!(tok.3["code_verifier"], req.code_verifier);
    assert!(tok.3.get("client_secret").is_none());

    let settings = seen.iter().find(|(p, ..)| p == "/users/settings").unwrap();
    assert_eq!(settings.2, "Bearer acc_pkce");
}

#[tokio::test]
async fn loopback_rejects_mismatched_state_without_reflecting_untrusted_input() {
    let server = LoopbackAuthServer::bind(0, "expected-state".into())
        .await
        .unwrap();
    let cb_url = format!(
        "{}?error=<script>alert(1)</script>&state=wrong",
        server.redirect_uri()
    );
    let browser = tokio::spawn(async move {
        let resp = reqwest::get(&cb_url).await.unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let html = resp.text().await.unwrap();
        assert!(!html.contains("<script>"));
        assert!(html.contains("did not complete"));
    });

    let err = server.wait(Duration::from_secs(5)).await.unwrap_err();
    browser.await.unwrap();
    assert!(matches!(err, TraktError::AuthDenied(_)));
}

#[tokio::test]
async fn loopback_cancel_unblocks_wait_and_releases_port() {
    let server = LoopbackAuthServer::bind(0, "s1".into()).await.unwrap();
    let cancel = server.cancel_handle();
    let port: u16 = url::Url::parse(server.redirect_uri())
        .unwrap()
        .port()
        .unwrap();

    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        cancel.cancel();
    });

    let err = server.wait(Duration::from_secs(5)).await.unwrap_err();
    assert!(matches!(err, TraktError::AuthCancelled));

    // Port must be free again immediately after wait() returns.
    let rebound = LoopbackAuthServer::bind(port, "s2".into()).await.unwrap();
    rebound.cancel_handle().cancel();
    let _ = rebound.wait(Duration::from_secs(1)).await;
}

#[tokio::test]
async fn mobile_pkce_callback_and_secretless_revoke_work() {
    let (base, mock) = serve().await;
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
    let acct = TraktAccount::new(cfg(&base), secrets.clone()).unwrap();

    let req = acct.begin_pkce_auth(MOBILE_REDIRECT_URI).unwrap();
    let cb = format!("{MOBILE_REDIRECT_URI}?code=mob99&state={}", req.state);
    let name = acct.finish_pkce_callback(&req, &cb).await.unwrap();
    assert_eq!(name, "phoenix_fan");

    acct.disconnect().await.unwrap();
    assert!(!acct.is_connected().await);
    assert!(secrets.get(TOKENS_KEY).unwrap().is_none());

    let seen = mock.seen.lock().unwrap();
    let rev = seen.iter().find(|(p, ..)| p == "/oauth/revoke").unwrap();
    assert_eq!(rev.3["token"], "acc_pkce");
    assert_eq!(rev.3["client_id"], "cid");
    assert!(rev.3.get("client_secret").is_none());
}

#[tokio::test]
async fn access_token_refreshes_without_secret_and_preserves_redirect_uri() {
    let (base, mock) = serve().await;
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
    let expiring = TraktTokens {
        access_token: "old".into(),
        refresh_token: "refresh-me".into(),
        expires_at: now_unix() + 60, // within the 24h refresh margin
        redirect_uri: Some(DESKTOP_REDIRECT_URI.into()),
    };
    secrets
        .set(TOKENS_KEY, &serde_json::to_string(&expiring).unwrap())
        .unwrap();
    let acct = TraktAccount::new(cfg(&base), secrets.clone()).unwrap();

    assert_eq!(acct.access_token().await.unwrap(), "acc_refreshed");
    // Second call uses the fresh, far-future token without refreshing again.
    assert_eq!(acct.access_token().await.unwrap(), "acc_refreshed");
    let refreshes: Vec<_> = mock
        .seen
        .lock()
        .unwrap()
        .iter()
        .filter(|(p, ..)| p == "/oauth/token")
        .map(|(.., b)| b.clone())
        .collect();
    assert_eq!(refreshes.len(), 1);
    assert_eq!(refreshes[0]["refresh_token"], "refresh-me");
    assert_eq!(refreshes[0]["grant_type"], "refresh_token");
    assert_eq!(refreshes[0]["client_id"], "cid");
    assert_eq!(refreshes[0]["redirect_uri"], DESKTOP_REDIRECT_URI);
    assert!(refreshes[0].get("client_secret").is_none());

    let saved: TraktTokens =
        serde_json::from_str(&secrets.get(TOKENS_KEY).unwrap().unwrap()).unwrap();
    assert_eq!(saved.access_token, "acc_refreshed");
    assert_eq!(saved.refresh_token, "ref_rotated");
    assert_eq!(saved.redirect_uri.as_deref(), Some(DESKTOP_REDIRECT_URI));
}

#[tokio::test]
async fn scrobble_sends_episode_shape_and_treats_409_as_ok() {
    let (base, mock) = serve().await;
    let client = TraktClient::new(cfg(&base)).unwrap();
    let ep = ScrobbleTarget::Episode {
        show_imdb_id: "tt7631058".into(),
        season: 3,
        episode: 1,
    };
    client
        .scrobble("tok", ScrobbleAction::Start, &ep, 12.3456)
        .await
        .unwrap();
    client
        .scrobble("tok", ScrobbleAction::Stop, &ep, 91.0)
        .await
        .unwrap(); // mock answers 409

    let seen = mock.seen.lock().unwrap();
    let start = &seen
        .iter()
        .find(|(p, ..)| p == "/scrobble/start")
        .unwrap()
        .3;
    assert_eq!(start["show"]["ids"]["imdb"], "tt7631058");
    assert_eq!(start["episode"]["season"], 3);
    assert_eq!(start["episode"]["number"], 1);
    assert_eq!(start["progress"], 12.35);
}

#[tokio::test]
async fn add_to_history_reports_what_trakt_added_not_what_was_sent() {
    let (base, _mock) = serve().await;
    let client = TraktClient::new(cfg(&base)).unwrap();
    let movie = |id: &str| TraktMedia {
        kind: TraktKind::Movie,
        imdb_id: id.into(),
        title: String::new(),
        year: None,
        at: None,
        plays: None,
    };
    let sent = [movie("tt1727587"), movie("tt0000111")];
    let added = client.add_to_history("tok", &sent).await.unwrap();
    assert_eq!(
        added,
        TraktAdded {
            movies: 1,
            shows: 0,
            episodes: 0,
            missing: vec![missing("tt0000111", None, None)],
        }
    );
    // Nothing to send: no request, nothing added.
    assert_eq!(
        client.add_to_history("tok", &[]).await.unwrap(),
        TraktAdded::default()
    );
}

#[tokio::test]
async fn sync_lists_reject_bad_pages_and_missing_episode_details() {
    let app = axum::Router::new()
        .route(
            "/bad",
            axum::routing::get(|| async { axum::Json(json!({})) }),
        )
        .route(
            "/short",
            axum::routing::get(|| async {
                (
                    [("x-pagination-item-count", "2")],
                    axum::Json(json!([{"show":{"ids":{"trakt":1}}}])),
                )
            }),
        )
        .route(
            "/pages",
            axum::routing::get(|uri: axum::http::Uri| async move {
                let items = if uri.query().unwrap_or("").contains("page=2") {
                    json!([])
                } else {
                    json!([{"show":{"ids":{"trakt":1}}}])
                };
                ([("x-pagination-page-count", "2")], axum::Json(items))
            }),
        )
        .route(
            "/empty",
            axum::routing::get(|| async { axum::Json(json!([])) }),
        );
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("local Trakt server");
    let client = TraktClient::new(cfg(&format!(
        "http://{}",
        socket.local_addr().expect("local Trakt server")
    )))
    .expect("local Trakt server");
    let task = tokio::spawn(async move {
        axum::serve(socket, app).await.expect("local Trakt server");
    });
    for path in ["/bad", "/short", "/pages"] {
        assert!(matches!(
            client.get_all_pages("test", path, &[]).await,
            Err(TraktError::IncompleteList)
        ));
    }
    assert_eq!(
        client
            .get_all_pages("test", "/empty", &[])
            .await
            .expect("local Trakt server"),
        json!([])
    );
    assert!(!valid_sync_item(
        "/sync/watched/shows",
        &json!({"show":{"ids":{"trakt":1}}})
    ));
    task.abort();
}

#[test]
fn episode_import_keeps_real_dates_and_missing_dates() {
    let history = parse_watched_shows_full(
        &json!([{"show":{"ids":{"imdb":"tt0000001"}},
        "seasons":[{"number":1,"episodes":[{"number":1,"last_watched_at":"2026-12-13T18:47:00.000Z"},{"number":2}]}]}]),
        &HashMap::new(),
    );
    assert_eq!(history.episode_dates.len(), 1);
    assert_eq!(
        history.episode_dates.get(&history.episodes[0]).copied(),
        parse_trakt_time("2026-12-13T18:47:00.000Z")
    );
}

#[tokio::test]
async fn watched_movies_reads_every_page_not_just_the_first() {
    let (base, mock) = serve().await;
    let client = TraktClient::new(cfg(&base)).unwrap();
    let movies = client.watched_movies("tok").await.unwrap();
    let ids: Vec<&str> = movies.iter().map(|m| m.imdb_id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "tt0000001",
            "tt0000002",
            "tt0000003",
            "tt0000004",
            "tt0000005"
        ]
    );
    // Three pages asked for, each with an explicit page number.
    let seen = mock.seen.lock().unwrap();
    let pages: Vec<&str> = seen
        .iter()
        .filter(|(p, ..)| p == "/sync/watched/movies")
        .map(|(.., q)| q["page"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(pages, ["1", "2", "3"]);
}

#[tokio::test]
async fn watched_episodes_match_a_show_listed_without_its_imdb_id_by_trakt_id() {
    let (base, mock) = serve().await;
    let client = TraktClient::new(cfg(&base)).unwrap();
    let local = vec![TraktEpisode {
        show_imdb_id: "tt0000777".into(),
        season: 1,
        episode: 1,
    }];
    let local_shows = vec![
        "tt0000777".to_owned(),
        "tt0000777".to_owned(),
        "tt0000555".to_owned(),
        "tt0000888".to_owned(),
    ];
    let remote = client
        .watched_episodes_for("tok", &local_shows)
        .await
        .unwrap();
    assert!(remote.contains(&local[0]), "{remote:?}");
    assert!(remote.contains(&TraktEpisode {
        show_imdb_id: "tt0000555".into(),
        season: 2,
        episode: 3,
    }));
    // Already on Trakt, so nothing is sent again.
    let (_, push) = plan_two_way_episodes(&local, &remote);
    assert!(push.is_empty(), "{push:?}");
    // Only shows missing from the list are looked up, each once.
    let mut looked_up: Vec<String> = mock
        .seen
        .lock()
        .unwrap()
        .iter()
        .filter(|(p, ..)| p == "/search/imdb")
        .filter_map(|(.., id)| id.as_str().map(str::to_owned))
        .collect();
    looked_up.sort_unstable();
    assert_eq!(looked_up, ["tt0000777", "tt0000888"]);
    // Without the lookup the snapshot show's episode is lost.
    let plain = client.watched_episodes("tok").await.unwrap();
    assert!(!plain.contains(&local[0]));
}

#[test]
fn parse_added_reads_watchlist_counts_and_tolerates_empty_bodies() {
    let v = json!({
        "added": { "movies": 2, "shows": 1, "seasons": 0, "episodes": 0 },
        "existing": { "movies": 3, "shows": 0, "seasons": 0, "episodes": 0 },
        "not_found": { "movies": [], "shows": [{ "ids": { "imdb": "tt0000222" } }] }
    });
    assert_eq!(
        parse_added(&v),
        TraktAdded {
            movies: 2,
            shows: 1,
            episodes: 0,
            missing: vec![missing("tt0000222", None, None)],
        }
    );
    assert_eq!(parse_added(&Value::Null), TraktAdded::default());
}

fn missing(imdb_id: &str, season: Option<u32>, episode: Option<u32>) -> TraktMissing {
    TraktMissing {
        imdb_id: imdb_id.into(),
        season,
        episode,
    }
}

/// Trakt's own API source: "A season or episode missing under a show echoes that
/// show once per miss, holding only that season or episode."
#[test]
fn parse_added_says_which_episodes_trakt_does_not_have() {
    let ids = json!({ "imdb": "tt0000222" });
    let v = json!({
        "added": { "movies": 0, "episodes": 2 },
        "not_found": {
            "movies": [],
            // A show Trakt doesn't know, echoed with what was sent for it.
            "shows": [{ "ids": { "imdb": "tt0000333" },
                        "seasons": [{ "number": 1, "episodes": [{ "number": 7 }] }] }],
            "seasons": [
                { "ids": ids, "seasons": [{ "number": 21 }] },
                { "ids": ids, "seasons": [{ "number": 22, "episodes": [{ "number": 1 }] }] },
                // Doesn't say which season: must not count as the whole show.
                { "ids": ids }
            ],
            "episodes": [
                { "ids": ids, "seasons": [{ "number": 2, "episodes": [{ "number": 1 }] }] },
                { "ids": ids, "seasons": [{ "number": 2, "episodes": [{ "number": 2 }] }] }
            ],
            "ids": [12345]
        }
    });
    let mut got = parse_added(&v).missing;
    got.sort();
    assert_eq!(
        got,
        [
            missing("tt0000222", Some(2), Some(1)),
            missing("tt0000222", Some(2), Some(2)),
            missing("tt0000222", Some(21), None),
            missing("tt0000222", Some(22), Some(1)),
            missing("tt0000333", Some(1), Some(7)),
        ]
    );
}

#[tokio::test]
async fn access_token_without_session_is_not_connected() {
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
    let acct = TraktAccount::new(cfg("http://127.0.0.1:9"), secrets).unwrap();
    assert!(matches!(
        acct.access_token().await,
        Err(TraktError::NotConnected)
    ));
}

#[test]
fn parses_watchlist_and_skips_entries_without_imdb() {
    let v: Value = serde_json::from_str(
        r#"[
          {"type":"movie","movie":{"title":"The Odyssey","year":2026,"ids":{"trakt":1,"imdb":"tt33764258"}}},
          {"type":"movie","movie":{"title":"No IMDb","year":2020,"ids":{"trakt":2,"imdb":null}}}
        ]"#,
    )
    .unwrap();
    let items = parse_media_list(&v, TraktKind::Movie);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].imdb_id, "tt33764258");
    assert_eq!(items[0].year, Some(2026));
    assert_eq!(items[0].at, None);
}

#[test]
fn media_lists_carry_trakts_dates() {
    // `/sync/watched/movies` and `/sync/watchlist/movies` entries (trimmed).
    let watched: Value = serde_json::from_str(
        r#"[{"plays":2,"last_watched_at":"2026-12-13T18:47:00.000Z","last_updated_at":"2026-12-13T18:47:00.000Z",
             "movie":{"title":"Sintel","year":2010,"ids":{"trakt":1,"imdb":"tt1727587"}}}]"#,
    )
    .unwrap();
    let listed: Value = serde_json::from_str(
        r#"[{"rank":1,"id":7,"listed_at":"2026-01-02T03:04:05.000Z","notes":null,"type":"movie",
             "movie":{"title":"Tears of Steel","year":2012,"ids":{"trakt":2,"imdb":"tt2285752"}}}]"#,
    )
    .unwrap();
    assert_eq!(
        parse_media_list(&watched, TraktKind::Movie)[0].at,
        parse_trakt_time("2026-12-13T18:47:00.000Z")
    );
    assert_eq!(
        parse_media_list(&listed, TraktKind::Movie)[0].at,
        parse_trakt_time("2026-01-02T03:04:05Z")
    );
}

fn titles(ids: &[&str]) -> Vec<TraktMedia> {
    ids.iter()
        .map(|id| TraktMedia {
            kind: TraktKind::Movie,
            imdb_id: (*id).into(),
            title: String::new(),
            year: None,
            at: None,
            plays: None,
        })
        .collect()
}

fn ids_of(items: &[TraktMedia]) -> Vec<&str> {
    items.iter().map(|m| m.imdb_id.as_str()).collect()
}

fn key_of(m: &TraktMedia) -> String {
    m.imdb_id.clone()
}

#[test]
fn a_title_removed_on_another_device_is_removed_here_not_sent_back() {
    // Last sync: both had tt1 and tt2. Since then another device removed tt2 on
    // Trakt and this device removed tt1; tt3 was added here, tt4 on Trakt.
    let synced: HashSet<String> = ["tt1", "tt2"].map(String::from).into();
    let local = titles(&["tt2", "tt3"]);
    let remote = titles(&["tt1", "tt4"]);
    let plan = plan_list(&local, &remote, Some(&synced), key_of);
    assert_eq!(ids_of(&plan.remove_local), ["tt2"]);
    assert_eq!(ids_of(&plan.remove_remote), ["tt1"]);
    assert_eq!(ids_of(&plan.push), ["tt3"]);
    assert_eq!(ids_of(&plan.import), ["tt4"]);
}

#[test]
fn first_sync_only_adds_on_both_sides() {
    let local = titles(&["tt2", "tt3"]);
    let remote = titles(&["tt1", "tt2"]);
    let plan = plan_list(&local, &remote, None, key_of);
    assert_eq!(ids_of(&plan.import), ["tt1"]);
    assert_eq!(ids_of(&plan.push), ["tt3"]);
    assert!(plan.remove_local.is_empty() && plan.remove_remote.is_empty());
}

#[test]
fn an_empty_library_here_never_empties_trakt() {
    let synced: HashSet<String> = ["tt1", "tt2"].map(String::from).into();
    let plan = plan_list(&[], &titles(&["tt1", "tt2"]), Some(&synced), key_of);
    assert!(plan.remove_remote.is_empty());
    // Imported back: held back but still remembered, they would all be removed
    // on Trakt by the first sync after a title is added here again.
    assert_eq!(ids_of(&plan.import), ["tt1", "tt2"]);
    let here: HashSet<String> = ids_of(&plan.import).into_iter().map(String::from).collect();
    let next = next_synced(["tt1", "tt2"].map(String::from), &here, Some(&synced));
    let plan = plan_list(
        &titles(&["tt1", "tt2", "tt3"]),
        &titles(&["tt1", "tt2"]),
        Some(&next),
        key_of,
    );
    assert!(plan.remove_remote.is_empty());
    assert_eq!(ids_of(&plan.push), ["tt3"]);
    // The other way round is allowed: the last title removed on another device.
    let plan = plan_list(&titles(&["tt1"]), &[], Some(&synced), key_of);
    assert_eq!(ids_of(&plan.remove_local), ["tt1"]);
    assert!(plan.push.is_empty());
}

#[test]
fn synced_keys_follow_trakt_and_keep_pending_removals() {
    let before: HashSet<String> = ["tt1", "tt2"].map(String::from).into();
    let here: HashSet<String> = ["tt3", "tt4"].map(String::from).into();
    // Trakt still has tt1 (removed here, removal under way) and tt3 (both
    // sides); tt4 was just sent and is remembered once Trakt lists it.
    let next = next_synced(
        ["tt1", "tt3", "tt5"].map(String::from),
        &here,
        Some(&before),
    );
    let want: HashSet<String> = ["tt1", "tt3"].map(String::from).into();
    assert_eq!(next, want);
    // A second sync, Trakt has caught up: tt1 is gone for good.
    let next = next_synced(["tt3", "tt4"].map(String::from), &here, Some(&next));
    assert_eq!(next, here);
}

#[test]
fn list_plan_retain_filters_every_part() {
    let synced: HashSet<String> = ["tt1", "tt2"].map(String::from).into();
    let mut plan = plan_list(
        &titles(&["tt2", "tt3"]),
        &titles(&["tt1", "tt4"]),
        Some(&synced),
        key_of,
    );
    plan.retain(|m| m.imdb_id == "tt3");
    assert_eq!(ids_of(&plan.push), ["tt3"]);
    assert!(
        plan.import.is_empty() && plan.remove_local.is_empty() && plan.remove_remote.is_empty()
    );
}

#[test]
fn two_way_plan_is_additive_by_kind_and_id() {
    let m = |k, id: &str| TraktMedia {
        kind: k,
        imdb_id: id.into(),
        title: id.into(),
        year: None,
        at: None,
        plays: None,
    };
    let local = [m(TraktKind::Movie, "tt1"), m(TraktKind::Show, "tt2")];
    let remote = [
        m(TraktKind::Movie, "tt1"),
        m(TraktKind::Movie, "tt3"),
        m(TraktKind::Movie, "tt2"),
    ];
    let (import, push) = plan_two_way(&local, &remote);
    // tt2 as a movie on Trakt ≠ tt2 as a show locally.
    assert_eq!(
        import,
        vec![m(TraktKind::Movie, "tt3"), m(TraktKind::Movie, "tt2")]
    );
    assert_eq!(push, vec![m(TraktKind::Show, "tt2")]);
}

#[test]
fn items_body_splits_movies_and_shows() {
    let b = items_body(&[
        TraktMedia {
            kind: TraktKind::Movie,
            imdb_id: "tt1".into(),
            title: String::new(),
            year: None,
            at: None,
            plays: None,
        },
        TraktMedia {
            kind: TraktKind::Show,
            imdb_id: "tt2".into(),
            title: String::new(),
            year: None,
            at: None,
            plays: None,
        },
    ]);
    assert_eq!(b["movies"][0]["ids"]["imdb"], "tt1");
    assert_eq!(b["shows"][0]["ids"]["imdb"], "tt2");
}

#[test]
fn config_requires_client_id_and_tokens_redact_debug() {
    assert!(TraktConfig::from_client_id("").is_none());
    assert!(TraktConfig::from_client_id("   ").is_none());
    let cfg = TraktConfig::from_client_id("  my-cid  ").unwrap();
    assert_eq!(cfg.client_id, "my-cid");
    assert_eq!(cfg.api_base, DEFAULT_API_BASE);
    assert_eq!(cfg.auth_base, DEFAULT_AUTH_BASE);

    let tokens = TraktTokens {
        access_token: "secret-access-tok".into(),
        refresh_token: "secret-refresh-tok".into(),
        expires_at: 12345,
        redirect_uri: Some(DESKTOP_REDIRECT_URI.into()),
    };
    let dbg = format!("{tokens:?}");
    assert!(!dbg.contains("secret-access-tok"));
    assert!(!dbg.contains("secret-refresh-tok"));
}

#[test]
fn watched_shows_parses_and_plans_two_way_episodes() {
    let v: Value = serde_json::from_str(
        r#"[
          {
            "show": { "ids": { "imdb": "tt7631058" } },
            "seasons": [
              { "number": 1, "episodes": [{ "number": 1 }, { "number": 2 }] },
              { "number": 2, "episodes": [{ "number": 1 }] }
            ]
          },
          {
            "show": { "ids": { "imdb": null } },
            "seasons": [{ "number": 1, "episodes": [{ "number": 1 }] }]
          }
        ]"#,
    )
    .unwrap();
    let remote = parse_watched_shows(&v);
    assert_eq!(remote.len(), 3);
    assert_eq!(remote[0].show_imdb_id, "tt7631058");
    assert_eq!((remote[2].season, remote[2].episode), (2, 1));

    let local = vec![
        TraktEpisode {
            show_imdb_id: "tt7631058".into(),
            season: 1,
            episode: 1,
        },
        TraktEpisode {
            show_imdb_id: "tt7631058".into(),
            season: 2,
            episode: 2,
        },
    ];
    let (import, push) = plan_two_way_episodes(&local, &remote);
    assert_eq!(import.len(), 2);
    assert_eq!(push.len(), 1);
    assert_eq!((push[0].season, push[0].episode), (2, 2));

    let body = episodes_body(&remote);
    assert_eq!(body["shows"][0]["ids"]["imdb"], "tt7631058");
    assert_eq!(body["shows"][0]["seasons"][0]["number"], 1);
    assert_eq!(body["shows"][0]["seasons"][0]["episodes"][1]["number"], 2);
}

#[tokio::test]
async fn device_sign_in_waits_for_approval_with_the_client_id_only() {
    let (base, mock) = serve().await;
    let secrets = Arc::new(MemorySecretStore::default());
    let acct = TraktAccount::new(cfg(&base), secrets.clone()).unwrap();

    let auth = acct.begin_device_auth().await.unwrap();
    assert_eq!(auth.user_code, "5055CC52");
    assert_eq!(auth.verification_url, "https://trakt.tv/activate");
    assert!(auth.is_live());
    assert!(!format!("{auth:?}").contains("dev_secret"));

    let name = acct.wait_device_auth(&auth).await.unwrap();
    assert_eq!(name, "phoenix_fan");
    assert!(acct.is_connected().await);
    let saved: TraktTokens =
        serde_json::from_str(&secrets.get(TOKENS_KEY).unwrap().unwrap()).unwrap();
    assert_eq!(saved.access_token, "acc_device");
    assert_eq!(saved.redirect_uri, None);

    let seen = mock.seen.lock().unwrap();
    let polls: Vec<_> = seen
        .iter()
        .filter(|(p, ..)| p == "/oauth/device/token")
        .collect();
    assert_eq!(polls.len(), 2, "one pending answer, then approved");
    for (_, key, _, body) in &polls {
        assert_eq!(key, "cid");
        assert_eq!(body["code"], "dev_secret");
        assert_eq!(body["client_id"], "cid");
        assert!(body.get("client_secret").is_none());
    }
}

#[tokio::test]
async fn device_sign_in_survives_a_dropped_connection_and_a_server_error() {
    let (base, _mock) = serve().await;
    let acct = TraktAccount::new(cfg(&base), Arc::new(MemorySecretStore::default())).unwrap();
    let mut auth = acct.begin_device_auth().await.unwrap();
    auth.device_code = "flaky_code".into();
    assert_eq!(acct.wait_device_auth(&auth).await.unwrap(), "phoenix_fan");
    assert!(acct.is_connected().await);
}

#[tokio::test]
async fn device_sign_in_gives_up_on_an_unknown_code() {
    let (base, _mock) = serve().await;
    let acct = TraktAccount::new(cfg(&base), Arc::new(MemorySecretStore::default())).unwrap();
    let mut auth = acct.begin_device_auth().await.unwrap();
    auth.device_code = "unknown_code".into();
    assert!(matches!(
        acct.wait_device_auth(&auth).await,
        Err(TraktError::Status { status: 404, .. })
    ));
}

#[tokio::test]
async fn device_sign_in_stops_when_the_code_is_denied() {
    let (base, _mock) = serve().await;
    let acct = TraktAccount::new(cfg(&base), Arc::new(MemorySecretStore::default())).unwrap();
    let mut auth = acct.begin_device_auth().await.unwrap();
    auth.device_code = "denied_code".into();
    assert!(matches!(
        acct.wait_device_auth(&auth).await,
        Err(TraktError::AuthDenied(_))
    ));
    assert!(!acct.is_connected().await);
}

#[tokio::test]
async fn watched_shows_asks_for_seasons_and_finds_fully_watched_shows() {
    let (base, mock) = serve().await;
    let client = TraktClient::new(cfg(&base)).unwrap();
    let shows = client.watched_shows_for("tok", &[]).await.unwrap();
    // The seasons are asked for: without them no episode would be found.
    let query = mock
        .seen
        .lock()
        .unwrap()
        .iter()
        .find(|(p, ..)| p == "/sync/watched/shows")
        .map(|(.., q)| q.as_str().unwrap_or_default().to_owned())
        .unwrap();
    assert!(query.contains("extended=progress"), "{query}");
    assert_eq!(
        shows.episodes,
        [TraktEpisode {
            show_imdb_id: "tt0000555".into(),
            season: 2,
            episode: 3,
        }]
    );
    assert_eq!(shows.shows.len(), 1);
    assert!(!shows.shows[0].fully_watched);
    assert!(shows.unresolved.is_empty());
}

#[tokio::test]
async fn shows_whose_lookup_failed_are_reported_unresolved() {
    let (base, _mock) = serve().await;
    let client = TraktClient::new(cfg(&base)).unwrap();
    // tt0000888: Trakt doesn't know it (resolved: no history); tt0000999: the
    // lookup fails, so a sync can't tell whether its history was removed.
    let shows = client
        .watched_shows_for(
            "tok",
            &["tt0000888".into(), "tt0000999".into(), "tt0000998".into()],
        )
        .await
        .unwrap();
    let want: HashSet<String> = ["tt0000999".to_owned(), "tt0000998".to_owned()].into();
    assert_eq!(shows.unresolved, want);
}

#[test]
fn parses_watched_shows_progress_fixture() {
    let v: Value = serde_json::from_str(include_str!(
        "../tests/fixtures/watched_shows_progress.json"
    ))
    .unwrap();
    let by_trakt_id = HashMap::from([(42, "tt0000777".to_owned())]);
    let parsed = parse_watched_shows_full(&v, &by_trakt_id);
    // Specials count as watched episodes but not toward "fully watched".
    assert_eq!(parsed.episodes.len(), 6);
    assert!(parsed.episodes.contains(&TraktEpisode {
        show_imdb_id: "tt0000555".into(),
        season: 0,
        episode: 1,
    }));
    let by_id: HashMap<&str, &TraktWatchedShow> = parsed
        .shows
        .iter()
        .map(|s| (s.media.imdb_id.as_str(), s))
        .collect();
    let full = by_id["tt0000555"];
    assert!(full.fully_watched);
    assert_eq!(full.media.kind, TraktKind::Show);
    assert_eq!(full.media.title, "Listed Show");
    assert_eq!(full.media.year, Some(2021));
    assert_eq!(
        full.last_watched_at,
        parse_trakt_time("2026-12-13T18:47:00Z")
    );
    assert!(!by_id["tt0000666"].fully_watched);
    // Matched by its Trakt id, though the snapshot has no IMDb id.
    assert!(by_id["tt0000777"].fully_watched);
    // Without the match, that show is skipped.
    assert_eq!(parse_watched_shows_full(&v, &HashMap::new()).shows.len(), 2);
}

#[test]
fn parses_trakt_times() {
    assert_eq!(parse_trakt_time("1970-01-01T00:00:00.000Z"), Some(0));
    assert_eq!(
        parse_trakt_time("2026-12-13T18:47:00.000Z"),
        Some(1_797_187_620)
    );
    assert_eq!(parse_trakt_time("2000-02-29T12:00:00Z"), Some(951_825_600));
    assert_eq!(parse_trakt_time("2026-12-13"), None);
    assert_eq!(parse_trakt_time("2026-13-01T00:00:00Z"), None);
    assert_eq!(parse_trakt_time("garbage"), None);
}

#[test]
fn watched_shows_plan_imports_finished_shows_and_never_marks_new_seasons() {
    let show = |id: &str| TraktMedia {
        kind: TraktKind::Show,
        imdb_id: id.into(),
        title: id.into(),
        year: None,
        at: None,
        plays: None,
    };
    let remote = |id: &str, full: bool, last: i64| TraktWatchedShow {
        media: show(id),
        fully_watched: full,
        last_watched_at: Some(last),
    };
    let t = 1_800_000_000;
    let remote_shows = [
        remote("tt_done_both", true, t),
        remote("tt_done_remote", true, t),
        remote("tt_partial_remote", false, t),
        // Marked here long ago, finished on Trakt; then a new season aired.
        remote("tt_new_season", false, t),
        remote("tt_marked_later", false, t),
    ];
    let local = [
        (show("tt_done_both"), t),
        (show("tt_new_season"), t - 30 * 86_400),
        (show("tt_marked_later"), t + 2 * 86_400),
        (show("tt_only_here"), t),
        // Marked here within a minute of Trakt's last watch: same mark.
        (show("tt_partial_remote"), t + 60),
    ];
    let (import, push) = plan_watched_shows(&local, &remote_shows);
    let imported: Vec<&str> = import.iter().map(|s| s.media.imdb_id.as_str()).collect();
    assert_eq!(imported, ["tt_done_remote"]);
    let pushed: Vec<&str> = push.iter().map(|m| m.imdb_id.as_str()).collect();
    assert_eq!(pushed, ["tt_marked_later", "tt_only_here"]);
}

#[tokio::test]
async fn marking_a_show_watched_adds_only_its_unwatched_aired_episodes() {
    let (base, mock) = serve().await;
    let client = TraktClient::new(cfg(&base)).unwrap();
    let show = |id: &str| TraktMedia {
        kind: TraktKind::Show,
        imdb_id: id.into(),
        title: String::new(),
        year: None,
        at: None,
        plays: None,
    };
    let added = client
        .add_show_to_history("tok", &show("tt0000666"))
        .await
        .unwrap();
    assert_eq!(added.episodes, 3);
    let sent = mock
        .seen
        .lock()
        .unwrap()
        .iter()
        .filter(|(p, ..)| p == "/sync/history")
        .map(|(.., b)| b.clone())
        .collect::<Vec<_>>();
    assert_eq!(sent.len(), 1);
    // S01E01 is already watched: sending it again would add a second play.
    assert_eq!(
        sent[0],
        json!({ "shows": [{ "ids": { "imdb": "tt0000666" }, "seasons": [
            { "number": 1, "episodes": [{ "number": 2 }] },
            { "number": 2, "episodes": [{ "number": 1 }, { "number": 2 }] }
        ] }] })
    );

    // A show Trakt doesn't know by IMDb id is sent as a show (reported not found).
    client
        .add_show_to_history("tok", &show("tt0000999"))
        .await
        .unwrap();
    let last = mock
        .seen
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|(p, ..)| p == "/sync/history")
        .map(|(.., b)| b.clone())
        .unwrap();
    assert_eq!(last["shows"][0]["ids"]["imdb"], "tt0000999");
    assert!(last["shows"][0].get("seasons").is_none());
}

#[tokio::test]
async fn large_history_adds_are_sent_in_chunks_and_counted_together() {
    let (base, mock) = serve().await;
    let client = TraktClient::new(cfg(&base)).unwrap();
    let movies: Vec<TraktMedia> = (0..250)
        .map(|i| TraktMedia {
            kind: TraktKind::Movie,
            imdb_id: format!("tt9{i:06}"),
            title: String::new(),
            year: None,
            at: None,
            plays: None,
        })
        .collect();
    let added = client.add_to_history("tok", &movies).await.unwrap();
    assert_eq!(added.movies, 250);
    let posts = mock
        .seen
        .lock()
        .unwrap()
        .iter()
        .filter(|(p, ..)| p == "/sync/history")
        .count();
    assert_eq!(posts, 3);
}

/// A Trakt that answers the first writes with the given status and
/// `Retry-After`, and then takes them. Counts what it was sent.
async fn busy(refusals: Vec<(u16, &'static str)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let left = Arc::new(Mutex::new(refusals));
    let writes = Arc::clone(&seen);
    let app = Router::new().fallback(move |uri: Uri| {
        let (writes, left) = (Arc::clone(&writes), Arc::clone(&left));
        async move {
            writes.lock().unwrap().push(uri.path().to_owned());
            let mut left = left.lock().unwrap();
            if left.is_empty() {
                return (StatusCode::CREATED, HeaderMap::new(), "{}".to_owned());
            }
            let (status, wait) = left.remove(0);
            let mut headers = HeaderMap::new();
            if !wait.is_empty() {
                headers.insert("retry-after", wait.parse().unwrap());
            }
            (
                StatusCode::from_u16(status).unwrap(),
                headers,
                String::new(),
            )
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), seen)
}

fn sintel() -> TraktMedia {
    TraktMedia {
        kind: TraktKind::Movie,
        imdb_id: "tt1727587".into(),
        title: "Sintel".into(),
        year: Some(2010),
        at: None,
        plays: None,
    }
}

#[tokio::test]
async fn a_write_that_trakt_refuses_for_now_is_sent_again() {
    let (base, seen) = busy(vec![(429, "0"), (429, "")]).await;
    let client = TraktClient::new(cfg(&base)).unwrap();
    client.add_to_watchlist("tok", &[sintel()]).await.unwrap();
    assert_eq!(seen.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn a_long_wait_or_another_failure_is_not_sent_again() {
    // Adding to the history again would count another play.
    for refusal in [(429, "3600"), (500, ""), (503, "1")] {
        let (base, seen) = busy(vec![refusal]).await;
        let client = TraktClient::new(cfg(&base)).unwrap();
        let answer = client.add_to_history("tok", &[sintel()]).await;
        assert!(
            matches!(answer, Err(TraktError::Status { status, .. }) if status == refusal.0),
            "{refusal:?}"
        );
        assert_eq!(seen.lock().unwrap().len(), 1, "{refusal:?}");
    }
    let (base, seen) = busy(vec![(429, "0"); 9]).await;
    let client = TraktClient::new(cfg(&base)).unwrap();
    assert!(client.add_to_history("tok", &[sintel()]).await.is_err());
    assert!(seen.lock().unwrap().len() <= 5, "not for ever");
}

#[tokio::test]
async fn writes_go_out_one_after_another_also_from_copies_of_the_client() {
    let (base, seen) = busy(Vec::new()).await;
    let gap = Duration::from_millis(80);
    let client = TraktClient::new(TraktConfig {
        write_gap: gap,
        ..cfg(&base)
    })
    .unwrap();
    let (other, one) = (client.clone(), [sintel()]);
    let start = Instant::now();
    let first = async {
        client.add_to_watchlist("tok", &one).await.unwrap();
        start.elapsed()
    };
    let (first, ..) = tokio::join!(
        first,
        async { client.add_to_history("tok", &one).await.unwrap() },
        async { other.remove_from_watchlist("tok", &one).await.unwrap() },
        async { other.remove_from_history("tok", &one).await.unwrap() },
    );
    assert!(start.elapsed() >= gap * 3);
    assert_eq!(seen.lock().unwrap().len(), 4);
    assert!(first < start.elapsed(), "a single write never waits");
}

/// Sends `write` a little after the ones before it.
async fn after<T>(ms: u64, write: impl Future<Output = T>) -> T {
    tokio::time::sleep(Duration::from_millis(ms)).await;
    write.await
}

#[tokio::test]
async fn a_write_refused_for_now_is_not_overtaken_by_the_one_that_takes_it_back() {
    // Both changes wait behind another write, and the first is refused twice.
    let (base, seen) = busy(vec![(201, ""), (429, "1"), (429, "0")]).await;
    let client = TraktClient::new(TraktConfig {
        write_gap: Duration::from_millis(100),
        ..cfg(&base)
    })
    .unwrap();
    let one = [sintel()];
    let (other, added, removed) = tokio::join!(
        client.add_to_history("tok", &one),
        after(20, client.add_to_watchlist("tok", &one)),
        after(40, client.remove_from_watchlist("tok", &one)),
    );
    assert!(other.is_ok() && added.is_ok() && removed.is_ok());
    let (add, remove) = ("/sync/watchlist", "/sync/watchlist/remove");
    assert_eq!(
        *seen.lock().unwrap(),
        ["/sync/history", add, add, add, remove]
    );
}

#[tokio::test]
async fn nothing_is_sent_before_trakt_wants_writes_again() {
    let (base, seen) = busy(vec![(429, "1")]).await;
    let client = TraktClient::new(cfg(&base)).unwrap();
    let one = [sintel()];
    let all = async {
        tokio::join!(
            client.add_to_watchlist("tok", &one),
            after(20, client.remove_from_history("tok", &one)),
        )
    };
    let sent_early = async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        seen.lock().unwrap().len()
    };
    let ((first, second), sent_early) = tokio::join!(all, sent_early);
    assert!(first.is_ok() && second.is_ok());
    assert_eq!(sent_early, 1);

    // Longer than anyone waits: the others aren't even tried.
    let (base, seen) = busy(vec![(429, "3600")]).await;
    let client = TraktClient::new(cfg(&base)).unwrap();
    for _ in 0..3 {
        let answer = client.add_to_watchlist("tok", &one).await;
        assert!(matches!(
            answer,
            Err(TraktError::Status { status: 429, .. })
        ));
    }
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_write_waits_for_the_answer_to_the_one_before() {
    let open = Arc::new(Mutex::new((0, 0)));
    let count = Arc::clone(&open);
    let app = Router::new().fallback(move || {
        let count = Arc::clone(&count);
        async move {
            let now = {
                let mut c = count.lock().unwrap();
                c.0 += 1;
                c.1 = c.0.max(c.1);
                c.0
            };
            tokio::time::sleep(Duration::from_millis(60)).await;
            count.lock().unwrap().0 -= 1;
            (StatusCode::CREATED, format!("{{\"n\":{now}}}"))
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = TraktClient::new(cfg(&base)).unwrap();
    let one = [sintel()];
    // One nobody waits for any more doesn't hold up the others.
    let gone = client.add_to_watchlist("tok", &one);
    let gone = tokio::time::timeout(Duration::from_millis(20), gone).await;
    assert!(gone.is_err());
    let (a, b, c) = tokio::join!(
        client.add_to_watchlist("tok", &one),
        client.add_to_watchlist("tok", &one),
        client.add_to_history("tok", &one),
    );
    assert!(a.is_ok() && b.is_ok() && c.is_ok());
    assert!(open.lock().unwrap().1 <= 2, "the abandoned one at most");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn changes_have_their_turn_in_the_order_they_were_made() {
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
    let acct = TraktAccount::new(cfg("http://127.0.0.1:9"), secrets).unwrap();
    for round in 0..50 {
        let first = acct.place_in_line();
        let done = Arc::new(Mutex::new(Vec::new()));
        // The tasks run in any order; every third gives up before its turn.
        let mut places: Vec<_> = (0..20).map(|n| (n, acct.place_in_line())).collect();
        if round % 2 == 0 {
            places.reverse();
        }
        let tasks: Vec<_> = places
            .into_iter()
            .map(|(n, place)| {
                let done = Arc::clone(&done);
                tokio::spawn(async move {
                    if n % 3 == 2 {
                        return drop(place);
                    }
                    let _turn = place.turn().await;
                    tokio::task::yield_now().await;
                    done.lock().unwrap().push(n);
                })
            })
            .collect();
        tokio::task::yield_now().await;
        assert!(done.lock().unwrap().is_empty(), "the first is not done yet");
        drop(first.turn().await);
        for task in tasks {
            task.await.unwrap();
        }
        let in_order: Vec<i32> = (0..20).filter(|n| n % 3 != 2).collect();
        assert_eq!(*done.lock().unwrap(), in_order, "round {round}");
    }
}

#[tokio::test]
async fn a_rejected_token_is_refreshed_once_and_the_call_retried() {
    let (base, mock) = serve().await;
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
    let revoked = TraktTokens {
        access_token: "revoked".into(),
        refresh_token: "refresh-me".into(),
        expires_at: now_unix() + 30 * 86_400,
        redirect_uri: None,
    };
    secrets
        .set(TOKENS_KEY, &serde_json::to_string(&revoked).unwrap())
        .unwrap();
    let acct = TraktAccount::new(cfg(&base), secrets.clone()).unwrap();
    let name = acct
        .with_token(|t| {
            let c = acct.client();
            async move { c.username(&t).await }
        })
        .await
        .unwrap();
    assert_eq!(name, "phoenix_fan");
    assert_eq!(acct.access_token().await.unwrap(), "acc_refreshed");
    let seen = mock.seen.lock().unwrap();
    assert_eq!(seen.iter().filter(|(p, ..)| p == "/oauth/token").count(), 1);
    assert_eq!(
        seen.iter().filter(|(p, ..)| p == "/users/settings").count(),
        2
    );
}

#[tokio::test]
async fn a_refused_refresh_token_ends_the_session() {
    let (base, _mock) = serve().await;
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
    let dead = TraktTokens {
        access_token: "old".into(),
        refresh_token: "dead".into(),
        expires_at: now_unix() + 60,
        redirect_uri: None,
    };
    secrets
        .set(TOKENS_KEY, &serde_json::to_string(&dead).unwrap())
        .unwrap();
    secrets.set(USERNAME_KEY, "phoenix_fan").unwrap();
    let acct = TraktAccount::new(cfg(&base), secrets.clone()).unwrap();
    assert!(matches!(
        acct.access_token().await,
        Err(TraktError::SessionExpired)
    ));
    assert!(!acct.is_connected().await);
    assert!(secrets.get(TOKENS_KEY).unwrap().is_none());
    assert!(acct.username().is_none());
}

#[test]
fn unwatched_progress_skips_completed_episodes_and_specials() {
    let v: Value =
        serde_json::from_str(include_str!("../tests/fixtures/show_progress_watched.json")).unwrap();
    let eps = parse_unwatched_progress(&v, "tt0000666");
    let pairs: Vec<(u32, u32)> = eps.iter().map(|e| (e.season, e.episode)).collect();
    assert_eq!(pairs, [(1, 2), (2, 1), (2, 2)]);
}

#[test]
fn parses_movie_and_episode_plays_without_treating_show_totals_as_rewatches() {
    let movies = parse_media_list(
        &json!([
            { "plays": 3, "last_watched_at": "2026-12-01T10:00:00.000Z", "movie": { "title": "Dune", "year": 2021, "ids": { "imdb": "tt1160419" } } },
            { "listed_at": "2026-12-01T10:00:00.000Z", "movie": { "title": "Alien", "year": 1979, "ids": { "imdb": "tt0078748" } } }
        ]),
        TraktKind::Movie,
    );
    assert_eq!(movies[0].plays, Some(3));
    assert_eq!(movies[1].plays, None);

    let shows = parse_watched_shows_full(
        &json!([
            {
                "plays": 25,
                "last_watched_at": "2026-12-10T10:00:00.000Z",
                "show": { "title": "Demo", "year": 2020, "aired_episodes": 2, "ids": { "imdb": "tt9990001" } },
                "seasons": [{
                    "number": 1,
                    "episodes": [
                        { "number": 1, "plays": 1, "last_watched_at": "2026-12-09T10:00:00.000Z" },
                        { "number": 2, "plays": 3, "last_watched_at": "2026-12-10T10:00:00.000Z" }
                    ]
                }]
            }
        ]),
        &HashMap::new(),
    );
    // Show-level plays (25) must NOT be copied to show media or episodes.
    assert_eq!(shows.shows[0].media.plays, None);
    let ep1 = TraktEpisode {
        show_imdb_id: "tt9990001".into(),
        season: 1,
        episode: 1,
    };
    let ep2 = TraktEpisode {
        show_imdb_id: "tt9990001".into(),
        season: 1,
        episode: 2,
    };
    assert_eq!(shows.episode_plays.get(&ep1), Some(&1));
    assert_eq!(shows.episode_plays.get(&ep2), Some(&3));
}
