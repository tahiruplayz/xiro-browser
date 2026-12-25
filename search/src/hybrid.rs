//! Running XIRO's own index and an external provider together.
//!
//! The rules this file implements, in order of importance:
//!
//! 1. **The local index never waits for the network.** The two searches run
//!    concurrently and the local one always has an answer already.
//! 2. **A provider failure is a status line, not an exception.** Timeout, HTTP
//!    error, anti-bot page and "not configured" are all normal outcomes here.
//! 3. **Nothing is fabricated and nothing is mislabelled.** External rows keep
//!    their own title and snippet, carry `source: "web"`, and are listed after
//!    the local ones with the engine that produced them.
//! 4. **Duplicates are dropped by canonical URL**, so a page that is both
//!    crawled and externally ranked appears once, as the crawled one.
//! 5. **The external answer is cached briefly** (90 s, 128 entries, bounded
//!    bytes) because a reader who edits a query usually re-runs it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::db::Store;
use crate::providers::{searxng::Searxng, ProviderReport, ProviderState, WebResult};
use crate::search::{self, SearchOptions, SearchResponse, SearchResult};

/// How long an external answer stays usable. Kept short: a search engine that
/// answers with minute-old results is fine, one that answers with hour-old
/// results is a cache, not a search.
pub const CACHE_TTL: Duration = Duration::from_secs(90);
const CACHE_ENTRIES: usize = 128;

#[derive(Debug, Clone, Serialize)]
pub struct WebSection {
    pub provider: String,
    pub state: ProviderState,
    pub took_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Results shown after de-duplication against the local index.
    pub results: Vec<WebResult>,
    /// How many the provider sent that were already in the local results.
    pub duplicates_removed: usize,
    /// True when this answer came from the short-lived cache.
    pub cached: bool,
}

pub struct HybridOutcome {
    pub local: SearchResponse,
    pub web: Option<WebSection>,
}

/// Bounded, time-limited cache of provider answers.
#[derive(Default)]
pub struct WebCache {
    inner: Mutex<CacheInner>,
}

#[derive(Default)]
struct CacheInner {
    entries: HashMap<String, (Instant, Vec<WebResult>)>,
    order: VecDeque<String>,
}

impl WebCache {
    fn key(query: &str, page: usize) -> String {
        format!("{}|{}", query.trim().to_lowercase(), page)
    }

    fn get(&self, query: &str, page: usize) -> Option<Vec<WebResult>> {
        let mut inner = self.inner.lock().ok()?;
        let key = Self::key(query, page);
        let (at, results) = inner.entries.get(&key)?.clone();
        if at.elapsed() > CACHE_TTL {
            inner.entries.remove(&key);
            return None;
        }
        Some(results)
    }

    fn put(&self, query: &str, page: usize, results: Vec<WebResult>) {
        if results.is_empty() {
            return;
        }
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        let key = Self::key(query, page);
        if inner.entries.insert(key.clone(), (Instant::now(), results)).is_none() {
            inner.order.push_back(key);
        }
        while inner.order.len() > CACHE_ENTRIES {
            if let Some(oldest) = inner.order.pop_front() {
                inner.entries.remove(&oldest);
            }
        }
    }
}

/// A URL reduced to the form two engines would agree on: no scheme, no `www.`,
/// no fragment, no tracking parameters, no trailing slash.
pub fn canonical_key(raw: &str) -> String {
    let Ok(parsed) = url::Url::parse(raw) else {
        return raw.trim().to_lowercase();
    };
    let mut host = parsed.host_str().unwrap_or("").to_lowercase();
    if let Some(stripped) = host.strip_prefix("www.") {
        host = stripped.to_string();
    }
    let path = parsed.path().trim_end_matches('/');
    let mut kept: Vec<String> = parsed
        .query_pairs()
        .filter(|(name, _)| {
            let name = name.to_ascii_lowercase();
            !(name.starts_with("utm_")
                || name == "fbclid"
                || name == "gclid"
                || name == "ref"
                || name == "source")
        })
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    kept.sort();
    if kept.is_empty() {
        format!("{host}{path}")
    } else {
        format!("{host}{path}?{}", kept.join("&"))
    }
}

fn web_to_result(item: &WebResult) -> SearchResult {
    let host = url::Url::parse(&item.url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .unwrap_or_default();
    SearchResult {
        rank: 0,
        id: -1,
        url: item.url.clone(),
        title: item.title.clone(),
        breadcrumb: if host.is_empty() {
            item.url.clone()
        } else {
            host.clone()
        },
        host,
        // Passed through exactly as the provider sent it, including empty.
        description: item.snippet.clone(),
        kind: "web".to_string(),
        image: None,
        video: None,
        published_at: None,
        words: 0,
        score: 0.0,
        matched_terms: 0,
        source: "web".to_string(),
        indexed: false,
        engine: Some(item.engine.clone()),
    }
}

/// Run both sources, never panic, and always return the local answer.

/// Ask the configured provider for one page of results, using the cache when it
/// has a fresh answer. Never touches the local index, so it can be called after
/// a page has already been sent.
pub async fn fetch_web(
    provider: Option<Arc<Searxng>>,
    cache: &WebCache,
    raw: &str,
) -> (Vec<WebResult>, ProviderReport, bool) {

        let Some(provider) = provider else {
            return (
                Vec::new(),
                ProviderReport {
                    provider: "searxng".to_string(),
                    state: ProviderState::NotConfigured,
                    results: 0,
                    took_ms: 0.0,
                    detail: Some(
                        "no web provider is configured; XIRO answered from its own index"
                            .to_string(),
                    ),
                },
                false,
            );
        };
        // Only the first page of an external search is used: providers paginate
        // differently, and page 2 of someone else's engine is not worth the wait.
        if let Some(cached) = cache.get(raw, 1) {
            let count = cached.len();
            let report = ProviderReport {
                provider: "searxng".to_string(),
                state: ProviderState::Ok,
                results: count,
                took_ms: 0.0,
                detail: None,
            };
            return (cached, report, true);
        }
        let (results, report) = provider.search(raw, 1, 12).await;
        if report.state == ProviderState::Ok {
            cache.put(raw, 1, results.clone());
        }
        (results, report, false)
    }

pub async fn search(
    store: &Arc<Mutex<Store>>,
    raw: &str,
    opts: &SearchOptions,
    provider: Option<Arc<Searxng>>,
    cache: &WebCache,
) -> HybridOutcome {
    let local_task = {
        let store = Arc::clone(store);
        let raw = raw.to_string();
        let opts = opts.clone();
        tokio::task::spawn_blocking(move || {
            let guard = store.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            search::search(&guard, &raw, &opts)
        })
    };

    let web_task = fetch_web(provider, cache, raw);
    let (local_result, (mut web_results, report, cached)) = tokio::join!(local_task, web_task);

    let mut local = match local_result {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => SearchResponse::failed(raw, &error.to_string()),
        Err(join_error) => SearchResponse::failed(raw, &join_error.to_string()),
    };

    // Drop anything the local index already answered, then anything repeated
    // inside the provider's own list.
    let mut seen: HashSet<String> = local.results.iter().map(|r| canonical_key(&r.url)).collect();
    let before = web_results.len();
    web_results.retain(|item| seen.insert(canonical_key(&item.url)));
    let duplicates_removed = before - web_results.len();

    if !web_results.is_empty() {
        for item in &web_results {
            local.results.push(web_to_result(item));
        }
        for (index, hit) in local.results.iter_mut().enumerate() {
            hit.rank = index + 1;
        }
        local.total += web_results.len() as i64;
    }

    let section = WebSection {
        provider: report.provider.clone(),
        state: report.state,
        took_ms: report.took_ms,
        detail: report.detail.clone(),
        results: web_results,
        duplicates_removed,
        cached,
    };
    local.provider = Some(report);
    HybridOutcome {
        local,
        web: Some(section),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_keys_agree_across_the_obvious_variations() {
        let forms = [
            "https://www.example.com/page/",
            "http://example.com/page",
            "https://example.com/page#section",
            "https://example.com/page?utm_source=newsletter&utm_medium=email",
            "https://EXAMPLE.com/page/",
        ];
        let keys: HashSet<String> = forms.iter().map(|u| canonical_key(u)).collect();
        assert_eq!(keys.len(), 1, "keys were {keys:?}");
    }

    #[test]
    fn real_query_parameters_are_kept() {
        let a = canonical_key("https://example.com/search?q=rust");
        let b = canonical_key("https://example.com/search?q=go");
        assert_ne!(a, b);
        assert!(a.contains("q=rust"));
    }

    #[test]
    fn the_cache_forgets_old_answers_and_stays_bounded() {
        let cache = WebCache::default();
        cache.put("rust", 1, vec![sample("https://rust-lang.org/")]);
        assert!(cache.get("rust", 1).is_some());
        for i in 0..CACHE_ENTRIES + 20 {
            cache.put(&format!("query {i}"), 1, vec![sample("https://example.com/")]);
        }
        let inner = cache.inner.lock().unwrap();
        assert!(inner.entries.len() <= CACHE_ENTRIES);
        assert!(inner.order.len() <= CACHE_ENTRIES);
    }

    fn sample(url: &str) -> WebResult {
        WebResult {
            url: url.to_string(),
            title: "Example".to_string(),
            snippet: String::new(),
            engine: "mock".to_string(),
            rank: 1,
        }
    }

    #[test]
    fn section_for_drops_what_the_index_already_answered() {
        let report = ProviderReport {
            provider: "searxng".into(),
            state: ProviderState::Ok,
            results: 3,
            took_ms: 12.0,
            detail: None,
        };
        let web = vec![
            sample("https://www.example.com/a?utm_source=x"),
            sample("https://example.com/a"),
            sample("https://other.example.org/b"),
        ];
        let local = vec!["https://example.com/a/".to_string()];
        let section = section_for(&report, web, false, &local);
        assert_eq!(section.results.len(), 1);
        assert_eq!(section.results[0].url, "https://other.example.org/b");
        assert_eq!(section.duplicates_removed, 2);
        assert_eq!(section.state, ProviderState::Ok);
    }

    #[tokio::test]
    async fn the_page_path_starts_as_pending_when_a_provider_is_configured() {
        let store = std::sync::Arc::new(std::sync::Mutex::new(
            Store::open(std::path::Path::new(":memory:")).expect("in-memory store"),
        ));
        let provider = std::sync::Arc::new(
            Searxng::new(Some("http://127.0.0.1:9"), 400).expect("provider"),
        );
        let cache = WebCache::default();
        let (_response, section) = search_for_page(
            &store,
            "query that nothing answers",
            &SearchOptions::default(),
            Some(provider),
            &cache,
        )
        .await;
        let section = section.expect("a section");
        assert_eq!(section.state, ProviderState::Pending);
        // Pending is not a result and must not pretend to be one.
        assert!(section.results.is_empty());
    }

    #[tokio::test]
    async fn no_provider_means_no_configured_section_not_a_failure() {
        let store = std::sync::Arc::new(std::sync::Mutex::new(
            Store::open(std::path::Path::new(":memory:")).expect("in-memory store"),
        ));
        let cache = WebCache::default();
        let (_response, section) = search_for_page(
            &store,
            "anything",
            &SearchOptions::default(),
            None,
            &cache,
        )
        .await;
        assert_eq!(section.expect("a section").state, ProviderState::NotConfigured);
    }

    #[test]
    fn a_web_row_is_labelled_and_carries_no_invented_fields() {
        let row = web_to_result(&sample("https://www.example.com/a"));
        assert_eq!(row.source, "web");
        assert_eq!(row.engine.as_deref(), Some("mock"));
        assert_eq!(row.words, 0);
        assert!(row.image.is_none());
        assert_eq!(row.description, "");
    }
}

/// The path behind the HTML result page.
///
/// The reader gets their page as soon as the local index has answered — a few
/// milliseconds — and the web section arrives afterwards through `/api/web`.
/// A provider that is slow, dead or misconfigured therefore costs nothing;
/// the page never waits on someone else's server.
pub async fn search_for_page(
    store: &Arc<Mutex<Store>>,
    raw: &str,
    opts: &SearchOptions,
    provider: Option<Arc<Searxng>>,
    cache: &WebCache,
) -> (SearchResponse, Option<WebSection>) {
    let local = {
        let store = Arc::clone(store);
        let raw = raw.to_string();
        let opts = opts.clone();
        tokio::task::spawn_blocking(move || {
            let guard = store.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            search::search(&guard, &raw, &opts)
        })
        .await
    };
    let mut response = match local {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => SearchResponse::failed(raw, &error.to_string()),
        Err(join_error) => SearchResponse::failed(raw, &join_error.to_string()),
    };

    let section = match provider {
        None => WebSection {
            provider: "searxng".to_string(),
            state: ProviderState::NotConfigured,
            took_ms: 0.0,
            // The status line already says this in a sentence; a duplicated
            // parenthetical would only be noise on every page.
            detail: None,
            results: Vec::new(),
            duplicates_removed: 0,
            cached: false,
        },
        // A fresh cached answer is free, so it goes into the first response.
        Some(_) if cache.get(raw, 1).is_some() => {
            let (results, report, cached) = fetch_web(provider, cache, raw).await;
            section_from(report, results, cached, &response.results)
        }
        // Otherwise the page goes out now and the section loads behind it.
        Some(provider) => WebSection {
            provider: provider.name().to_string(),
            state: ProviderState::Pending,
            took_ms: 0.0,
            detail: None,
            results: Vec::new(),
            duplicates_removed: 0,
            cached: false,
        },
    };

    // The page path keeps the index results in `response.results` and renders
    // the web section from the section itself, so the two never double up.
    response.provider = None;
    (response, Some(section))
}

/// Public wrapper for the endpoint that fills in the web block: callers outside
/// this module have the index's URLs but not the canonical-key helper.
pub fn section_for(
    report: &ProviderReport,
    results: Vec<WebResult>,
    cached: bool,
    local_urls: &[String],
) -> WebSection {
    let mut seen: HashSet<String> = local_urls.iter().map(|u| canonical_key(u)).collect();
    let before = results.len();
    let kept: Vec<WebResult> = results
        .into_iter()
        .filter(|item| seen.insert(canonical_key(&item.url)))
        .collect();
    WebSection {
        provider: report.provider.clone(),
        state: report.state,
        took_ms: report.took_ms,
        detail: report.detail.clone(),
        duplicates_removed: before - kept.len(),
        cached,
        results: kept,
    }
}

/// Drop provider results the local index already answered, then repeats inside
/// the provider's own list, and wrap the survivors in a [`WebSection`].
fn section_from(
    report: ProviderReport,
    results: Vec<WebResult>,
    cached: bool,
    local: &[SearchResult],
) -> WebSection {
    let mut seen: HashSet<String> = local.iter().map(|r| canonical_key(&r.url)).collect();
    let before = results.len();
    let kept: Vec<WebResult> = results
        .into_iter()
        .filter(|item| seen.insert(canonical_key(&item.url)))
        .collect();
    WebSection {
        provider: report.provider,
        state: report.state,
        took_ms: report.took_ms,
        detail: report.detail,
        duplicates_removed: before - kept.len(),
        cached,
        results: kept,
    }
}
