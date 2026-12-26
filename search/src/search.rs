//! Query parsing, candidate retrieval, ranking, spelling correction,
//! suggestions and related searches.

use anyhow::Result;
use rusqlite::params;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use crate::intent;
use crate::registry;
use crate::db::Store;
use crate::text;

pub const PER_PAGE: usize = 10;

#[derive(Debug, Default, Clone)]
pub struct Parsed {
    pub raw: String,
    pub tokens: Vec<String>,
    pub phrases: Vec<String>,
    pub excludes: Vec<String>,
    pub site: Option<String>,
    pub in_url: Option<String>,
    pub in_title: Option<String>,
    pub kind: Option<String>,
}

impl Parsed {
    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty() && self.phrases.is_empty()
    }
}

pub fn parse(raw: &str) -> Parsed {
    let mut parsed = Parsed {
        raw: raw.trim().to_string(),
        ..Default::default()
    };
    // Pull out "quoted phrases" before tokenising the rest.
    let mut rest = String::new();
    let mut in_quote = false;
    let mut phrase = String::new();
    for ch in raw.chars() {
        match ch {
            '"' => {
                if in_quote {
                    if !phrase.trim().is_empty() {
                        parsed.phrases.push(phrase.trim().to_string());
                    }
                    phrase.clear();
                }
                in_quote = !in_quote;
                rest.push(' ');
            }
            _ if in_quote => phrase.push(ch),
            _ => rest.push(ch),
        }
    }
    if !phrase.trim().is_empty() {
        // Unbalanced quote: treat the remainder as normal terms.
        rest.push(' ');
        rest.push_str(&phrase);
    }

    for word in rest.split_whitespace() {
        let lower = word.to_lowercase();
        if let Some(value) = lower.strip_prefix("site:") {
            parsed.site = Some(value.trim_end_matches('/').to_string());
            continue;
        }
        if let Some(value) = lower.strip_prefix("inurl:") {
            parsed.in_url = Some(value.to_string());
            continue;
        }
        if let Some(value) = lower.strip_prefix("intitle:") {
            parsed.in_title = Some(value.to_string());
            continue;
        }
        if let Some(value) = lower.strip_prefix("type:") {
            parsed.kind = Some(value.to_string());
            continue;
        }
        if let Some(value) = lower.strip_prefix('-') {
            if !value.is_empty() {
                parsed.excludes.push(value.trim_matches('"').to_string());
            }
            continue;
        }
        for token in text::tokenize(&lower) {
            if !text::is_stopword(&token) && token.len() > 1 {
                parsed.tokens.push(token);
            }
        }
    }
    parsed.tokens.dedup();
    parsed
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchResult {
    pub rank: usize,
    pub id: i64,
    pub url: String,
    pub title: String,
    pub host: String,
    pub breadcrumb: String,
    pub description: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<String>,
    pub published_at: Option<i64>,
    pub words: i64,
    pub score: f64,
    pub matched_terms: usize,
    /// `index` for a page XIRO crawled, `registry` for an official address from
    /// the navigational registry. The UI must never present the second as the
    /// first, so the field travels with every result.
    pub source: String,
    /// For a registry result: whether XIRO also has pages from this site.
    pub indexed: bool,
    /// For a web result: the upstream engine that produced it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchResponse {
    pub query: String,
    pub total: i64,
    pub page: usize,
    pub per_page: usize,
    pub pages: usize,
    pub elapsed_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corrected: Option<String>,
    pub relaxed: bool,
    pub results: Vec<SearchResult>,
    pub related: Vec<String>,
    pub took_candidates: usize,
    /// `navigational` when the query named a destination and the official
    /// address is pinned first, `informational` otherwise.
    pub intent: String,
    /// What the external provider did, when one is configured. `None` until the
    /// hybrid layer fills it in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<crate::providers::ProviderReport>,
}

impl SearchResponse {
    /// A response that says a search could not run, instead of an error page
    /// that discards the query.
    pub fn failed(query: &str, why: &str) -> SearchResponse {
        SearchResponse {
            query: query.trim().to_string(),
            total: 0,
            page: 1,
            per_page: PER_PAGE,
            pages: 0,
            elapsed_ms: 0.0,
            corrected: None,
            relaxed: false,
            results: Vec::new(),
            related: Vec::new(),
            took_candidates: 0,
            intent: "informational".to_string(),
            provider: Some(crate::providers::ProviderReport {
                provider: "xiro-index".to_string(),
                state: crate::providers::ProviderState::Failed,
                results: 0,
                took_ms: 0.0,
                detail: Some(why.to_string()),
                engines: Vec::new(),
            }),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SearchOptions {
    pub page: usize,
    pub kind: Option<String>,
    pub site: Option<String>,
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub safe_page: i64,
}

struct Candidate {
    id: i64,
    url: String,
    title: String,
    description: String,
    host: String,
    path: String,
    kind: String,
    image: Option<String>,
    video: Option<String>,
    published_at: Option<i64>,
    words: i64,
    bm25: f64,
}

fn fts_quoted(term: &str) -> String {
    format!("\"{}\"", term.replace('"', " "))
}

fn build_match(parsed: &Parsed, stemmed: bool, any: bool) -> Option<String> {
    let mut clauses: Vec<String> = Vec::new();
    for token in &parsed.tokens {
        let raw = fts_quoted(token);
        let stem = text::stem(token);
        if stemmed && stem != *token {
            // Match the word as typed or its stem, in any indexed field.  Two
            // terms instead of three column-scoped ones keeps the FTS5 query
            // small, which matters far more than it looks.
            clauses.push(format!("({raw} OR {})", fts_quoted(&stem)));
        } else {
            clauses.push(raw);
        }
    }
    let joiner = if any { " OR " } else { " AND " };
    let mut expr = clauses.join(joiner);
    for phrase in &parsed.phrases {
        let tokens: Vec<String> = text::tokenize(&phrase)
            .into_iter()
            .map(|t| t.replace('"', ""))
            .collect();
        if tokens.len() >= 2 {
            let phrase_expr = format!(
                "(body:\"{p}\" OR title:\"{p}\" OR headings:\"{p}\")",
                p = tokens.join(" ")
            );
            expr = if expr.is_empty() {
                phrase_expr
            } else {
                format!("{expr} AND {phrase_expr}")
            };
        } else if let Some(single) = tokens.first() {
            let clause = format!("(body:{s} OR title:{s})", s = fts_quoted(single));
            expr = if expr.is_empty() {
                clause
            } else {
                format!("{expr} AND {clause}")
            };
        }
    }
    if expr.is_empty() {
        return None;
    }
    for exclude in &parsed.excludes {
        let target = if stemmed { text::stem(exclude) } else { exclude.clone() };
        expr.push_str(&format!(" NOT stems:{}", fts_quoted(&target)));
    }
    Some(expr)
}

fn title_overlap(title: &str, parsed: &Parsed) -> (usize, bool) {
    let title_tokens: Vec<String> = text::tokenize(title).into_iter().map(|t| text::stem(&t)).collect();
    let mut hits = 0;
    for token in &parsed.tokens {
        let stem = text::stem(token);
        if title_tokens.iter().any(|t| *t == stem) {
            hits += 1;
        }
    }
    let normalized_title = title_tokens.join(" ");
    let query_join = parsed.tokens.iter().map(|t| text::stem(t)).collect::<Vec<_>>().join(" ");
    let phrase = !query_join.is_empty() && normalized_title.contains(&query_join);
    (hits, phrase)
}

fn freshness(published_at: Option<i64>) -> f64 {
    match published_at {
        Some(ts) => {
            let age_days = ((crate::db::now_secs() - ts).max(0) as f64) / 86_400.0;
            (-age_days / 45.0).exp()
        }
        None => 0.0,
    }
}

fn score(c: &Candidate, parsed: &Parsed, host_score: f64, kind_filter: Option<&str>) -> (f64, usize) {
    let base = -c.bm25; // bm25() returns negative values: lower is better
    let (title_hits, title_phrase) = title_overlap(&c.title, parsed);
    let coverage = if parsed.tokens.is_empty() {
        0.0
    } else {
        title_hits as f64 / parsed.tokens.len() as f64
    };
    let body_tokens: HashSet<String> =
        text::tokenize(&format!("{} {}", c.title, c.description))
            .into_iter()
            .map(|t| text::stem(&t))
            .collect();
    let all_in_body = parsed
        .tokens
        .iter()
        .all(|t| body_tokens.contains(&text::stem(t)));

    let query_join = parsed.tokens.join(" ");
    let navigational = !query_join.is_empty()
        && !query_join.contains(' ')
        && (c.host.replace("www.", "").starts_with(&query_join)
            || c.host.replace('.', " ").contains(&query_join));

    let mut s = base;
    s += 8.0 * coverage;
    if title_phrase {
        s += 7.0;
    }
    // Every query word present in the document title is the strongest single
    // signal of relevance that a small index has; give it weight proportional
    // to how much of the title it accounts for.
    if !parsed.tokens.is_empty() && title_hits == parsed.tokens.len() {
        s += 4.0;
    }
    if all_in_body {
        s += 1.5;
    }
    s += 2.0 * host_score;
    if navigational {
        s += 5.0;
    }
    if parsed.tokens.iter().any(|t| c.path.to_lowercase().contains(t)) {
        s += 0.8;
    }
    if c.words < 60 {
        s -= 1.2;
    }
    if c.title.len() > 110 {
        s -= 0.5;
    }
    if c.title.chars().filter(|c| c.is_uppercase()).count() > c.title.chars().count() / 2 {
        s -= 0.7;
    }
    let is_news = c.kind == "news" || c.published_at.is_some();
    if is_news {
        s += 2.5 * freshness(c.published_at);
    }
    if let Some(kind) = kind_filter {
        if c.kind == kind {
            s += 2.0;
        }
    }
    // Reward pages whose path is close to the root only slightly: deep docs
    // are often the most useful result.
    let depth = c.path.matches('/').count();
    if depth <= 2 {
        s += 0.3;
    }
    (s, title_hits)
}

fn build_candidates(
    store: &Store,
    parsed: &Parsed,
    opts: &SearchOptions,
    stemmed: bool,
    any: bool,
    limit: usize,
) -> Result<Vec<Candidate>> {
    let Some(match_expr) = build_match(parsed, stemmed, any) else {
        return Ok(Vec::new());
    };
    let mut sql = String::from(
        "SELECT d.id, d.url, d.title, d.description, d.host, d.path, d.kind, d.image, d.video,
                d.published_at, d.words, bm25(docs_fts, 8.0, 4.0, 1.0, 2.0, 3.0) AS bm
         FROM docs_fts JOIN docs d ON d.id = docs_fts.rowid
         WHERE docs_fts MATCH ?1",
    );
    let mut values: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(match_expr)];
    if let Some(site) = opts.site.clone().or_else(|| parsed.site.clone()) {
        let site = site.trim_start_matches("www.").to_string();
        sql.push_str(" AND (d.host = ? OR d.host LIKE ?)");
        values.push(Box::new(site.clone()));
        values.push(Box::new(format!("%.{}", site)));
    }
    if let Some(in_url) = &parsed.in_url {
        sql.push_str(" AND d.path LIKE ?");
        values.push(Box::new(format!("%{in_url}%")));
    }
    if let Some(in_title) = &parsed.in_title {
        sql.push_str(" AND LOWER(d.title) LIKE ?");
        values.push(Box::new(format!("%{}%", in_title.to_lowercase())));
    }
    let kind = opts.kind.clone().or_else(|| parsed.kind.clone());
    match kind.as_deref() {
        Some("news") => sql.push_str(" AND d.published_at IS NOT NULL"),
        Some("images") => sql.push_str(" AND d.image IS NOT NULL"),
        Some("videos") => sql.push_str(" AND d.video IS NOT NULL"),
        _ => {}
    }
    if let Some(from) = opts.from {
        sql.push_str(" AND d.published_at >= ?");
        values.push(Box::new(from));
    }
    if let Some(to) = opts.to {
        sql.push_str(" AND d.published_at <= ?");
        values.push(Box::new(to));
    }
    sql.push_str(" ORDER BY bm LIMIT ?");
    values.push(Box::new(limit as i64));

    // Cached: the same SQL text comes back for every query without filters,
    // so the statement is compiled once instead of once per keystroke.
    let mut stmt = store.conn.prepare_cached(&sql)?;
    let refs: Vec<&dyn rusqlite::ToSql> = values.iter().map(|v| v.as_ref()).collect();
    let rows = stmt.query_map(refs.as_slice(), |row| {
        Ok(Candidate {
            id: row.get(0)?,
            url: row.get(1)?,
            title: row.get(2)?,
            description: row.get(3)?,
            host: row.get(4)?,
            path: row.get(5)?,
            kind: row.get(6)?,
            image: row.get(7)?,
            video: row.get(8)?,
            published_at: row.get(9)?,
            words: row.get(10)?,
            bm25: row.get(11)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn count_matches(
    store: &Store,
    parsed: &Parsed,
    opts: &SearchOptions,
    stemmed: bool,
    any: bool,
) -> Result<i64> {
    let Some(match_expr) = build_match(parsed, stemmed, any) else {
        return Ok(0);
    };
    let mut sql = String::from(
        "SELECT COUNT(*) FROM docs_fts JOIN docs d ON d.id = docs_fts.rowid WHERE docs_fts MATCH ?1",
    );
    let mut values: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(match_expr)];
    if let Some(site) = opts.site.clone().or_else(|| parsed.site.clone()) {
        let site = site.trim_start_matches("www.").to_string();
        sql.push_str(" AND (d.host = ? OR d.host LIKE ?)");
        values.push(Box::new(site.clone()));
        values.push(Box::new(format!("%.{}", site)));
    }
    let kind = opts.kind.clone().or_else(|| parsed.kind.clone());
    match kind.as_deref() {
        Some("news") => sql.push_str(" AND d.published_at IS NOT NULL"),
        Some("images") => sql.push_str(" AND d.image IS NOT NULL"),
        Some("videos") => sql.push_str(" AND d.video IS NOT NULL"),
        _ => {}
    }
    let refs: Vec<&dyn rusqlite::ToSql> = values.iter().map(|v| v.as_ref()).collect();
    let total: i64 = store
        .conn
        .query_row(&sql, refs.as_slice(), |row| row.get(0))
        .unwrap_or(0);
    Ok(total)
}

/// Suggest a corrected spelling when a query token does not occur in the
/// vocabulary at all, or occurs once in a corpus where a close variant is far
/// more common.
pub fn correct(store: &Store, parsed: &Parsed) -> Option<String> {
    if parsed.tokens.is_empty() || parsed.site.is_some() {
        return None;
    }
    let mut changed = false;
    let mut out: Vec<String> = Vec::new();
    for token in &parsed.tokens {
        let known = store.vocab_term(token).ok().flatten().unwrap_or(0);
        if known >= 3 || token.len() < 4 || token.chars().all(|c| c.is_ascii_digit()) {
            out.push(token.clone());
            continue;
        }
        let best = best_correction(store, token);
        match best {
            Some((candidate, df)) if df > known * 2 => {
                out.push(candidate);
                changed = true;
            }
            _ => out.push(token.clone()),
        }
    }
    if changed {
        Some(out.join(" "))
    } else {
        None
    }
}

fn best_correction(store: &Store, token: &str) -> Option<(String, i64)> {
    let chars: Vec<char> = token.chars().collect();
    let prefix: String = chars.iter().take(2).collect();
    let mut candidates = store.vocab_prefix(&prefix, 4000).ok()?;
    if candidates.len() < 5 {
        let single: String = chars.iter().take(1).collect();
        candidates = store.vocab_prefix(&single, 3000).ok()?;
    }
    let mut best: Option<(String, i64, usize)> = None;
    for (term, df) in candidates {
        if term == token || term.len().abs_diff(token.len()) > 2 || df < 1 {
            continue;
        }
        let distance = text::edit_distance(token, &term, 2);
        if distance > 2 || (distance == 2 && token.len() < 6) {
            continue;
        }
        let better = match &best {
            None => true,
            Some((_, best_df, best_distance)) => {
                distance < *best_distance || (distance == *best_distance && df > *best_df)
            }
        };
        if better {
            best = Some((term, df, distance));
        }
    }
    best.map(|(term, df, _)| (term, df))
}

pub fn suggest(store: &Store, prefix: &str, limit: usize) -> Result<Vec<String>> {
    let prefix = prefix.trim().to_lowercase();
    if prefix.is_empty() {
        return Ok(Vec::new());
    }
    let mut out: Vec<String> = Vec::new();
    let mut seen = HashSet::new();

    // 1. Queries people actually typed here before (private, local only).
    {
        let mut stmt = store.conn.prepare(
            "SELECT q FROM queries WHERE q LIKE ?1 || '%' ORDER BY n DESC, last DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![prefix, limit as i64], |row| row.get::<_, String>(0))?;
        for row in rows {
            let q = row?;
            if seen.insert(q.clone()) {
                out.push(q);
            }
        }
    }

    // 2. Frequent indexed words that continue the last word being typed, with
    //    whatever the user already typed kept in front of them.
    let (head, tail) = match prefix.rsplit_once(' ') {
        Some((head, tail)) => (format!("{head} "), tail.to_string()),
        None => (String::new(), prefix.clone()),
    };
    if tail.len() >= 2 {
        for (term, df) in store.vocab_prefix(&tail, 40)? {
            if out.len() >= limit {
                break;
            }
            // One-off words from a single page make poor suggestions.
            if df < 2 || term.len() < 3 {
                continue;
            }
            let suggestion = format!("{head}{term}");
            if seen.insert(suggestion.clone()) {
                out.push(suggestion);
            }
        }
    }

    // 3. The user's own text first, so the address bar never rewrites what is
    //    being typed.
    if !out.iter().any(|s| s == &prefix) {
        out.insert(0, prefix.clone());
    }
    out.truncate(limit);
    Ok(out)
}

/// Related searches are derived from what actually co-occurs in the titles of
/// the pages that match, plus earlier follow-up queries — never invented.
pub fn related(store: &Store, parsed: &Parsed, docs: &[(i64, String)]) -> Result<Vec<String>> {
    // Count stems (so "browsers"/"browser" merge) but remember the most common
    // surface form, because the label shown to the user must be real text.
    let mut counts: HashMap<String, (String, usize)> = HashMap::new();
    let query_terms: HashSet<String> = parsed.tokens.iter().map(|t| text::stem(t)).collect();
    for (_, title) in docs {
        for token in text::tokenize(title) {
            if token.len() < 4 || text::is_stopword(&token) {
                continue;
            }
            let stem = text::stem(&token);
            if query_terms.contains(&stem) {
                continue;
            }
            counts
                .entry(stem)
                .and_modify(|(_, n)| *n += 1)
                .or_insert((token.clone(), 1));
        }
    }
    let mut ranked: Vec<(String, usize)> = counts
        .into_values()
        .filter(|(_, n)| *n >= 2)
        .map(|(surface, n)| (surface, n))
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut out: Vec<String> = Vec::new();
    for (term, _) in ranked {
        let candidate = if parsed.tokens.is_empty() {
            term
        } else {
            format!("{} {}", parsed.tokens.join(" "), term)
        };
        if !out.contains(&candidate) {
            out.push(candidate);
        }
        if out.len() >= 6 {
            break;
        }
    }
    // Follow-up queries recorded locally add genuine "people also searched".
    if let Some(first) = parsed.tokens.first() {
        let mut stmt = store.conn.prepare(
            "SELECT b FROM query_pairs WHERE a LIKE ?1 || '%' ORDER BY n DESC LIMIT 4",
        )?;
        let rows = stmt.query_map(params![first], |row| row.get::<_, String>(0))?;
        for row in rows {
            let q = row?;
            if !out.contains(&q) && out.len() < 8 {
                out.push(q);
            }
        }
    }
    Ok(out)
}

pub fn search(store: &Store, raw: &str, opts: &SearchOptions) -> Result<SearchResponse> {
    let started = Instant::now();
    let parsed = parse(raw);
    let page = opts.page.max(1);
    let offset = (page - 1) * PER_PAGE;

    let mut response = SearchResponse {
        query: raw.trim().to_string(),
        total: 0,
        page,
        per_page: PER_PAGE,
        pages: 0,
        elapsed_ms: 0.0,
        corrected: None,
        relaxed: false,
        results: Vec::new(),
        related: Vec::new(),
        took_candidates: 0,
        intent: "informational".to_string(),
        provider: None,
    };

    if parsed.is_empty() {
        response.elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        return Ok(response);
    }

    // Navigational layer: only whole-query brand/domain matches reach this, and
    // only on the unfiltered web tab. Everything else keeps the old path.
    let navigational = if opts.kind.is_none() {
        match intent::classify(raw) {
            intent::Intent::Navigational { site, matched_by } => {
                response.intent = "navigational".to_string();
                Some((site, matched_by))
            }
            intent::Intent::Informational => None,
        }
    } else {
        None
    };

    // Strict (all terms) first, then relax to "any term" only if the strict
    // query is thin.  Both counts are real counts from the index.
    let mut total = count_matches(store, &parsed, opts, true, false)?;
    let mut relaxed = false;
    if total < PER_PAGE as i64 && parsed.tokens.len() > 1 {
        let relaxed_total = count_matches(store, &parsed, opts, true, true)?;
        if relaxed_total > total {
            total = relaxed_total;
            relaxed = true;
        }
    }
    let mut candidates = build_candidates(
        store,
        &parsed,
        opts,
        true,
        relaxed,
        (offset + PER_PAGE * 3).clamp(120, 900),
    )?;
    if candidates.is_empty() && !relaxed && parsed.tokens.len() > 1 {
        if let Ok(relaxed_total) = count_matches(store, &parsed, opts, true, true) {
            if relaxed_total > 0 {
                total = relaxed_total;
                relaxed = true;
                candidates = build_candidates(store, &parsed, opts, true, true, 400)?;
            }
        }
    }

    // Offer "did you mean" whenever a word is not in the vocabulary (or the
    // query found nothing), as long as the corrected query really does match
    // more of the index.  Nothing is shown when the correction is not better.
    let unknown = parsed
        .tokens
        .iter()
        .any(|t| store.vocab_term(t).ok().flatten().unwrap_or(0) == 0);
    if total == 0 || unknown {
        if let Some(fixed) = correct(store, &parsed) {
            let fixed_parsed = parse(&fixed);
            let mut fixed_opts = opts.clone();
            fixed_opts.page = 1;
            let fixed_total = count_matches(store, &fixed_parsed, &fixed_opts, true, false)?;
            // Show the correction when it finds strictly more pages, or when the
            // word that was typed does not exist in the index at all and the
            // correction does find something.
            if fixed_total > total || (unknown && fixed_total >= 1) {
                response.corrected = Some(fixed);
            }
        }
    }

    let kind_filter = opts.kind.clone().or_else(|| parsed.kind.clone());
    let mut host_scores: HashMap<String, f64> = HashMap::new();
    let mut scored: Vec<(f64, usize, Candidate, usize)> = Vec::new();
    for c in candidates {
        // For a navigational query, any page that merely mentions the brand is
        // exactly the noise the reader is trying to get past.
        if let Some((site, _)) = &navigational {
            if !site.covers(&c.host) {
                continue;
            }
        }
        let host_score = match host_scores.get(&c.host) {
            Some(v) => *v,
            None => {
                let v = store.host_score(&c.host)?;
                host_scores.insert(c.host.clone(), v);
                v
            }
        };
        let (score, hits) = score(&c, &parsed, host_score, kind_filter.as_deref());
        scored.push((score, 0, c, hits));
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    // Diversity: at most three results from one host, and no repeated titles.
    let mut per_host: HashMap<String, usize> = HashMap::new();
    let mut titles: HashSet<String> = HashSet::new();
    let mut picked: Vec<(f64, Candidate, usize)> = Vec::new();
    for (score, _, c, hits) in scored {
        let count = per_host.entry(c.host.clone()).or_default();
        if *count >= 3 && picked.len() >= PER_PAGE {
            continue;
        }
        let normalized = c.title.to_lowercase();
        if !titles.insert(normalized) {
            continue;
        }
        *count += 1;
        picked.push((score, c, hits));
    }

    response.took_candidates = picked.len();
    response.relaxed = relaxed;
    response.total = if navigational.is_some() {
        picked.len() as i64
    } else {
        total.max(picked.len() as i64)
    };
    // The official address counts as one more result on the first page.
    let extra = if navigational.is_some() && page == 1 { 1 } else { 0 };
    response.pages = (((response.total as usize + extra) + PER_PAGE - 1) / PER_PAGE).max(1);

    let title_refs: Vec<(i64, String)> = picked.iter().map(|(_, c, _)| (c.id, c.title.clone())).collect();
    response.related = related(store, &parsed, &title_refs).unwrap_or_default();

    for (score, c, hits) in picked.iter().skip(offset).take(PER_PAGE) {
        let body = store.get_doc(c.id)?.map(|d| d.body).unwrap_or_default();
        let description = if c.description.len() >= 60 {
            c.description.chars().take(240).collect::<String>()
        } else {
            let raw_terms: Vec<String> = parsed
                .tokens
                .iter()
                .cloned()
                .chain(
                    parsed
                        .phrases
                        .iter()
                        .flat_map(|p| text::tokenize(p))
                        .collect::<Vec<_>>(),
                )
                .collect();
            let snippet = text::snippet(&body, &raw_terms, 220);
            if snippet.is_empty() {
                c.description.chars().take(240).collect()
            } else {
                snippet
            }
        };
        let breadcrumb = {
            let segments: Vec<&str> = c.path.split('/').filter(|s| !s.is_empty()).collect();
            let shown: Vec<String> = segments
                .iter()
                .take(3)
                .map(|s| {
                    let decoded = percent_decode(s);
                    if decoded.chars().count() > 24 {
                        format!("{}…", decoded.chars().take(24).collect::<String>())
                    } else {
                        decoded
                    }
                })
                .collect();
            format!("{} › {}", c.host, shown.join(" › "))
        };
        response.results.push(SearchResult {
            rank: response.results.len() + 1,
            id: c.id,
            url: c.url.clone(),
            title: if c.title.is_empty() {
                c.url.clone()
            } else {
                c.title.clone()
            },
            host: c.host.clone(),
            breadcrumb,
            description,
            kind: c.kind.clone(),
            image: c.image.clone(),
            video: c.video.clone(),
            published_at: c.published_at,
            words: c.words,
            score: (score * 100.0).round() / 100.0,
            matched_terms: *hits,
            source: "index".to_string(),
            indexed: true,
            engine: None,
        });
    }

    if let Some((site, matched_by)) = navigational {
        if page == 1 {
            response.results.insert(0, official_result(store, site, matched_by, &parsed)?);
            response.total += 1;
            for (i, hit) in response.results.iter_mut().enumerate() {
                hit.rank = i + 1;
            }
        }
    }

    // A near-miss navigational answer already says so on the card; offering a
    // spelling correction as well would be the same sentence twice.
    if navigational.is_some() {
        response.corrected = None;
    }

    response.elapsed_ms = (started.elapsed().as_secs_f64() * 1000.0 * 10.0).round() / 10.0;
    Ok(response)
}

/// The pinned official address.
///
/// Nothing here is invented: the title, address and one-line description come
/// from the registry, `words` is zero because no page was read, and `indexed`
/// says whether XIRO actually holds pages from the site. The description is
/// plain text from the table and is escaped when the page is rendered.
fn official_result(
    store: &Store,
    site: &'static registry::Site,
    matched_by: intent::Match,
    parsed: &Parsed,
) -> Result<SearchResult> {
    let indexed = store.domain_is_indexed(&site.domain).unwrap_or(false);
    let blurb = match matched_by {
        intent::Match::Misspelling => {
            format!("{} — official site. (You typed a near miss; this is the site you meant.)", site.blurb)
        }
        _ => site.blurb.clone(),
    };
    Ok(SearchResult {
        rank: 1,
        id: -1,
        url: site.url.clone(),
        title: site.title.clone(),
        host: site.domain.clone(),
        breadcrumb: site.domain.clone(),
        description: blurb,
        kind: "site".to_string(),
        image: None,
        video: None,
        published_at: None,
        words: 0,
        score: 1000.0,
        matched_terms: parsed.tokens.len(),
        source: "registry".to_string(),
        indexed,
        engine: None,
    })
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'_' || bytes[i] == b'-' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::Page;

    fn seeded() -> Store {
        let mut store = Store::open(std::path::Path::new(":memory:")).unwrap();
        store.conn.execute_batch("DELETE FROM docs;").ok();
        let pages = [
            (
                "https://rust-lang.org/learn",
                "Learn Rust",
                "Rust is a fast systems programming language. Ownership and borrowing keep memory safe without a garbage collector.",
            ),
            (
                "https://docs.rs/serde",
                "Serde documentation",
                "Serde serialises Rust data structures to JSON and other formats efficiently.",
            ),
            (
                "https://example.org/python",
                "Python basics",
                "Python is a dynamic language used for scripting and data science.",
            ),
        ];
        for (url, title, body) in pages {
            let page = Page {
                title: title.into(),
                description: body.chars().take(80).collect(),
                body: body.into(),
                word_count: body.split_whitespace().count(),
                lang: "en".into(),
                ..Default::default()
            };
            store.upsert(url, &page, 200, "web").unwrap();
        }
        store.ensure_vocab().unwrap();
        store.refresh_hosts().unwrap();
        store
    }

    #[test]
    fn parses_operators() {
        let p = parse("\"memory safety\" rust -python site:doc.rust-lang.org type:news");
        assert_eq!(p.phrases, vec!["memory safety"]);
        assert_eq!(p.excludes, vec!["python"]);
        assert_eq!(p.site.as_deref(), Some("doc.rust-lang.org"));
        assert_eq!(p.kind.as_deref(), Some("news"));
        assert!(p.tokens.contains(&"rust".to_string()));
    }

    #[test]
    fn finds_pages() {
        let store = seeded();
        let response = search(&store, "rust memory", &SearchOptions::default()).unwrap();
        assert!(!response.results.is_empty());
        assert_eq!(response.results[0].host, "rust-lang.org");
        assert!(response.total >= 1);
    }

    #[test]
    fn stems_match_plurals() {
        let store = seeded();
        let response = search(&store, "languages", &SearchOptions::default()).unwrap();
        assert!(!response.results.is_empty(), "stemmed plural should match 'language'");
    }

    #[test]
    fn corrects_typos() {
        let store = seeded();
        let response = search(&store, "programing", &SearchOptions::default()).unwrap();
        assert_eq!(response.corrected.as_deref(), Some("programming"));
    }

    #[test]
    fn a_misspelt_brand_answers_with_the_official_site() {
        let store = seeded();
        let response = search(&store, "pyhton", &SearchOptions::default()).unwrap();
        let first = &response.results[0];
        assert_eq!(first.source, "registry");
        assert_eq!(first.url, "https://www.python.org/");
        assert_eq!(response.intent, "navigational");
        // The card itself says "you typed a near miss", so no second correction.
        assert_eq!(response.corrected, None);
    }

    #[test]
    fn a_brand_is_pinned_first_and_mention_pages_are_dropped() {
        let store = seeded();
        let response = search(&store, "rust", &SearchOptions::default()).unwrap();
        assert_eq!(response.results[0].source, "registry");
        assert_eq!(response.results[0].url, "https://www.rust-lang.org/");
        // Everything after the card comes from the official site itself.
        for hit in response.results.iter().skip(1) {
            assert_eq!(hit.host, "rust-lang.org", "{} leaked in", hit.url);
        }
    }

    #[test]
    fn questions_keep_the_old_ranking() {
        let store = seeded();
        let response = search(&store, "rust memory", &SearchOptions::default()).unwrap();
        assert_eq!(response.intent, "informational");
        assert!(response.results.iter().all(|r| r.source == "index"));
    }

    #[test]
    fn suggests_from_vocabulary() {
        let store = seeded();
        let suggestions = suggest(&store, "ser", 6).unwrap();
        assert!(suggestions.iter().any(|s| s.starts_with("ser")), "{suggestions:?}");
    }
}
