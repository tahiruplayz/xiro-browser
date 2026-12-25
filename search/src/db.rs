//! SQLite storage for XIRO Search: documents, the full-text index, the link
//! graph, per-host statistics and the (local, private) query log.

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

use crate::extract::{self, Page};
use crate::text;

/// How much of a page's text is stored. Two thousand words fill a result snippet
/// many times over, and the text is stored twice (row plus full-text index), so an
/// uncapped multi-thousand-page crawl runs to hundreds of megabytes for no gain.
pub const MAX_BODY_CHARS: usize = 3_000;
/// Outbound links kept per page. A Wikipedia article links to hundreds of pages;
/// the link graph is the single largest table, and sixty links already give the
/// ranking plenty to work with (and the crawler plenty to follow).
pub const MAX_LINKS_PER_PAGE: usize = 40;
/// Meta descriptions longer than this are noise.
pub const MAX_DESCRIPTION_CHARS: usize = 400;
/// Anchor text and heading lists are ranking hints, not page content; the useful
/// part of both is a few hundred characters.
pub const MAX_ANCHORS_CHARS: usize = 900;
pub const MAX_HEADINGS_CHARS: usize = 400;

fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut cut = String::with_capacity(limit + 8);
    for (taken, ch) in text.chars().enumerate() {
        if taken >= limit {
            break;
        }
        cut.push(ch);
    }
    cut.push('\u{2026}');
    cut
}

pub struct Store {
    pub conn: Connection,
}

#[derive(Debug, Clone)]
pub struct Upserted {
    pub id: i64,
    pub updated: bool,
    pub duplicate_of: Option<String>,
}

#[derive(Debug, Clone)]
pub struct StoredDoc {
    pub id: i64,
    pub url: String,
    pub host: String,
    pub path: String,
    pub title: String,
    pub description: String,
    pub body: String,
    pub headings: String,
    pub lang: String,
    pub site: String,
    pub kind: String,
    pub image: Option<String>,
    pub video: Option<String>,
    pub favicon: Option<String>,
    pub author: String,
    pub published_at: Option<i64>,
    pub fetched_at: i64,
    pub words: i64,
}

const SCHEMA: &str = r#"
-- The page cache is bounded: 8 MB is several times the working set of these
-- queries, and the index is read through a memory map for the rest. The old
-- 64 MB limit was a lot of RAM for a sidecar process on an 8 GB machine.
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA cache_size = -8192;
PRAGMA mmap_size = 268435456;
PRAGMA temp_store = MEMORY;

CREATE TABLE IF NOT EXISTS docs (
    id           INTEGER PRIMARY KEY,
    url          TEXT NOT NULL UNIQUE,
    host         TEXT NOT NULL,
    path         TEXT NOT NULL,
    title        TEXT NOT NULL,
    description  TEXT NOT NULL,
    body         TEXT NOT NULL,
    headings     TEXT NOT NULL,
    anchors      TEXT NOT NULL,
    lang         TEXT NOT NULL,
    site         TEXT NOT NULL,
    author       TEXT NOT NULL,
    published_at INTEGER,
    fetched_at   INTEGER NOT NULL,
    kind         TEXT NOT NULL,
    image        TEXT,
    video        TEXT,
    favicon      TEXT,
    simhash      INTEGER NOT NULL,
    words        INTEGER NOT NULL,
    status       INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS docs_host ON docs(host);
CREATE INDEX IF NOT EXISTS docs_kind ON docs(kind);
CREATE INDEX IF NOT EXISTS docs_published ON docs(published_at);

CREATE VIRTUAL TABLE IF NOT EXISTS docs_fts USING fts5(
    title, headings, body, anchors, stems,
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TABLE IF NOT EXISTS links (
    src    INTEGER NOT NULL,
    dst    TEXT NOT NULL,
    anchor TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS links_src ON links(src);
CREATE INDEX IF NOT EXISTS links_dst ON links(dst);

CREATE TABLE IF NOT EXISTS hosts (
    host      TEXT PRIMARY KEY,
    pages     INTEGER NOT NULL DEFAULT 0,
    inbound   INTEGER NOT NULL DEFAULT 0,
    score     REAL NOT NULL DEFAULT 0,
    last_ok   INTEGER
);

CREATE TABLE IF NOT EXISTS frontier (
    url      TEXT PRIMARY KEY,
    host     TEXT NOT NULL,
    depth    INTEGER NOT NULL,
    queued   INTEGER NOT NULL,
    state    TEXT NOT NULL,
    note     TEXT
);
CREATE INDEX IF NOT EXISTS frontier_state ON frontier(state, host);

CREATE TABLE IF NOT EXISTS queries (
    q    TEXT PRIMARY KEY,
    n    INTEGER NOT NULL DEFAULT 1,
    last INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS query_pairs (
    a TEXT NOT NULL,
    b TEXT NOT NULL,
    n INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (a, b)
);

CREATE TABLE IF NOT EXISTS crawl_meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        let conn = Connection::open(path)
            .with_context(|| format!("opening search database {}", path.display()))?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    pub fn count_docs(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM docs", [], |row| row.get(0))?)
    }

    pub fn count_hosts(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(DISTINCT host) FROM docs", [], |row| row.get(0))?)
    }

    /// Insert or refresh one crawled page.  Returns the row id and, when the
    /// page duplicates an already indexed document, that document's URL.
    ///
    /// Only the first [`MAX_BODY_CHARS`] characters of a page are kept. The text is
    /// stored twice (the row and the full-text index), so an uncapped crawl of a
    /// few thousand pages runs into hundreds of megabytes for no gain: snippets
    /// come from the opening of a page anyway, and a term that only appears in the
    /// last paragraph of a long article is not what should rank it.
    pub fn upsert(&mut self, url: &str, page: &Page, status: u16, kind: &str) -> Result<Upserted> {
        let page = Page {
            body: truncate_chars(&page.body, MAX_BODY_CHARS),
            description: truncate_chars(&page.description, MAX_DESCRIPTION_CHARS),
            anchors: truncate_chars(&page.anchors, MAX_ANCHORS_CHARS),
            headings: truncate_chars(&page.headings, MAX_HEADINGS_CHARS),
            ..page.clone()
        };
        let parsed = url::Url::parse(url).context("bad url")?;
        let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
        let path = parsed.path().to_string();
        let now = now_secs();
        let sim = text::simhash(&text::tokenize(&format!(
            "{} {} {}",
            page.title, page.description, page.body
        )));
        // Stems are stored for the short, high-signal fields only. The body is
        // matched through its own column plus the stemmed forms the query adds,
        // and a stemmed copy of every body doubles the largest table.
        let stems = format!(
            "{} {} {}",
            text::stem_stream(&page.title),
            text::stem_stream(&page.headings),
            text::stem_stream(&page.anchors)
        );
        let existing: Option<i64> = self
            .conn
            .query_row("SELECT id FROM docs WHERE url = ?1", params![url], |row| row.get(0))
            .optional()?;

        // Near-duplicate detection over the whole (small) corpus.
        let mut duplicate_of = None;
        if existing.is_none() {
            let mut stmt = self.conn.prepare(
                "SELECT url, simhash FROM docs WHERE words > 20 ORDER BY fetched_at DESC LIMIT 20000",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (other_url, other_sim) = row?;
                if text::hamming(sim, other_sim) <= 3 {
                    duplicate_of = Some(other_url);
                    break;
                }
            }
        }

        let (id, updated) = match existing {
            Some(id) => {
                self.conn.execute(
                    "UPDATE docs SET host=?2, path=?3, title=?4, description=?5, body=?6, headings=?7,
                     anchors=?8, lang=?9, site=?10, author=?11, published_at=?12, fetched_at=?13,
                     kind=?14, image=?15, video=?16, favicon=?17, simhash=?18, words=?19, status=?20
                     WHERE id=?1",
                    params![
                        id,
                        host,
                        path,
                        page.title,
                        page.description,
                        page.body,
                        page.headings,
                        page.anchors,
                        page.lang,
                        page.site_name,
                        page.author,
                        page.published_at,
                        now,
                        kind,
                        page.image,
                        page.video,
                        page.favicon,
                        sim,
                        page.word_count as i64,
                        status as i64
                    ],
                )?;
                self.conn
                    .execute("DELETE FROM docs_fts WHERE rowid = ?1", params![id])?;
                (id, true)
            }
            None => {
                self.conn.execute(
                    "INSERT INTO docs(url, host, path, title, description, body, headings, anchors, lang,
                      site, author, published_at, fetched_at, kind, image, video, favicon, simhash, words, status)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
                    params![
                        url,
                        host,
                        path,
                        page.title,
                        page.description,
                        page.body,
                        page.headings,
                        page.anchors,
                        page.lang,
                        page.site_name,
                        page.author,
                        page.published_at,
                        now,
                        kind,
                        page.image,
                        page.video,
                        page.favicon,
                        sim,
                        page.word_count as i64,
                        status as i64
                    ],
                )?;
                let id = self.conn.last_insert_rowid();
                self.conn.execute(
                    "INSERT INTO hosts(host, pages, inbound, score, last_ok) VALUES (?1, 0, 0, 0, ?2)
                     ON CONFLICT(host) DO UPDATE SET last_ok = excluded.last_ok",
                    params![host, now],
                )?;
                (id, false)
            }
        };

        self.conn.execute(
            "INSERT INTO docs_fts(rowid, title, headings, body, anchors, stems)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![id, page.title, page.headings, page.body, page.anchors, stems],
        )?;

        self.conn.execute("DELETE FROM links WHERE src = ?1", params![id])?;
        {
            let mut stmt = self
                .conn
                .prepare("INSERT INTO links(src, dst, anchor) VALUES (?1, ?2, ?3)")?;
            for link in page.links.iter().take(MAX_LINKS_PER_PAGE) {
                if let Some(dst) = extract::normalize_url(&link.url) {
                    stmt.execute(params![id, dst, link.text])?;
                }
            }
        }
        Ok(Upserted {
            id,
            updated,
            duplicate_of,
        })
    }

    /// Recompute per-host page counts and inbound-link scores.  Cheap enough to
    /// run at the end of every crawl batch.  The log curve is computed here
    /// rather than in SQL so the query works on SQLite builds without the
    /// optional math functions.
    pub fn refresh_hosts(&mut self) -> Result<()> {
        self.conn.execute_batch(
            "UPDATE hosts SET pages = (SELECT COUNT(*) FROM docs WHERE docs.host = hosts.host);",
        )?;
        // One pass over `links`, not one pass per host.
        //
        // This used to run `links.dst LIKE '%' || host || '/%'` once for every
        // host, which no index can answer: a 4 000-page crawl with 200 hosts and
        // a quarter of a million links meant tens of millions of substring
        // comparisons, and it took longer than the crawl itself. SQLite cannot
        // parse a URL, but it can cut the authority out of the string once.
        self.conn.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS inbound_by_host(host TEXT PRIMARY KEY, links INTEGER);
             DELETE FROM inbound_by_host;
             INSERT INTO inbound_by_host(host, links)
             SELECT host, COUNT(*) FROM (
                 SELECT CASE
                            WHEN instr(rest, '/') > 0 THEN substr(rest, 1, instr(rest, '/') - 1)
                            ELSE rest
                        END AS host
                 FROM (
                     SELECT substr(LOWER(dst), instr(dst, '://') + 3) AS rest
                     FROM links
                     WHERE instr(dst, '://') > 0
                 )
             )
             WHERE host <> ''
             GROUP BY host;",
        )?;
        self.conn.execute_batch(
            "UPDATE hosts SET
                 inbound = COALESCE((SELECT links FROM inbound_by_host b WHERE b.host = hosts.host), 0);",
        )?;
        // The score is a log curve over the inbound count, clamped to 1.
        let mut rows: Vec<(String, i64)> = Vec::new();
        {
            let mut stmt = self.conn.prepare("SELECT host, inbound FROM hosts")?;
            let iter = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))?;
            for row in iter {
                rows.push(row?);
            }
        }
        for (host, count) in rows {
            let score = if count <= 0 {
                0.0
            } else {
                (1.0f64 + count as f64).ln() / 200.0f64.ln()
            };
            self.conn.execute(
                "UPDATE hosts SET score = MIN(1.0, ?2) WHERE host = ?1",
                params![host, score],
            )?;
        }
        Ok(())
    }

    pub fn host_score(&self, host: &str) -> Result<f64> {
        Ok(self
            .conn
            .query_row("SELECT score FROM hosts WHERE host = ?1", params![host], |row| {
                row.get::<_, f64>(0)
            })
            .optional()?
            .unwrap_or(0.0))
    }

    pub fn log_query(&mut self, q: &str) -> Result<()> {
        let q = q.trim().to_lowercase();
        if q.is_empty() {
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO queries(q, n, last) VALUES (?1, 1, ?2)
             ON CONFLICT(q) DO UPDATE SET n = n + 1, last = excluded.last",
            params![q, now_secs()],
        )?;
        Ok(())
    }

    pub fn log_follow_up(&mut self, a: &str, b: &str) -> Result<()> {
        let (a, b) = (a.trim().to_lowercase(), b.trim().to_lowercase());
        if a.is_empty() || b.is_empty() || a == b {
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO query_pairs(a, b, n) VALUES (?1, ?2, 1)
             ON CONFLICT(a, b) DO UPDATE SET n = n + 1",
            params![a, b],
        )?;
        Ok(())
    }

    pub fn recent_queries(&self, limit: usize) -> Result<Vec<(String, i64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT q, n FROM queries ORDER BY last DESC LIMIT ?1")?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The vocabulary table exposed by SQLite's own FTS5 module: exact term
    /// frequencies, which drive spelling correction and suggestions.
    pub fn vocab_prefix(&self, prefix: &str, limit: usize) -> Result<Vec<(String, i64)>> {
        let end = prefix_range_end(prefix);
        let mut stmt = self.conn.prepare(
            "SELECT term, doc FROM docs_vocab WHERE term >= ?1 AND term < ?2 ORDER BY doc DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![prefix, end, limit as i64], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn vocab_term(&self, term: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row("SELECT doc FROM docs_vocab WHERE term = ?1", params![term], |row| {
                row.get::<_, i64>(0)
            })
            .optional()?)
    }

    pub fn ensure_vocab(&self) -> Result<()> {
        // fts5vocab is created on demand so that the schema stays portable.
        let exists: Option<String> = self
            .conn
            .query_row(
                "SELECT name FROM sqlite_master WHERE name = 'docs_vocab'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            self.conn
                .execute_batch("CREATE VIRTUAL TABLE docs_vocab USING fts5vocab('docs_fts', 'row');")?;
        }
        Ok(())
    }

    /// Whether any page from `domain` (or a sub-domain of it) is in the index.
    ///
    /// A navigational answer uses this to tell the reader the truth: the site is
    /// indexed, or it is an official address XIRO has no pages for.
    pub fn domain_is_indexed(&self, domain: &str) -> Result<bool> {
        let found: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM docs WHERE host = ?1 OR host LIKE '%.' || ?1 LIMIT 1",
                params![domain],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn get_doc(&self, id: i64) -> Result<Option<StoredDoc>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id,url,host,path,title,description,body,headings,lang,site,kind,image,video,
                        favicon,author,published_at,fetched_at,words FROM docs WHERE id=?1",
                params![id],
                |row| {
                    Ok(StoredDoc {
                        id: row.get(0)?,
                        url: row.get(1)?,
                        host: row.get(2)?,
                        path: row.get(3)?,
                        title: row.get(4)?,
                        description: row.get(5)?,
                        body: row.get(6)?,
                        headings: row.get(7)?,
                        lang: row.get(8)?,
                        site: row.get(9)?,
                        kind: row.get(10)?,
                        image: row.get(11)?,
                        video: row.get(12)?,
                        favicon: row.get(13)?,
                        author: row.get(14)?,
                        published_at: row.get(15)?,
                        fetched_at: row.get(16)?,
                        words: row.get(17)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO crawl_meta(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM crawl_meta WHERE key = ?1", params![key], |row| {
                row.get::<_, String>(0)
            })
            .optional()?)
    }

    pub fn stats(&self) -> Result<Stats> {
        let docs: i64 = self.conn.query_row("SELECT COUNT(*) FROM docs", [], |r| r.get(0))?;
        let hosts: i64 =
            self.conn.query_row("SELECT COUNT(DISTINCT host) FROM docs", [], |r| r.get(0))?;
        let words: i64 = self
            .conn
            .query_row("SELECT COALESCE(SUM(words),0) FROM docs", [], |r| r.get(0))?;
        let links: i64 = self.conn.query_row("SELECT COUNT(*) FROM links", [], |r| r.get(0))?;
        let news: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM docs WHERE published_at IS NOT NULL", [], |r| {
                r.get(0)
            })?;
        let images: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM docs WHERE image IS NOT NULL", [], |r| r.get(0))?;
        let videos: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM docs WHERE video IS NOT NULL", [], |r| r.get(0))?;
        let fetched_max: Option<i64> = self
            .conn
            .query_row("SELECT MAX(fetched_at) FROM docs", [], |r| r.get(0))
            .optional()?
            .flatten();
        let terms: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM docs_vocab", [], |r| r.get(0))
            .unwrap_or(0);
        Ok(Stats {
            documents: docs,
            hosts,
            words,
            links,
            news_pages: news,
            pages_with_images: images,
            pages_with_video: videos,
            vocabulary: terms,
            last_crawl: fetched_max,
        })
    }

    pub fn top_hosts(&self, limit: usize) -> Result<Vec<(String, i64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT host, pages FROM hosts WHERE pages > 0 ORDER BY pages DESC LIMIT ?1")?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Stats {
    pub documents: i64,
    pub hosts: i64,
    pub words: i64,
    pub links: i64,
    pub news_pages: i64,
    pub pages_with_images: i64,
    pub pages_with_video: i64,
    pub vocabulary: i64,
    pub last_crawl: Option<i64>,
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Exclusive upper bound for a prefix scan: increment the last character.
fn prefix_range_end(prefix: &str) -> String {
    let mut chars: Vec<char> = prefix.chars().collect();
    while let Some(last) = chars.pop() {
        let mut code = last as u32 + 1;
        if let Some(next) = char::from_u32(code) {
            if next != '\u{0}' {
                chars.push(next);
                let mut s: String = chars.into_iter().collect();
                // Strip the surrogate range that unicode61 will never produce.
                while s.ends_with('\u{10FFFF}') {
                    s.pop();
                }
                code = 0;
                let _ = code;
                return s;
            }
        }
    }
    "\u{10FFFF}".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Store {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        Store { conn }
    }

    fn page(title: &str, body: &str) -> Page {
        Page {
            title: title.into(),
            description: format!("About {title}."),
            body: body.into(),
            word_count: body.split_whitespace().count(),
            lang: "en".into(),
            ..Default::default()
        }
    }

    #[test]
    fn stores_and_counts() {
        let mut store = mem();
        store.upsert("https://example.com/a", &page("Alpha", "alpha body text"), 200, "web").unwrap();
        store.upsert("https://example.com/b", &page("Beta", "beta body text"), 200, "web").unwrap();
        store.ensure_vocab().unwrap();
        let stats = store.stats().unwrap();
        assert_eq!(stats.documents, 2);
        assert_eq!(stats.hosts, 1);
        assert!(stats.vocabulary > 0);
    }

    #[test]
    fn detects_duplicates() {
        let mut store = mem();
        let body = "the quick brown fox jumps over the lazy dog again and again in the park, \
which is exactly the sort of sentence that a crawler meets twice when two sites mirror \
the same article text without changing a single word of it";
        store.upsert("https://a.example/x", &page("Same", body), 200, "web").unwrap();
        let second = store
            .upsert("https://b.example/y", &page("Same", body), 200, "web")
            .unwrap();
        assert_eq!(second.duplicate_of.as_deref(), Some("https://a.example/x"));
    }

    #[test]
    fn prefix_bounds_are_exclusive() {
        assert_eq!(prefix_range_end("rus"), "rut");
        assert_eq!(prefix_range_end("z"), "{");
    }
}
