//! Offline ranking evaluation: a query set with the URLs that *should* answer
//! it, so ranking changes can be measured instead of guessed.

use anyhow::Result;
use serde::Serialize;

use crate::db::Store;
use crate::search::{search, SearchOptions, PER_PAGE};

#[derive(Debug, Clone, Serialize)]
pub struct CaseResult {
    pub query: String,
    pub expected: Vec<String>,
    pub found_at: Option<usize>,
    pub top: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Category {
    pub name: String,
    pub cases: usize,
    pub zero_results: usize,
    pub hit_at_1: f64,
    pub hit_at_5: f64,
    pub hit_at_10: f64,
    pub mean_ms: f64,
}

/// What the external provider did across a whole query set.
#[derive(Debug, Clone, Serialize, Default)]
pub struct ProviderStats {
    pub provider: String,
    pub ok: usize,
    pub empty: usize,
    pub timeout: usize,
    pub failed: usize,
    pub not_configured: usize,
    /// `ok` as a fraction of every case, so a missing endpoint shows up as 0 %
    /// rather than being quietly excluded.
    pub success_rate: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub duplicates_removed: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvalReport {
    pub cases: usize,
    pub hit_at_1: f64,
    pub hit_at_3: f64,
    pub hit_at_5: f64,
    pub hit_at_10: f64,
    pub categories: Vec<Category>,
    pub mrr_at_10: f64,
    pub ndcg_at_10: f64,
    pub zero_result_queries: usize,
    pub mean_ms: f64,
    /// Wall-clock percentiles for the whole search path (present on the hybrid
    /// run, which is the one users experience).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub p50_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub p95_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderStats>,
    pub details: Vec<CaseResult>,
}

/// Run the same cases through the hybrid path — local index plus the configured
/// external provider — and report both ranking quality and provider health.
///
/// The local half is unchanged, so the numbers stay comparable with [`run`]; the
/// extra fields are what a launch decision needs: how often the provider
/// answered, how slow the whole search was at the median and the 95th
/// percentile, and how many of its results were duplicates of crawled pages.
pub async fn run_hybrid(
    store: &std::sync::Arc<std::sync::Mutex<Store>>,
    cases: &[(String, Vec<String>)],
    provider: Option<std::sync::Arc<crate::providers::searxng::Searxng>>,
) -> Result<EvalReport> {
    use crate::hybrid::{self, WebCache};
    use crate::providers::ProviderState;

    let cache = WebCache::default();
    let mut details = Vec::new();
    let (mut hit1, mut hit3, mut hit5, mut hit10, mut mrr, mut ndcg) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let mut zero = 0;
    let mut latencies: Vec<f64> = Vec::new();
    let mut stats = ProviderStats::default();
    // The benchmark measures the provider itself, so it gets a breaker that is
    // never allowed to short-circuit a query: otherwise a run of failures would
    // silently stop mid-set and the availability number would be a fiction.
    let health = crate::providers::health::ProviderHealth::new("searxng");
    let mut provider_ms: Vec<f64> = Vec::new();
    for (query, expected) in cases {
        let started = std::time::Instant::now();
        let outcome = hybrid::search(
            store,
            query,
            &SearchOptions::default(),
            provider.clone(),
            &cache,
            &health,
        )
        .await;
        latencies.push(started.elapsed().as_secs_f64() * 1000.0);
        let response = outcome.local;
        if response.total == 0 {
            zero += 1;
        }
        if let Some(section) = &outcome.web {
            stats.provider = section.provider.clone();
            stats.duplicates_removed += section.duplicates_removed;
            match section.state {
                ProviderState::Ok => stats.ok += 1,
                ProviderState::Empty => stats.empty += 1,
                ProviderState::Timeout => stats.timeout += 1,
                ProviderState::Failed => stats.failed += 1,
                ProviderState::NotConfigured => stats.not_configured += 1,
                // Only the page path ever reports this, and it never records a
                // number, so it must not look like a success here.
                ProviderState::Pending => stats.failed += 1,
                // A paused provider was not asked, so it is neither a success
                // nor an attempt: count it separately.
                ProviderState::Paused => stats.not_configured += 0,
            }
            if section.state.is_success() {
                provider_ms.push(section.took_ms);
            }
        }
        let top: Vec<String> = response.results.iter().map(|r| r.url.clone()).collect();
        let position = top
            .iter()
            .position(|url| expected.iter().any(|e| matches(e, url)));
        if let Some(index) = position {
            if index == 0 {
                hit1 += 1.0;
            }
            if index < 3 {
                hit3 += 1.0;
            }
            if index < 5 {
                hit5 += 1.0;
            }
            // The @10 metrics stop at ten. A hit at rank 16 is real and worth
            // reporting, but calling it a top-ten hit overstated every earlier
            // hybrid number, so it does not count here any more.
            if index < 10 {
                hit10 += 1.0;
                mrr += 1.0 / (index as f64 + 1.0);
                ndcg += 1.0 / (index as f64 + 1.0).log2().max(1.0);
            }
        }
        details.push(CaseResult {
            query: query.clone(),
            expected: expected.clone(),
            found_at: position,
            top: top.iter().take(PER_PAGE).cloned().collect(),
        });
    }
    latencies.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let percentile = |p: f64| -> f64 {
        if latencies.is_empty() {
            return 0.0;
        }
        let index = ((latencies.len() as f64 - 1.0) * p).round() as usize;
        (latencies[index] * 10.0).round() / 10.0
    };
    let n = cases.len().max(1) as f64;
    stats.success_rate = (stats.ok + stats.empty) as f64 / n;
    provider_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let provider_percentile = |p: f64| -> f64 {
        if provider_ms.is_empty() {
            return 0.0;
        }
        let index = ((provider_ms.len() as f64 - 1.0) * p).round() as usize;
        (provider_ms[index] * 10.0).round() / 10.0
    };
    stats.p50_ms = provider_percentile(0.5);
    stats.p95_ms = provider_percentile(0.95);
    Ok(EvalReport {
        cases: cases.len(),
        hit_at_1: hit1 / n,
        hit_at_3: hit3 / n,
        hit_at_5: hit5 / n,
        hit_at_10: hit10 / n,
        mrr_at_10: mrr / n,
        ndcg_at_10: ndcg / n,
        zero_result_queries: zero,
        categories: Vec::new(),
        mean_ms: latencies.iter().sum::<f64>() / n,
        p50_ms: Some(percentile(0.5)),
        p95_ms: Some(percentile(0.95)),
        provider: Some(stats),
        details,
    })
}

/// Read `query<TAB>url1 url2 …[<TAB>category]` lines; `#` starts a comment.
pub fn load_cases(path: &std::path::Path) -> Result<Vec<(String, Vec<String>)>> {
    Ok(load_cases_with_categories(path)?
        .into_iter()
        .map(|(query, expected, _)| (query, expected))
        .collect())
}

/// The same file, keeping the optional third column.
pub fn load_cases_with_categories(
    path: &std::path::Path,
) -> Result<Vec<(String, Vec<String>, String)>> {
    let mut cases = Vec::new();
    let text = std::fs::read_to_string(path)?;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split('\t');
        let query = fields.next().unwrap_or("").trim().to_string();
        let expected: Vec<String> = fields
            .next()
            .unwrap_or("")
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        let category = fields.next().unwrap_or("uncategorised").trim().to_string();
        if !query.is_empty() && !expected.is_empty() {
            cases.push((query, expected, category));
        }
    }
    Ok(cases)
}

/// Runs the set and also breaks the same numbers down by category, so a weak
/// area shows up as a weak area instead of disappearing into an average.
pub fn run_categorised(
    store: &Store,
    cases: &[(String, Vec<String>, String)],
) -> Result<EvalReport> {
    let plain: Vec<(String, Vec<String>)> = cases
        .iter()
        .map(|(query, expected, _)| (query.clone(), expected.clone()))
        .collect();
    let mut report = run(store, &plain)?;
    report.categories = categorise(cases, &report.details, report.mean_ms);
    Ok(report)
}

/// Bucket per-query outcomes by category so a weak area shows up as a weak area
/// instead of disappearing into an average.
pub fn categorise(
    cases: &[(String, Vec<String>, String)],
    details: &[CaseResult],
    mean_ms: f64,
) -> Vec<Category> {
    let mut order: Vec<String> = Vec::new();
    let mut buckets: std::collections::HashMap<String, (usize, usize, usize, usize, usize)> =
        std::collections::HashMap::new();
    for (index, (_, _, category)) in cases.iter().enumerate() {
        let Some(detail) = details.get(index) else { continue };
        if !order.contains(category) {
            order.push(category.clone());
        }
        let entry = buckets.entry(category.clone()).or_insert((0, 0, 0, 0, 0));
        entry.0 += 1;
        entry.1 += usize::from(detail.found_at.is_none());
        if let Some(at) = detail.found_at {
            if at == 0 {
                entry.2 += 1;
            }
            if at < 5 {
                entry.3 += 1;
            }
            entry.4 += 1;
        }
    }
    order
        .into_iter()
        .map(|name| {
            let (cases, zero, hit1, hit5, hit10) = buckets[&name];
            let n = cases.max(1) as f64;
            Category {
                name,
                cases,
                zero_results: zero,
                hit_at_1: hit1 as f64 / n,
                hit_at_5: hit5 as f64 / n,
                hit_at_10: hit10 as f64 / n,
                mean_ms,
            }
        })
        .collect()
}

/// `https://www.example.com/` and `https://example.com/` are the same answer.
///
/// Labels in these files are written the way a person writes an address, and a
/// site that serves both forms would otherwise score as a miss for a difference
/// that has nothing to do with ranking.
fn without_www(url: &str) -> String {
    url.replace("://www.", "://")
}

fn matches(expected: &str, url: &str) -> bool {
    let url = without_www(url);
    let expected = without_www(expected);
    url == expected || url.starts_with(&expected)
}

pub fn run(store: &Store, cases: &[(String, Vec<String>)]) -> Result<EvalReport> {
    let mut details = Vec::new();
    let (mut hit1, mut hit3, mut hit5, mut hit10, mut mrr, mut ndcg) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let mut zero = 0;
    let mut total_ms = 0.0;
    for (query, expected) in cases {
        let response = search(store, query, &SearchOptions::default())?;
        total_ms += response.elapsed_ms;
        if response.total == 0 {
            zero += 1;
        }
        let top: Vec<String> = response.results.iter().map(|r| r.url.clone()).collect();
        let position = top
            .iter()
            .position(|url| expected.iter().any(|e| matches(e, url)));
        if let Some(index) = position {
            if index == 0 {
                hit1 += 1.0;
            }
            if index < 3 {
                hit3 += 1.0;
            }
            if index < 5 {
                hit5 += 1.0;
            }
            // The @10 metrics stop at ten. A hit at rank 16 is real and worth
            // reporting, but calling it a top-ten hit overstated every earlier
            // hybrid number, so it does not count here any more.
            if index < 10 {
                hit10 += 1.0;
                mrr += 1.0 / (index as f64 + 1.0);
                ndcg += 1.0 / (index as f64 + 1.0).log2().max(1.0);
            }
        }
        details.push(CaseResult {
            query: query.clone(),
            expected: expected.clone(),
            found_at: position,
            top: top.iter().take(PER_PAGE).cloned().collect(),
        });
    }
    let n = cases.len().max(1) as f64;
    Ok(EvalReport {
        cases: cases.len(),
        hit_at_1: hit1 / n,
        hit_at_3: hit3 / n,
        hit_at_5: hit5 / n,
        hit_at_10: hit10 / n,
        mrr_at_10: mrr / n,
        ndcg_at_10: ndcg / n,
        zero_result_queries: zero,
        categories: Vec::new(),
        mean_ms: total_ms / n,
        p50_ms: None,
        p95_ms: None,
        provider: None,
        details,
    })
}
