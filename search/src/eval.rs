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
pub struct EvalReport {
    pub cases: usize,
    pub hit_at_1: f64,
    pub hit_at_3: f64,
    pub hit_at_10: f64,
    pub mrr_at_10: f64,
    pub ndcg_at_10: f64,
    pub zero_result_queries: usize,
    pub mean_ms: f64,
    pub details: Vec<CaseResult>,
}

/// Read `query<TAB>url1 url2 …` lines; `#` starts a comment.
pub fn load_cases(path: &std::path::Path) -> Result<Vec<(String, Vec<String>)>> {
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
        if !query.is_empty() && !expected.is_empty() {
            cases.push((query, expected));
        }
    }
    Ok(cases)
}

fn matches(expected: &str, url: &str) -> bool {
    url == expected || url.starts_with(expected)
}

pub fn run(store: &Store, cases: &[(String, Vec<String>)]) -> Result<EvalReport> {
    let mut details = Vec::new();
    let (mut hit1, mut hit3, mut hit10, mut mrr, mut ndcg) = (0.0, 0.0, 0.0, 0.0, 0.0);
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
        hit_at_10: hit10 / n,
        mrr_at_10: mrr / n,
        ndcg_at_10: ndcg / n,
        zero_result_queries: zero,
        mean_ms: total_ms / n,
        details,
    })
}
