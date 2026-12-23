//! Browsing history, top sites and address-bar suggestions.

use std::collections::HashSet;

use rusqlite::{params, params_from_iter, types::Value};
use serde::Serialize;

use super::{Result, Store};
use crate::tabs::TabId;

/// A repeat visit within this window does not add a new history entry.
const DEDUPE_MS: i64 = 10_000;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    /// Visit id.
    pub id: i64,
    pub url: String,
    pub title: String,
    pub time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopSite {
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SuggestionKind {
    History,
    Bookmark,
    /// An open tab (added by the engine).
    Tab,
    Search,
    Address,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub kind: SuggestionKind,
    pub title: String,
    pub url: String,
    pub score: f64,
    /// The open tab to switch to, for `Tab` suggestions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab: Option<TabId>,
}

/// `LIKE` pattern matching `word` anywhere, with `\` as the escape character.
pub(super) fn like_pattern(word: &str) -> String {
    let escaped = word.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{escaped}%")
}

/// SQL conditions requiring every word to appear in the URL or title.
pub(super) fn word_filter(url: &str, title: &str, words: &[&str], values: &mut Vec<Value>) -> String {
    let mut sql = String::new();
    for word in words {
        values.push(Value::Text(like_pattern(word)));
        let n = values.len();
        sql.push_str(&format!(" AND ({url} LIKE ?{n} ESCAPE '\\' OR {title} LIKE ?{n} ESCAPE '\\')"));
    }
    sql
}

/// The URL without scheme and `www.`, used for prefix matches.
pub(crate) fn display_key(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.strip_prefix("www.").unwrap_or(rest).to_lowercase()
}

impl Store {
    /// Records a visit to a web page.
    pub fn record_visit(&self, url: &str, title: &str, typed: bool, now: i64) -> Result<()> {
        let previous: Option<i64> = {
            let mut statement = self.conn.prepare_cached("SELECT last_visit FROM urls WHERE url = ?1")?;
            let mut rows = statement.query_map([url], |r| r.get(0))?;
            rows.next().transpose()?
        };
        // Clock changes can make `now` earlier than the previous visit.
        let repeat = previous.is_some_and(|last: i64| (now - last).abs() < DEDUPE_MS);
        let id: i64 = self.conn.prepare_cached(
            "INSERT INTO urls(url, title, visit_count, typed_count, last_visit) VALUES (?1, ?2, 1, ?3, ?4)
             ON CONFLICT(url) DO UPDATE SET
                 visit_count = visit_count + ?5, typed_count = typed_count + ?3, last_visit = MAX(last_visit, ?4),
                 title = CASE WHEN ?2 = '' THEN title ELSE ?2 END
             RETURNING id",
        )?
        .query_row(params![url, title, i64::from(typed), now, i64::from(!repeat)], |r| r.get(0))?;
        if !repeat {
            self.conn
                .prepare_cached("INSERT INTO visits(url_id, time) VALUES (?1, ?2)")?
                .execute(params![id, now])?;
        }
        Ok(())
    }

    /// Updates the title of an already visited page.
    pub fn set_title(&self, url: &str, title: &str) -> Result<()> {
        if !title.is_empty() {
            self.conn.prepare_cached("UPDATE urls SET title = ?2 WHERE url = ?1")?.execute([url, title])?;
        }
        Ok(())
    }

    /// Visits newest first, older than `before`, matching all words of `search`.
    pub fn history(&self, search: &str, before: Option<i64>, limit: usize) -> Result<Vec<HistoryEntry>> {
        let words: Vec<&str> = search.split_whitespace().collect();
        let mut values = vec![Value::Integer(before.unwrap_or(i64::MAX))];
        let filter = word_filter("u.url", "u.title", &words, &mut values);
        values.push(Value::Integer(limit as i64));
        let sql = format!(
            "SELECT v.id, u.url, u.title, v.time FROM visits v JOIN urls u ON u.id = v.url_id
             WHERE v.time < ?1{filter} ORDER BY v.time DESC, v.id DESC LIMIT ?{}",
            values.len()
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(values), |r| {
            Ok(HistoryEntry { id: r.get(0)?, url: r.get(1)?, title: r.get(2)?, time: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_visits(&self, ids: &[i64]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for id in ids {
            tx.execute("DELETE FROM visits WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        self.prune_urls()
    }

    /// Removes every visit to a URL (address-bar "remove suggestion").
    pub fn delete_url(&self, url: &str) -> Result<()> {
        self.conn.execute("DELETE FROM urls WHERE url = ?1", [url])?;
        Ok(())
    }

    /// Removes visits made at or after `since`.
    pub fn clear_history(&self, since: i64) -> Result<()> {
        self.conn.execute("DELETE FROM visits WHERE time >= ?1", [since])?;
        self.prune_urls()
    }

    fn prune_urls(&self) -> Result<()> {
        self.conn.execute_batch(
            "DELETE FROM urls WHERE id NOT IN (SELECT url_id FROM visits);
             UPDATE urls SET last_visit = (SELECT MAX(time) FROM visits WHERE url_id = urls.id),
                             visit_count = (SELECT COUNT(*) FROM visits WHERE url_id = urls.id);",
        )?;
        Ok(())
    }

    /// Most used pages, at most one per host.
    pub fn top_sites(&self, limit: usize) -> Result<Vec<TopSite>> {
        let mut statement = self.conn.prepare(
            "SELECT url, title FROM urls ORDER BY visit_count + 3 * typed_count DESC, last_visit DESC LIMIT 200",
        )?;
        let rows = statement.query_map([], |r| Ok(TopSite { url: r.get(0)?, title: r.get(1)? }))?;
        let mut hosts = HashSet::new();
        let mut out = Vec::new();
        for site in rows {
            let site = site?;
            let host = crate::permissions::host_of(&site.url).unwrap_or_else(|| site.url.clone());
            if hosts.insert(host) && out.len() < limit {
                out.push(site);
            }
        }
        Ok(out)
    }

    /// Ranked history and bookmark matches for the address bar.
    pub fn suggest(&self, input: &str, now: i64, limit: usize) -> Result<Vec<Suggestion>> {
        let input = input.trim().to_lowercase();
        let words: Vec<&str> = input.split_whitespace().collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let prefix = display_key(&input);
        let mut out: Vec<Suggestion> = Vec::new();

        let mut values = Vec::new();
        let filter = word_filter("url", "title", &words, &mut values);
        let sql = format!(
            "SELECT url, title, visit_count, typed_count, last_visit FROM urls
             WHERE 1=1{filter} ORDER BY visit_count + 3 * typed_count DESC, last_visit DESC LIMIT 100"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(values), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?;
        for row in rows {
            let (url, title, visits, typed, last) = row?;
            let age = now - last;
            let recency = if age < DAY_MS {
                4.0
            } else if age < 7 * DAY_MS {
                2.0
            } else {
                1.0
            };
            let mut score = (visits.min(50) + 3 * typed.min(20)) as f64 * recency;
            if display_key(&url).starts_with(&prefix) {
                score += 100.0;
            }
            out.push(Suggestion { kind: SuggestionKind::History, title, url, score, tab: None });
        }

        for node in self.search_bookmarks(&input, 50)? {
            let Some(url) = node.url else { continue };
            let bonus = if display_key(&url).starts_with(&prefix) { 120.0 } else { 20.0 };
            match out.iter_mut().find(|s| s.url == url) {
                Some(existing) => {
                    existing.kind = SuggestionKind::Bookmark;
                    existing.score += 20.0;
                }
                None => {
                    out.push(Suggestion { kind: SuggestionKind::Bookmark, title: node.title, url, score: bonus, tab: None });
                }
            }
        }
        out.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.url.len().cmp(&b.url.len())));
        out.truncate(limit);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn records_dedupes_and_lists() {
        let s = Store::open_in_memory().unwrap();
        s.record_visit("https://a.example/", "", false, NOW).unwrap();
        s.record_visit("https://a.example/", "Alpha", false, NOW + 1000).unwrap();
        s.record_visit("https://b.example/", "Bravo", true, NOW + 2000).unwrap();
        s.record_visit("https://a.example/", "", false, NOW + 60_000).unwrap();
        let all = s.history("", None, 10).unwrap();
        let list: Vec<(&str, &str)> = all.iter().map(|e| (e.url.as_str(), e.title.as_str())).collect();
        assert_eq!(
            list,
            [("https://a.example/", "Alpha"), ("https://b.example/", "Bravo"), ("https://a.example/", "Alpha")]
        );
        assert_eq!(s.history("brav", None, 10).unwrap().len(), 1);
        assert_eq!(s.history("alpha a.exa", None, 10).unwrap().len(), 2);
        assert_eq!(s.history("100%", None, 10).unwrap().len(), 0, "% is literal");
        assert_eq!(s.history("", Some(NOW + 2000), 10).unwrap().len(), 1);
    }

    #[test]
    fn deleting_and_clearing() {
        let s = Store::open_in_memory().unwrap();
        s.record_visit("https://a.example/", "A", false, NOW).unwrap();
        s.record_visit("https://b.example/", "B", false, NOW + 100_000).unwrap();
        s.record_visit("https://a.example/", "A", false, NOW + 200_000).unwrap();
        let first_a = s.history("", None, 10).unwrap()[2].id;
        s.delete_visits(&[first_a]).unwrap();
        assert_eq!(s.history("", None, 10).unwrap().len(), 2);
        s.clear_history(NOW + 150_000).unwrap();
        let left = s.history("", None, 10).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].url, "https://b.example/");
        assert_eq!(s.top_sites(5).unwrap().len(), 1);
        s.delete_url("https://b.example/").unwrap();
        assert!(s.history("", None, 10).unwrap().is_empty());
    }

    #[test]
    fn suggestions_rank_prefix_and_frequency() {
        let s = Store::open_in_memory().unwrap();
        for i in 0..5 {
            s.record_visit("https://docs.example.org/rust", "Rust docs", false, NOW - i * 100_000).unwrap();
        }
        s.record_visit("https://www.rust-lang.org/", "Rust Programming Language", true, NOW).unwrap();
        s.record_visit("https://other.example/", "Nothing", false, NOW).unwrap();
        let got = s.suggest("rust", NOW, 5).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].url, "https://www.rust-lang.org/", "host prefix wins over frequency");
        assert!(s.suggest("   ", NOW, 5).unwrap().is_empty());
        let top = s.top_sites(2).unwrap();
        assert_eq!(top[0].url, "https://docs.example.org/rust");
    }
}
