//! The SearXNG provider.
//!
//! SearXNG's search API is `GET {base}/search?q=…&format=json`. Two things about
//! it are easy to get wrong and are handled explicitly here:
//!
//! * **JSON is not on by default.** `search.formats` in `settings.yml` ships as
//!   `[html]`, and an instance that has not added `json` answers **403**. Public
//!   instances usually leave it off on purpose, because JSON is a cheap way to
//!   use someone else's bandwidth.
//! * **Some instances answer 200 with an HTML anti-bot page.** A naive client
//!   calls `.json()`, throws, and reports "no results" — which looks like a
//!   working search with nothing to say. This client checks the content type and
//!   reports the truth instead.
//!
//! So: a timeout on every request, a content-type check before parsing, a shape
//! check after it, and a failure that says which of those it was. Anything the
//! endpoint returns is passed through untouched — no rewriting, no snippets
//! invented, no pages fetched to pad a thin result.

use std::time::{Duration, Instant};

use serde::Deserialize;

use super::{ProviderFailure, ProviderReport, ProviderState, WebResult};

/// The default timeout for one external query. A whole search must not wait on
/// a slow instance: the local index has already answered by then.
pub const DEFAULT_TIMEOUT_MS: u64 = 2_500;

#[derive(Debug)]
pub struct Searxng {
    base: String,
    client: reqwest::Client,
    timeout: Duration,
}

#[derive(Debug, Deserialize)]
struct ApiResponse {
    #[serde(default)]
    results: Vec<ApiResult>,
}

#[derive(Debug, Deserialize)]
struct ApiResult {
    #[serde(default)]
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    engine: String,
    #[serde(default)]
    engines: Vec<String>,
}

fn clean(base: &str) -> Option<String> {
    let trimmed = base.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    url::Url::parse(&with_scheme).ok().map(|_| with_scheme)
}

impl Searxng {
    /// `None` when no endpoint is configured — the shipped state.
    pub fn new(endpoint: Option<&str>, timeout_ms: u64) -> Option<Self> {
        let base = clean(endpoint?)?;
        let timeout = Duration::from_millis(timeout_ms.max(250));
        // A little headroom over the outer deadline: the outer `timeout` is the
        // authority (it reports a clean `Timeout`), and this one only stops a
        // half-open socket from lingering.
        let client = reqwest::Client::builder()
            .timeout(timeout + Duration::from_millis(250))
            .user_agent(crate::crawl::USER_AGENT)
            .build()
            .ok()?;
        Some(Searxng {
            base,
            client,
            timeout,
        })
    }

    /// What to call this provider in the page's status line.
    pub fn name(&self) -> &'static str {
        "searxng"
    }

    pub fn endpoint(&self) -> &str {
        &self.base
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Run one query. Never panics, never blocks longer than the timeout, and
    /// returns a report describing what happened even when there are no results.
    pub async fn search(
        &self,
        query: &str,
        page: usize,
        limit: usize,
    ) -> (Vec<WebResult>, ProviderReport) {
        let started = Instant::now();
        let outcome = tokio::time::timeout(self.timeout, self.run(query, page, limit)).await;
        let took_ms = (started.elapsed().as_secs_f64() * 1000.0 * 10.0).round() / 10.0;
        match outcome {
            Err(_elapsed) => (
                Vec::new(),
                ProviderReport {
                    provider: "searxng".to_string(),
                    state: ProviderState::Timeout,
                    results: 0,
                    took_ms,
                    detail: Some(ProviderFailure::Timeout.detail()),
                    engines: Vec::new(),
                },
            ),
            Ok(Ok(results)) => {
                let state = if results.is_empty() {
                    ProviderState::Empty
                } else {
                    ProviderState::Ok
                };
                let count = results.len();
                let engines = engines_in_use(&results);
                (
                    results,
                    ProviderReport {
                        provider: "searxng".to_string(),
                        state,
                        results: count,
                        took_ms,
                        detail: None,
                        engines,
                    },
                )
            }
            Ok(Err(failure)) => (
                Vec::new(),
                ProviderReport {
                    provider: "searxng".to_string(),
                    state: failure.state(),
                    results: 0,
                    took_ms,
                    detail: Some(failure.detail()),
                    engines: Vec::new(),
                },
            ),
        }
    }

    async fn run(
        &self,
        query: &str,
        page: usize,
        limit: usize,
    ) -> Result<Vec<WebResult>, ProviderFailure> {
        let response = self
            .client
            .get(format!("{}/search", self.base))
            .query(&[
                ("q", query),
                ("format", "json"),
                ("pageno", &page.max(1).to_string()),
                ("safesearch", "0"),
            ])
            .send()
            .await
            .map_err(|error| {
                // reqwest's own deadline expiring is a timeout, not a bad
                // endpoint — the difference matters in the status line.
                if error.is_timeout() {
                    ProviderFailure::Timeout
                } else {
                    ProviderFailure::Transport(error.to_string())
                }
            })?;

        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("unknown")
            .to_string();

        if !response.status().is_success() {
            return Err(ProviderFailure::Http {
                status,
                content_type,
            });
        }
        // A 200 with an HTML body is an anti-bot page, not a result set.
        if !content_type.contains("json") {
            return Err(ProviderFailure::NotJson {
                status,
                content_type,
            });
        }
        let body = response
            .text()
            .await
            .map_err(|error| ProviderFailure::Transport(error.to_string()))?;
        let parsed: ApiResponse = serde_json::from_str(&body)
            .map_err(|error| ProviderFailure::BadShape(format!("invalid JSON ({error})")))?;

        let mut results = Vec::new();
        for (index, item) in parsed.results.into_iter().enumerate() {
            if index >= limit.min(20) {
                break;
            }
            let url = item.url.trim().to_string();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                continue;
            }
            results.push(WebResult {
                title: if item.title.trim().is_empty() {
                    // Not invented: the address is the only true label left.
                    url.clone()
                } else {
                    item.title.trim().to_string()
                },
                snippet: item.content.trim().to_string(),
                engine: {
                    // SearXNG sends `engine` for one source and `engines` for
                    // several; both are shown, because attribution is the point.
                    let mut names: Vec<String> = Vec::new();
                    if !item.engine.trim().is_empty() {
                        names.push(item.engine.trim().to_string());
                    }
                    for engine in &item.engines {
                        let engine = engine.trim();
                        if !engine.is_empty() && !names.iter().any(|n| n == engine) {
                            names.push(engine.to_string());
                        }
                    }
                    if names.is_empty() {
                        // The protocol itself, when the instance does not say.
                        "searxng".to_string()
                    } else {
                        names.join(", ")
                    }
                },
                rank: results.len() + 1,
                url,
            });
        }
        Ok(results)
    }
}

/// Distinct engines present in a result set, in first-seen order, capped so the
/// status line stays a sentence.
fn engines_in_use(results: &[WebResult]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in results {
        for engine in item.engine.split(',') {
            let engine = engine.trim();
            if engine.is_empty() || engine == "searxng" {
                continue;
            }
            if !out.iter().any(|seen| seen == engine) {
                out.push(engine.to_string());
            }
            if out.len() >= 4 {
                return out;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_configured_by_default() {
        assert!(Searxng::new(None, DEFAULT_TIMEOUT_MS).is_none());
        assert!(Searxng::new(Some("   "), DEFAULT_TIMEOUT_MS).is_none());
    }

    #[test]
    fn a_bare_host_gets_a_scheme() {
        let provider = Searxng::new(Some("search.example.org"), DEFAULT_TIMEOUT_MS).unwrap();
        assert_eq!(provider.endpoint(), "https://search.example.org");
        let provider = Searxng::new(Some("http://127.0.0.1:8090/"), DEFAULT_TIMEOUT_MS).unwrap();
        assert_eq!(provider.endpoint(), "http://127.0.0.1:8090");
    }

    #[test]
    fn the_timeout_has_a_floor() {
        let provider = Searxng::new(Some("https://search.example.org"), 1).unwrap();
        assert!(provider.timeout() >= Duration::from_millis(250));
    }

    #[tokio::test]
    async fn a_refused_connection_is_a_failure_not_a_panic() {
        let provider = Searxng::new(Some("http://127.0.0.1:9"), 600).unwrap();
        let (results, report) = provider.search("rust", 1, 10).await;
        assert!(results.is_empty());
        assert!(matches!(
            report.state,
            ProviderState::Failed | ProviderState::Timeout
        ));
        assert!(report.detail.is_some());
    }
    /// Serve `body` with `status` for every request, on a port the OS picks.
    async fn mock(
        status: u16,
        content_type: &'static str,
        body: &'static str,
        delay: Option<Duration>,
    ) -> String {
        use axum::{routing::get, Router};
        let app = Router::new().route(
            "/search",
            get(move || async move {
                if let Some(delay) = delay {
                    tokio::time::sleep(delay).await;
                }
                (
                    axum::http::StatusCode::from_u16(status).unwrap(),
                    [(axum::http::header::CONTENT_TYPE, content_type)],
                    body,
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn json_results_are_parsed_with_their_engine() {
        let base = mock(
            200,
            "application/json",
            r#"{"results":[
                 {"url":"https://www.youtube.com/","title":"YouTube","content":"Home","engine":"google"},
                 {"url":"https://github.com/","title":"GitHub","content":"Where the world builds","engines":["bing","duckduckgo"]},
                 {"url":"","title":"no url at all"},
                 {"url":"https://en.wikipedia.org/wiki/Rust","title":"Rust","content":""}
               ]}"#,
            None,
        )
        .await;
        let provider = Searxng::new(Some(&base), 2000).unwrap();
        let (results, report) = provider.search("youtube", 1, 10).await;
        assert_eq!(report.state, ProviderState::Ok);
        // The entry without a URL is dropped; nothing is invented to replace it.
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].engine, "google");
        assert_eq!(results[1].engine, "bing, duckduckgo");
        assert_eq!(results[2].engine, "searxng");
        assert!(results[2].snippet.is_empty());
        assert_eq!(report.results, 3);
    }

    #[tokio::test]
    async fn json_turned_off_is_reported_as_403_with_the_reason() {
        let base = mock(
            403,
            "text/html",
            "<html><body>Format json not allowed</body></html>",
            None,
        )
        .await;
        let provider = Searxng::new(Some(&base), 2000).unwrap();
        let (results, report) = provider.search("youtube", 1, 10).await;
        assert!(results.is_empty());
        assert_eq!(report.state, ProviderState::Failed);
        let detail = report.detail.unwrap();
        assert!(detail.contains("403"), "detail was {detail}");
    }

    #[tokio::test]
    async fn an_html_body_with_status_200_is_not_treated_as_results() {
        // Public instances sometimes answer 200 with an anti-bot page. Parsing
        // that as JSON would either fail strangely or yield nonsense.
        let base = mock(
            200,
            "text/html; charset=utf-8",
            "<html><body>Please enable JavaScript and solve the challenge</body></html>",
            None,
        )
        .await;
        let provider = Searxng::new(Some(&base), 2000).unwrap();
        let (results, report) = provider.search("youtube", 1, 10).await;
        assert!(results.is_empty());
        assert_eq!(report.state, ProviderState::Failed);
        let detail = report.detail.unwrap();
        assert!(
            detail.contains("text/html") && detail.contains("instead of JSON"),
            "detail was {detail}"
        );
    }

    #[tokio::test]
    async fn a_limiter_429_is_a_failure_with_a_detail() {
        let base = mock(429, "text/html", "Too Many Requests", None).await;
        let provider = Searxng::new(Some(&base), 2000).unwrap();
        let (_, report) = provider.search("youtube", 1, 10).await;
        assert_eq!(report.state, ProviderState::Failed);
        assert!(report.detail.unwrap().contains("429"));
    }

    #[tokio::test]
    async fn a_slow_instance_times_out_instead_of_hanging_the_page() {
        let base = mock(200, "application/json", r#"{"results":[]}"#, Some(Duration::from_secs(5))).await;
        let provider = Searxng::new(Some(&base), 400).unwrap();
        let started = std::time::Instant::now();
        let (results, report) = provider.search("youtube", 1, 10).await;
        assert!(results.is_empty());
        assert_eq!(report.state, ProviderState::Timeout, "detail: {:?}", report.detail);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "search waited {:?}",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn an_empty_json_result_set_is_empty_not_ok() {
        let base = mock(200, "application/json", r#"{"results":[]}"#, None).await;
        let provider = Searxng::new(Some(&base), 2000).unwrap();
        let (results, report) = provider.search("zzz no such thing", 1, 10).await;
        assert!(results.is_empty());
        assert_eq!(report.state, ProviderState::Empty);
    }
}
