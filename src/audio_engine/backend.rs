//! One delivery session per reader. The scheduler owns concurrency and
//! cancellation. Neither HTTP library follows redirects or retries requests.
use super::*;
use hyper_tls::HttpsConnector;
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::{TokioExecutor, TokioTimer},
};
use std::time::Instant;

type Pool = Client<HttpsConnector<HttpConnector>, reqwest::Body>;
struct Session {
    client: Pool,
    opened: Instant,
    generation: u64,
}
impl Session {
    fn new() -> io::Result<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(3);
        let opened = Instant::now();
        let mut tcp = HttpConnector::new();
        tcp.enforce_http(false);
        tcp.set_connect_timeout(Some(Duration::from_secs(3)));
        let tls = native_tls::TlsConnector::new().map_err(|_| protocol("TLS initialization"))?;
        let connector = HttpsConnector::from((tcp, tls.into()));
        let client = Client::builder(TokioExecutor::new())
            .pool_timer(TokioTimer::new())
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(2)
            .http1_max_buf_size(65536)
            .retry_canceled_requests(false)
            .build(connector);
        crate::startup::measure("session_init_us", opened.elapsed().as_micros() as u64);
        Ok(Self {
            client,
            opened,
            generation: NEXT.fetch_add(1, Ordering::Relaxed),
        })
    }
}

#[derive(Clone)]
pub(super) struct Delivery(Inner);
#[derive(Clone)]
enum Inner {
    Native(reqwest::Client),
    Library(Arc<Session>),
}

/// Provider grants and renewal callbacks are specific to the original client.
/// Select once at open, never as recovery after an error.
pub fn direct_backend() -> &'static str {
    static MODE: OnceLock<&str> = OnceLock::new();
    MODE.get_or_init(|| match std::env::var("SONDLE_STREAM_BACKEND").as_deref() {
        Ok("native") => "native",
        _ => "library",
    })
}

impl Delivery {
    pub(super) fn open(url: &reqwest::Url, local: bool, direct: bool) -> io::Result<Self> {
        if !direct || direct_backend() == "native" {
            crate::startup::mark("backend_reqwest");
            crate::startup::measure("media_pool_id", 1 + u64::from(local));
            return scheduler::client(local).map(|c| Self(Inner::Native(c)));
        }
        // Cap dormant origins independent of the number of recordings.
        // Never retain paths, queries or credentials as pool keys.
        type Sessions = std::collections::VecDeque<(String, Arc<Session>)>;
        static SESSIONS: Mutex<Sessions> = Mutex::new(Sessions::new());
        let key = url.origin().ascii_serialization();
        let mut sessions = SESSIONS
            .lock()
            .map_err(|_| protocol("media pool unavailable"))?;
        let session = if let Some(i) = sessions.iter().position(|(k, _)| k == &key) {
            sessions.remove(i).unwrap().1
        } else {
            let session = Arc::new(Session::new()?);
            if sessions.len() >= 4 {
                sessions.pop_front();
            }
            session
        };
        sessions.push_back((key, session.clone()));
        drop(sessions);
        crate::startup::mark("backend_hyper");
        crate::startup::measure("media_pool_id", session.generation);
        crate::startup::measure(
            "media_session_age_ms",
            session.opened.elapsed().as_millis() as u64,
        );
        Ok(Self(Inner::Library(session)))
    }

    pub(super) async fn range(
        &self,
        url: &reqwest::Url,
        headers: &http::HeaderMap,
        span: (u64, u64),
        validator: Option<&http::HeaderValue>,
        remaining: Duration,
    ) -> io::Result<reqwest::Response> {
        let range = format!("bytes={}-{}", span.0, span.1);
        match &self.0 {
            Inner::Native(client) => {
                let mut req = client
                    .get(url.clone())
                    .timeout(remaining)
                    .headers(headers.clone())
                    .header(RANGE, range)
                    .header(ACCEPT_ENCODING, "identity");
                if let Some(tag) = validator {
                    req = req.header(IF_RANGE, tag.clone())
                }
                req.send().await.map_err(|e| {
                    if e.is_timeout() || e.is_connect() || e.is_request() {
                        crate::startup::mark(if e.is_timeout() {
                            "request_timeout"
                        } else {
                            "request_interrupted"
                        });
                        transient("transient media request failure")
                    } else {
                        protocol("media request failed")
                    }
                })
            }
            Inner::Library(session) => {
                if !headers.is_empty() {
                    return Err(protocol("unexpected grant on public input"));
                }
                let mut builder = http::Request::get(url.as_str())
                    .header(RANGE, range)
                    .header(ACCEPT_ENCODING, "identity")
                    .header(
                        http::header::USER_AGENT,
                        "Sondle (https://github.com/anurag-05-cmd/sondle)",
                    );
                if let Some(tag) = validator {
                    builder = builder.header(IF_RANGE, tag)
                }
                let request = builder
                    .body(reqwest::Body::default())
                    .map_err(|_| protocol("invalid range URI"))?;
                let response = tokio::time::timeout(
                    remaining.min(Duration::from_secs(4)),
                    session.client.request(request),
                )
                .await
                .map_err(|_| {
                    crate::startup::mark("request_timeout");
                    transient("header timeout")
                })?
                .map_err(|_| {
                    crate::startup::mark("request_interrupted");
                    transient("media request interrupted")
                })?;
                // Adapt only the body interface. Hyper owns the incoming stream.
                // No collection, redirect, cookie jar or decompression here.
                Ok(response.map(reqwest::Body::wrap).into())
            }
        }
    }
}
