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
    pub details: Vec<CaseResult>,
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

    let mut order: Vec<String> = Vec::new();
    let mut buckets: std::collections::HashMap<String, (usize, usize, f64, usize, usize, usize)> =
        std::collections::HashMap::new();
    for (index, (_, _, category)) in cases.iter().enumerate() {
        let detail = &report.details[index];
        if !order.contains(category) {
            order.push(category.clone());
        }
        let entry = buckets.entry(category.clone()).or_insert((0, 0, 0.0, 0, 0, 0));
        entry.0 += 1;
        entry.1 += usize::from(detail.found_at.is_none());
        entry.2 += 0.0;
        if let Some(at) = detail.found_at {
            if at == 0 {
                entry.3 += 1;
            }
            if at < 5 {
                entry.4 += 1;
            }
            entry.5 += 1;
        }
    }
    report.categories = order
        .into_iter()
        .map(|name| {
            let (cases, zero, _, hit1, hit5, hit10) = buckets[&name];
            let n = cases.max(1) as f64;
            Category {
                name,
                cases,
                zero_results: zero,
                hit_at_1: hit1 as f64 / n,
                hit_at_5: hit5 as f64 / n,
                hit_at_10: hit10 as f64 / n,
                mean_ms: report.mean_ms,
            }
        })
        .collect();
    Ok(report)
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
            hit10 += 1.0;
            mrr += 1.0 / (index as f64 + 1.0);
            ndcg += 1.0 / (index as f64 + 1.0).log2().max(1.0);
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
        details,
    })
}
