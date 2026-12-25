//! The HTTP client every catalog request goes through.

use std::time::Duration;

/// How often an open connection is checked, and how long the answer may take.
/// Together shorter than one request may take, so a dead connection is found
/// before the request gives up. The answer gets five seconds because a stream
/// can keep the line busy.
const CHECK_EVERY: Duration = Duration::from_secs(5);
const CHECK_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest a request may take that sets no time of its own.
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// The client's settings.
///
/// All requests to a host share one HTTP/2 connection. When a TV or phone
/// sleeps with the app open, that connection can die without a word. Without
/// the checks every later request would wait on it and fail, for minutes.
pub(crate) fn client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .user_agent(concat!("PhoenixPlayer/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .timeout(REQUEST_TIMEOUT)
        .pool_idle_timeout(Duration::from_secs(60))
        .http2_keep_alive_interval(CHECK_EVERY)
        .http2_keep_alive_timeout(CHECK_TIMEOUT)
        .http2_keep_alive_while_idle(true)
        .tcp_nodelay(true)
        .gzip(true)
}

/// Whether a request failed because its connection broke, not because the host
/// can't be reached or answered with an error.
pub(crate) fn connection_lost(e: &reqwest::Error) -> bool {
    !e.is_connect() && !e.is_builder() && !e.is_status() && !e.is_redirect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// How long the first connection lives in [`start_forgetful`].
    const LIFE: Duration = Duration::from_millis(300);

    /// An HTTP/2 server whose first connection goes silent after [`LIFE`]
    /// without closing, as when a TV slept with the app open. Later ones work.
    /// Returns its address and how many connections it got.
    async fn start_forgetful() -> (String, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let connections = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&connections);
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let first = count.fetch_add(1, Ordering::SeqCst) == 0;
                tokio::spawn(async move {
                    let mut conn = h2::server::handshake(socket).await.unwrap();
                    let serve = async {
                        while let Some(Ok((_, mut respond))) = conn.accept().await {
                            let mut body = respond
                                .send_response(http::Response::new(()), false)
                                .unwrap();
                            body.send_data("{}".into(), true).unwrap();
                        }
                    };
                    if first {
                        let _ = tokio::time::timeout(LIFE, serve).await;
                        // The socket stays open; nothing is read or answered.
                        std::future::pending::<()>().await;
                    } else {
                        serve.await;
                    }
                });
            }
        });
        (base, connections)
    }

    /// One request the way the catalog sends them, without its cache.
    async fn get(http: &reqwest::Client, url: &str) -> Result<Arc<[u8]>, crate::CatalogError> {
        let cooldown = crate::cache::HostCooldown::default();
        crate::cinemeta::request_bytes(&cooldown, url, Some(Duration::from_secs(12)), || {
            http.get(url)
        })
        .await
    }

    #[tokio::test]
    async fn a_request_on_a_dead_connection_is_sent_again_on_a_new_one() {
        let (base, connections) = start_forgetful().await;
        let http = client_builder().http2_prior_knowledge().build().unwrap();
        get(&http, &format!("{base}/list")).await.unwrap();
        tokio::time::sleep(LIFE * 2).await;

        let answer = get(&http, &format!("{base}/collection")).await;

        assert_eq!(&*answer.unwrap(), b"{}");
        assert_eq!(connections.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_connection_that_died_while_idle_is_noticed_before_the_next_request() {
        let (base, connections) = start_forgetful().await;
        let http = client_builder().http2_prior_knowledge().build().unwrap();
        get(&http, &format!("{base}/list")).await.unwrap();
        tokio::time::sleep(CHECK_EVERY + CHECK_TIMEOUT + LIFE * 2).await;

        let started = std::time::Instant::now();
        get(&http, &format!("{base}/collection")).await.unwrap();

        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(connections.load(Ordering::SeqCst), 2);
    }
}
