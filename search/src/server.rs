//! HTTP layer: the search pages, the JSON API, suggestions, statistics and a
//! small favicon proxy (so result pages never load anything from a third
//! party directly).

use anyhow::Result;
use axum::{
    body::Body,
    extract::{Query, State},
    http::{header, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::get,
    Router,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::db::Store;
use crate::pages;
use crate::hybrid::{self, WebCache};
use crate::providers::health::ProviderHealth;
use crate::providers::searxng::Searxng;
use crate::search::{self, SearchOptions};

pub struct App {
    pub store: Arc<Mutex<Store>>,
    client: reqwest::Client,
    icons: Mutex<IconCache>,
    /// Answers already computed for the same words, keyed by the full query
    /// string. Typing, going back and forth, and the address bar's "does the
    /// index know this?" probe all repeat the same query; the index only changes
    /// when something crawls, so a short-lived copy is always correct.
    answers: Mutex<HashMap<String, (String, Instant)>>,
    /// The external provider, when one is configured. `None` is the shipped
    /// state and is not an error: XIRO then answers from its own index.
    searxng: Option<Arc<Searxng>>,
    /// Per-provider circuit breaker, shared by every request.
    health: Arc<ProviderHealth>,
    /// Short-lived copies of provider answers, bounded by count and TTL.
    web_cache: WebCache,
}

/// How many recent answers are kept, and for how long.
const ANSWER_CACHE: usize = 64;
const ANSWER_TTL: Duration = Duration::from_secs(120);

impl App {
    pub fn new(store: Store) -> Result<Self> {
        Self::with_provider(store, None)
    }

    /// Build the app with an optional external provider. The endpoint comes from
    /// `--searxng`, `XIRO_SEARXNG_URL` or `search/searxng.txt`; see
    /// docs/XIRO_SEARXNG.md.
    pub fn with_provider(store: Store, searxng: Option<Arc<Searxng>>) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent("XiroSearchBot/0.1 (+http://127.0.0.1:8720/about)")
            .timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::limited(4))
            .build()?;
        Ok(Self {
            store: Arc::new(Mutex::new(store)),
            client,
            icons: Mutex::new(IconCache::default()),
            answers: Mutex::new(HashMap::new()),
            searxng,
            web_cache: WebCache::default(),
            health: Arc::new(ProviderHealth::new("searxng")),
        })
    }
}

fn param<'a>(params: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    params.get(key).map(|s| s.trim()).filter(|s| !s.is_empty())
}

fn parse_time(value: &str) -> Option<i64> {
    // Accept YYYY-MM-DD or a raw Unix timestamp.
    if let Ok(ts) = value.parse::<i64>() {
        return Some(ts);
    }
    let parts: Vec<&str> = value.split(['-', '/']).collect();
    if parts.len() == 3 {
        let y: i32 = parts[0].parse().ok()?;
        let m: u32 = parts[1].parse().ok()?;
        let d: u32 = parts[2].parse().ok()?;
        if (1..=12).contains(&m) && (1..=31).contains(&d) {
            // Reuse the extractor's civil-date maths through a synthetic date.
            return crate::extract::parse_date(&format!("{y:04}-{m:02}-{d:02}"));
        }
    }
    None
}

fn options_from(params: &HashMap<String, String>) -> (String, String, SearchOptions) {
    let raw_query = param(params, "q").unwrap_or("").to_string();
    let kind = param(params, "type").unwrap_or("all").to_string();
    let opts = SearchOptions {
        page: param(params, "page")
            .and_then(|p| p.parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, 100),
        kind: match kind.as_str() {
            "images" | "videos" | "news" => Some(kind.clone()),
            _ => None,
        },
        site: param(params, "site").map(|s| s.to_string()),
        from: param(params, "from").and_then(parse_time),
        to: param(params, "to").and_then(parse_time),
        ..Default::default()
    };
    (raw_query, kind, opts)
}

async fn index(State(app): State<Arc<App>>) -> Response {
    let (stats, recent) = {
        let store = app.store.lock().unwrap();
        let _ = store.ensure_vocab();
        (
            store.stats().unwrap_or(crate::db::Stats {
                documents: 0,
                hosts: 0,
                words: 0,
                links: 0,
                news_pages: 0,
                pages_with_images: 0,
                pages_with_video: 0,
                vocabulary: 0,
                last_crawl: None,
            }),
            store.recent_queries(8).unwrap_or_default(),
        )
    };
    Html(pages::home(&stats, &recent)).into_response()
}

async fn search_page(
    State(app): State<Arc<App>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let (raw_query, kind, opts) = options_from(&params);
    if raw_query.is_empty() {
        return axum::response::Redirect::to("/").into_response();
    }
    {
        let store = Arc::clone(&app.store);
        let _ = tokio::task::spawn_blocking(move || {
            let guard = store.lock().unwrap_or_else(|p| p.into_inner());
            let _ = guard.ensure_vocab();
        })
        .await;
    }
    // Local index and external provider run together; the local answer is used
    // The page does not wait on the provider: the index answers in a few
    // milliseconds and the web block arrives through `/api/web` behind it.
    let (response, web) = hybrid::search_for_page(
        &app.store,
        &raw_query,
        &opts,
        app.searxng.clone(),
        &app.web_cache,
        &app.health,
    )
    .await;
    if let Ok(mut store) = app.store.lock() {
        let _ = store.log_query(&raw_query);
    }
    let kind = kind;
    Html(pages::results_page(&response, &kind, web.as_ref())).into_response()
}

/// The web half of a result page, fetched by the page itself after it renders.
///
/// Returns an HTML fragment, not JSON: the block is rendered by exactly the
/// same builder the page uses, so the two can never drift apart. When no
/// provider is configured this is never called — the page already says so.
async fn api_web(
    State(app): State<Arc<App>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let raw = params.get("q").cloned().unwrap_or_default();
    let raw = raw.trim().to_string();
    if raw.is_empty() || app.searxng.is_none() {
        return (StatusCode::NO_CONTENT, "").into_response();
    }
    let opts = SearchOptions::default();

    // The local results are needed only to suppress pages the index already
    // shows; they are cheap (a few milliseconds) and do not go out again.
    let local = {
        let store = Arc::clone(&app.store);
        let raw = raw.clone();
        tokio::task::spawn_blocking(move || {
            let guard = store.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            search::search(&guard, &raw, &opts)
        })
        .await
    };
    let local_urls: Vec<String> = match local {
        Ok(Ok(response)) => response.results.iter().map(|r| r.url.clone()).collect(),
        // Without them the fragment can still be shown: only de-duplication is
        // weaker, and duplicates are better than an empty section.
        _ => Vec::new(),
    };

    let (results, report, cached) = hybrid::fetch_web(
        app.searxng.clone(),
        &app.web_cache,
        &app.health,
        &raw,
    )
    .await;
    let section = hybrid::section_for(&report, results, cached, &local_urls);
    Html(pages::web_section_html(&section)).into_response()
}

/// The XIRO mark, straight from the brand file (see tools/brand/make-icons.py).
const XIRO_MARK: &[u8] = include_bytes!("../assets/xiro-mark-128.png");

/// Favicons, bounded by both count and bytes.
///
/// The previous cache cleared itself at 2 000 entries with no byte limit, so a
/// long session full of sites with large icons could hold most of a gigabyte in
/// the search service. This one keeps the most recent few hundred icons inside a
/// fixed byte budget and drops the oldest first.
#[derive(Default)]
struct IconCache {
    entries: HashMap<String, (Vec<u8>, String, Instant)>,
    bytes: usize,
}

const ICON_ENTRIES: usize = 400;
const ICON_BYTES: usize = 24 * 1024 * 1024;
const ICON_TTL: Duration = Duration::from_secs(86_400);

impl IconCache {
    fn get(&mut self, key: &str) -> Option<(Vec<u8>, String)> {
        match self.entries.get(key) {
            Some((bytes, kind, at)) if at.elapsed() < ICON_TTL => Some((bytes.clone(), kind.clone())),
            Some(_) => {
                if let Some((bytes, _, _)) = self.entries.remove(key) {
                    self.bytes = self.bytes.saturating_sub(bytes.len());
                }
                None
            }
            None => None,
        }
    }

    fn put(&mut self, key: String, bytes: Vec<u8>, kind: String) {
        if let Some((old, _, _)) = self.entries.remove(&key) {
            self.bytes = self.bytes.saturating_sub(old.len());
        }
        self.bytes += bytes.len();
        self.entries.insert(key, (bytes, kind, Instant::now()));
        // Oldest first, and never over either budget.
        while self.entries.len() > ICON_ENTRIES || self.bytes > ICON_BYTES {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, _, at))| *at)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some((dropped, _, _)) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(dropped.len());
            }
        }
    }
}

/// A stored answer, if it is still fresh.
fn cached_answer(app: &Arc<App>, key: &str) -> Option<String> {
    let mut answers = app.answers.lock().ok()?;
    match answers.get(key) {
        Some((body, at)) if at.elapsed() < ANSWER_TTL => Some(body.clone()),
        Some(_) => {
            answers.remove(key);
            None
        }
        None => None,
    }
}

/// Stores an answer, dropping the oldest entries when the cache is full.
fn remember_answer(app: &Arc<App>, key: String, body: &str) {
    let Ok(mut answers) = app.answers.lock() else { return };
    if answers.len() >= ANSWER_CACHE {
        let now = Instant::now();
        answers.retain(|_, (_, at)| now.saturating_duration_since(*at) < ANSWER_TTL);
        if answers.len() >= ANSWER_CACHE {
            // Still full of fresh entries: drop an arbitrary one rather than
            // growing without a bound.
            if let Some(first) = answers.keys().next().cloned() {
                answers.remove(&first);
            }
        }
    }
    answers.insert(key, (body.to_string(), Instant::now()));
}

async fn api_search(
    State(app): State<Arc<App>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let (raw_query, _, opts) = options_from(&params);
    if raw_query.is_empty() {
        return json(StatusCode::BAD_REQUEST, serde_json::json!({"error": "missing q"}));
    }
    let key = format!("{}|{:?}|{:?}|{:?}|{}", raw_query, opts.kind, opts.site, opts.page, params.get("q").is_some());
    if let Some(body) = cached_answer(&app, &key) {
        return json(StatusCode::OK, serde_json::from_str(&body).unwrap_or_default());
    }
    let outcome = hybrid::search(
        &app.store,
        &raw_query,
        &opts,
        app.searxng.clone(),
        &app.web_cache,
        &app.health,
    )
    .await;
    if let Ok(mut store) = app.store.lock() {
        let _ = store.log_query(&raw_query);
    }
    let mut value = serde_json::to_value(&outcome.local).unwrap_or_default();
    if let (Some(section), Some(object)) = (&outcome.web, value.as_object_mut()) {
        object.insert("web".to_string(), serde_json::to_value(section).unwrap_or_default());
    }
    // Only a purely local answer is safe to cache: an external answer must not
    // outlive its own provider cache.
    if app.searxng.is_none() {
        remember_answer(&app, key, &value.to_string());
    }
    json(StatusCode::OK, value)
}

async fn api_suggest(
    State(app): State<Arc<App>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let prefix = param(&params, "q").unwrap_or("");
    if prefix.is_empty() {
        return json(StatusCode::OK, serde_json::json!({"suggestions": []}));
    }
    let suggestions = {
        let store = app.store.lock().unwrap();
        let _ = store.ensure_vocab();
        search::suggest(&store, prefix, 8).unwrap_or_default()
    };
    json(
        StatusCode::OK,
        serde_json::json!({"query": prefix, "suggestions": suggestions}),
    )
}

async fn api_stats(State(app): State<Arc<App>>) -> Response {
    let stats = {
        let store = app.store.lock().unwrap();
        let _ = store.ensure_vocab();
        store.stats().unwrap_or(crate::db::Stats {
            documents: 0,
            hosts: 0,
            words: 0,
            links: 0,
            news_pages: 0,
            pages_with_images: 0,
            pages_with_video: 0,
            vocabulary: 0,
            last_crawl: None,
        })
    };
    // The provider block is additive: existing clients read the index fields and
    // ignore this. It is the monitoring surface for the breaker — what any
    // uptime check or dashboard needs to tell "index fine, provider paused" from
    // "the whole service is down".
    let mut body = serde_json::to_value(stats).unwrap_or_default();
    if let Some(map) = body.as_object_mut() {
        map.insert(
            "provider".to_string(),
            serde_json::json!({
                "name": app.health.name(),
                "configured": app.searxng.is_some(),
                "url": app.searxng.as_ref().map(|p| p.endpoint().to_string()),
                "health": app.health.snapshot(),
            }),
        );
    }
    json(StatusCode::OK, body)
}

async fn about(State(app): State<Arc<App>>) -> Response {
    let (stats, hosts) = {
        let store = app.store.lock().unwrap();
        let _ = store.ensure_vocab();
        (
            store.stats().unwrap_or(crate::db::Stats {
                documents: 0,
                hosts: 0,
                words: 0,
                links: 0,
                news_pages: 0,
                pages_with_images: 0,
                pages_with_video: 0,
                vocabulary: 0,
                last_crawl: None,
            }),
            store.top_hosts(40).unwrap_or_default(),
        )
    };
    Html(pages::about(&stats, &hosts)).into_response()
}

fn json(status: StatusCode, value: serde_json::Value) -> Response {
    let body = serde_json::to_string(&value).unwrap_or_else(|_| "{}".to_string());
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn svg_avatar(host: &str) -> Vec<u8> {
    let letter = host
        .trim_start_matches("www.")
        .chars()
        .next()
        .unwrap_or('?')
        .to_ascii_uppercase();
    let hash = crate::text::fnv1a(host);
    let palette = ["#ff3b52", "#7c5cff", "#12b886", "#f08c00", "#1c7ed6", "#e64980"];
    let colour = palette[(hash % palette.len() as u64) as usize];
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64">
<rect width="64" height="64" rx="16" fill="{colour}"/>
<text x="32" y="43" font-family="Segoe UI,Arial,sans-serif" font-size="34" font-weight="700"
 text-anchor="middle" fill="#ffffff">{letter}</text></svg>"##
    )
    .into_bytes()
}

async fn favicon(
    State(app): State<Arc<App>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let target = param(&params, "u").unwrap_or("").to_string();
    // XIRO's own icon for the search pages, served from the real brand asset
    // rather than a drawn stand-in.
    if target.is_empty() || target == "xiro" {
        return image_response(XIRO_MARK.to_vec(), "image/png");
    }
    let host = url::Url::parse(&target)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .unwrap_or_else(|| target.clone());

    if let Some((bytes, kind)) = app.icons.lock().unwrap().get(&target) {
        return image_response(bytes, &kind);
    }

    let fetched = match app.client.get(&target).send().await {
        Ok(response) if response.status().is_success() => {
            let content_type = response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("image/png")
                .to_string();
            if content_type.starts_with("image/") || content_type.contains("octet-stream") {
                response.bytes().await.ok().filter(|b| b.len() < 512 * 1024).map(|b| {
                    let kind = if content_type.contains("octet-stream") {
                        "image/x-icon".to_string()
                    } else {
                        content_type
                    };
                    (b.to_vec(), kind)
                })
            } else {
                None
            }
        }
        _ => None,
    };

    match fetched {
        Some((bytes, kind)) => {
            app.icons.lock().unwrap().put(target, bytes.clone(), kind.clone());
            image_response(bytes, &kind)
        }
        None => image_response(svg_avatar(&host), "image/svg+xml"),
    }
}

fn image_response(bytes: Vec<u8>, content_type: &str) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "public, max-age=604800")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn robots() -> Response {
    let body = "User-agent: *\nDisallow: /api/\nAllow: /\n";
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn opensearch() -> Response {
    let body = r#"<?xml version="1.0" encoding="UTF-8"?>
<OpenSearchDescription xmlns="http://a9.com/-/spec/opensearch/1.1/">
<ShortName>XIRO Search</ShortName>
<Description>XIRO's own web index</Description>
<InputEncoding>UTF-8</InputEncoding>
<Url type="text/html" method="get" template="http://127.0.0.1:8720/search?q={searchTerms}"/>
</OpenSearchDescription>"#;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/opensearchdescription+xml")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn healthz(State(app): State<Arc<App>>) -> Response {
    let docs = {
        let store = app.store.lock().unwrap();
        store.count_docs().unwrap_or(0)
    };
    json(StatusCode::OK, serde_json::json!({"ok": true, "documents": docs}))
}

async fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Html(pages::error_page(404, "That page is not part of XIRO Search.")),
    )
        .into_response()
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/search", get(search_page))
        .route("/api/search", get(api_search))
        .route("/api/web", get(api_web))
        .route("/api/suggest", get(api_suggest))
        .route("/api/stats", get(api_stats))
        .route("/about", get(about))
        .route("/favicon", get(favicon))
        .route("/favicon.ico", get(favicon))
        .route("/robots.txt", get(robots))
        .route("/opensearch.xml", get(opensearch))
        .route("/healthz", get(healthz))
        .fallback(not_found)
        .with_state(app)
}

pub async fn serve(app: Arc<App>, addr: std::net::SocketAddr) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("XIRO Search listening on http://{addr}");
    axum::serve(listener, router(app)).await?;
    Ok(())
}

#[allow(dead_code)]
fn _assert_headers() {
    let _ = HeaderValue::from_static("text/html");
}
