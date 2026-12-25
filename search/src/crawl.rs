//! The crawler: a polite breadth-first frontier that obeys robots.txt,
//! rate-limits per host, de-duplicates by normalised URL and content
//! fingerprint, and writes straight into the search index.

use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::db::{now_secs, Store};
use crate::extract::{self, Page};

pub const USER_AGENT: &str = "XiroSearchBot/0.1 (+http://127.0.0.1:8720/about)";

#[derive(Debug, Clone)]
pub struct CrawlConfig {
    pub seeds: Vec<String>,
    pub max_pages: usize,
    pub per_host_limit: usize,
    /// Per-host overrides for the page cap, longest suffix first.  A single big
    /// site (an encyclopedia, a docs tree, a book archive) can afford far more
    /// pages than a news front page, so the build gives those hosts their own
    /// ceiling instead of starving the crawl on one global number.
    pub host_caps: Vec<(String, usize)>,
    pub delay: Duration,
    pub max_depth: usize,
    pub concurrency: usize,
    pub timeout: Duration,
    pub follow_external: bool,
}

impl Default for CrawlConfig {
    fn default() -> Self {
        Self {
            seeds: Vec::new(),
            max_pages: 200,
            per_host_limit: 25,
            host_caps: Vec::new(),
            delay: Duration::from_millis(1000),
            max_depth: 2,
            concurrency: 6,
            timeout: Duration::from_secs(20),
            follow_external: false,
        }
    }
}

impl CrawlConfig {
    /// Page cap for one host: the override whose suffix matches wins, otherwise
    /// the global `per_host_limit`.
    pub fn cap_for(&self, host: &str) -> usize {
        self.host_caps
            .iter()
            .find(|(suffix, _)| host == suffix || host.ends_with(&format!(".{suffix}")))
            .map(|(_, cap)| *cap)
            .unwrap_or(self.per_host_limit)
    }
}

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct CrawlReport {
    pub fetched: usize,
    pub indexed: usize,
    pub updated: usize,
    pub duplicates: usize,
    pub noindex_skipped: usize,
    pub robots_blocked: usize,
    pub errors: usize,
    pub non_html: usize,
    pub bytes: u64,
    pub elapsed_ms: u128,
    pub per_host: Vec<(String, usize)>,
}

// ---------------------------------------------------------------- robots.txt

#[derive(Debug, Clone, Default)]
pub struct Robots {
    rules: Vec<(bool, String)>, // (allow?, pattern)
    pub crawl_delay: Option<Duration>,
}

struct Group {
    agents: Vec<String>,
    rules: Vec<(bool, String)>,
    crawl_delay: Option<Duration>,
}

impl Robots {
    /// Standard robots.txt semantics: groups are separated by `User-agent`
    /// lines, the most specific group that names our bot wins, and only if no
    /// group names us do we fall back to `*`.
    pub fn parse(body: &str) -> Self {
        let mut groups: Vec<Group> = Vec::new();
        let mut current = Group {
            agents: Vec::new(),
            rules: Vec::new(),
            crawl_delay: None,
        };
        let mut last_was_agent = false;
        for line in body.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            match key.as_str() {
                "user-agent" => {
                    if !last_was_agent && !current.agents.is_empty() {
                        groups.push(std::mem::replace(
                            &mut current,
                            Group { agents: Vec::new(), rules: Vec::new(), crawl_delay: None },
                        ));
                    }
                    current.agents.push(value.to_ascii_lowercase());
                    last_was_agent = true;
                }
                "disallow" | "allow" => {
                    last_was_agent = false;
                    if value.is_empty() {
                        continue;
                    }
                    current.rules.push((key == "allow", value.to_string()));
                }
                "crawl-delay" => {
                    last_was_agent = false;
                    if let Ok(secs) = value.parse::<f64>() {
                        current.crawl_delay = Some(Duration::from_secs_f64(secs.clamp(0.0, 30.0)));
                    }
                }
                _ => {}
            }
        }
        if !current.agents.is_empty() {
            groups.push(current);
        }

        let ours = "xirosearchbot";
        let specific = groups.iter().find(|g| {
            g.agents
                .iter()
                .any(|a| *a != "*" && (ours.contains(a.as_str()) || a.contains(ours)))
        });
        let wildcard = groups.iter().find(|g| g.agents.iter().any(|a| a == "*"));
        let chosen = specific.or(wildcard);
        match chosen {
            Some(group) => Robots {
                rules: group.rules.clone(),
                crawl_delay: group.crawl_delay,
            },
            None => Robots::default(),
        }
    }

    pub fn allowed(&self, path: &str) -> bool {
        if self.rules.is_empty() {
            return true;
        }
        let mut best: Option<(usize, bool)> = None;
        for (allow, pattern) in &self.rules {
            if pattern_matches(pattern, path) {
                let len = pattern.trim_end_matches('*').len();
                let beats = match best {
                    None => true,
                    Some((best_len, best_allow)) => {
                        len > best_len || (len == best_len && *allow && !best_allow)
                    }
                };
                if beats {
                    best = Some((len, *allow));
                }
            }
        }
        best.map(|(_, allow)| allow).unwrap_or(true)
    }
}

fn pattern_matches(pattern: &str, path: &str) -> bool {
    if pattern == "/" {
        return true;
    }
    let anchored_end = pattern.ends_with('$');
    let pattern = pattern.trim_end_matches('$');
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return if anchored_end {
            path == pattern
        } else {
            path.starts_with(pattern)
        };
    }
    let mut position = 0;
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        match path[position..].find(part) {
            Some(found) => {
                if index == 0 && found != 0 {
                    return false;
                }
                position += found + part.len();
            }
            None => return false,
        }
    }
    if anchored_end {
        path.len() == position
    } else {
        true
    }
}

// -------------------------------------------------------------------- crawler

#[derive(Debug, Clone)]
struct Item {
    url: String,
    host: String,
    depth: usize,
}

struct HostState {
    in_flight: bool,
    next_allowed: Instant,
    fetched: usize,
    robots: Option<Robots>,
    robots_done: bool,
}

enum TakeResult {
    Item(Item),
    Wait(u64),
    Done,
}

pub struct Crawler {
    store: Arc<Mutex<Store>>,
    client: reqwest::Client,
    config: CrawlConfig,
    hosts: Mutex<HashMap<String, HostState>>,
    queue: Mutex<Vec<Item>>,
    seen: Mutex<HashSet<String>>,
    report: Mutex<CrawlReport>,
    fetched: AtomicUsize,
    bytes: AtomicU64,
}

impl Crawler {
    pub fn new(store: Arc<Mutex<Store>>, config: CrawlConfig) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(config.timeout)
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .context("building HTTP client")?;
        Ok(Self {
            store,
            client,
            config,
            hosts: Mutex::new(HashMap::new()),
            queue: Mutex::new(Vec::new()),
            seen: Mutex::new(HashSet::new()),
            report: Mutex::new(CrawlReport::default()),
            fetched: AtomicUsize::new(0),
            bytes: AtomicU64::new(0),
        })
    }

    /// Seed the frontier: explicit seeds first, then anything left queued by a
    /// previous run.
    pub fn seed(&self) -> Result<()> {
        let mut queue = self.queue.lock().unwrap();
        let mut seen = self.seen.lock().unwrap();
        for seed in &self.config.seeds {
            if let Some(url) = extract::normalize_url(seed) {
                if seen.insert(url.clone()) {
                    let host = url::Url::parse(&url)
                        .ok()
                        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                        .unwrap_or_default();
                    queue.push(Item { url, host, depth: 0 });
                }
            }
        }
        {
            let store = self.store.lock().unwrap();
            let mut stmt = store.conn.prepare(
                "SELECT url, host, depth FROM frontier WHERE state = 'queued' ORDER BY rowid LIMIT 5000",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(Item {
                    url: row.get(0)?,
                    host: row.get(1)?,
                    depth: row.get(2)?,
                })
            })?;
            for item in rows {
                let item = item?;
                if seen.insert(item.url.clone()) {
                    queue.push(item);
                }
            }
        }
        Ok(())
    }

    fn mark(&self, url: &str, host: &str, depth: usize, state: &str, note: &str) {
        let store = self.store.lock().unwrap();
        let _ = store.conn.execute(
            "INSERT INTO frontier(url, host, depth, queued, state, note) VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(url) DO UPDATE SET state = excluded.state, note = excluded.note",
            rusqlite::params![url, host, depth, now_secs(), state, note],
        );
    }

    fn take_next(&self) -> TakeResult {
        let mut queue = self.queue.lock().unwrap();
        if queue.is_empty() {
            return TakeResult::Done;
        }
        let mut hosts = self.hosts.lock().unwrap();
        let now = Instant::now();
        let mut any_in_flight = false;
        let mut any_below_limit = false;
        let mut chosen = None;
        for (index, item) in queue.iter().enumerate() {
            let state = hosts.entry(item.host.clone()).or_insert_with(|| HostState {
                in_flight: false,
                next_allowed: now,
                fetched: 0,
                robots: None,
                robots_done: false,
            });
            if state.fetched < self.config.cap_for(&item.host) {
                any_below_limit = true;
            } else {
                continue;
            }
            if state.in_flight {
                any_in_flight = true;
                continue;
            }
            if state.next_allowed > now {
                continue;
            }
            state.in_flight = true;
            chosen = Some(index);
            break;
        }
        if let Some(index) = chosen {
            return TakeResult::Item(queue.remove(index));
        }
        if !any_below_limit {
            // Every queued URL belongs to a host that has used up its budget.
            // They stay marked "queued" in the frontier so a later crawl with a
            // larger --per-host budget can pick them up again.
            queue.clear();
            return TakeResult::Done;
        }
        if any_in_flight {
            TakeResult::Wait(120)
        } else {
            TakeResult::Wait(400)
        }
    }

    fn release(&self, host: &str, delay: Duration) {
        let mut hosts = self.hosts.lock().unwrap();
        if let Some(state) = hosts.get_mut(host) {
            state.in_flight = false;
            state.fetched += 1;
            state.next_allowed = Instant::now() + delay;
        }
    }

    async fn robots_for(&self, host: &str, scheme: &str) -> Robots {
        {
            let hosts = self.hosts.lock().unwrap();
            if let Some(state) = hosts.get(host) {
                if state.robots_done {
                    return state.robots.clone().unwrap_or_default();
                }
            }
        }
        let url = format!("{scheme}://{host}/robots.txt");
        let robots = match self.client.get(&url).send().await {
            Ok(response) if response.status().is_success() => {
                let text = response.text().await.unwrap_or_default();
                Robots::parse(&text)
            }
            // A missing robots.txt means "everything is allowed".
            _ => Robots::default(),
        };
        let mut hosts = self.hosts.lock().unwrap();
        let state = hosts.entry(host.to_string()).or_insert_with(|| HostState {
            in_flight: false,
            next_allowed: Instant::now(),
            fetched: 0,
            robots: None,
            robots_done: true,
        });
        state.robots = Some(robots.clone());
        state.robots_done = true;
        robots
    }

    pub async fn run(self: Arc<Self>) -> Result<CrawlReport> {
        let started = Instant::now();
        self.seed()?;
        let mut handles = Vec::new();
        for _ in 0..self.config.concurrency {
            let crawler = Arc::clone(&self);
            handles.push(tokio::spawn(async move {
                loop {
                    if crawler.fetched.load(Ordering::Relaxed) >= crawler.config.max_pages {
                        break;
                    }
                    let item = match crawler.take_next() {
                        TakeResult::Item(item) => item,
                        TakeResult::Done => break,
                        TakeResult::Wait(ms) => {
                            tokio::time::sleep(Duration::from_millis(ms)).await;
                            continue;
                        }
                    };
                    let host = item.host.clone();
                    let delay = crawler.config.delay;
                    crawler.fetch_and_index(item).await;
                    crawler.release(&host, delay);
                }
            }));
        }
        for handle in handles {
            let _ = handle.await;
        }

        let mut report = self.report.lock().unwrap().clone();
        report.fetched = self.fetched.load(Ordering::Relaxed);
        report.bytes = self.bytes.load(Ordering::Relaxed);
        report.elapsed_ms = started.elapsed().as_millis();
        {
            let mut store = self.store.lock().unwrap();
            let _ = store.refresh_hosts();
            let _ = store.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            let _ = store.set_meta("last_crawl", &now_secs().to_string());
            let mut stmt = store.conn.prepare(
                "SELECT host, COUNT(*) FROM docs GROUP BY host ORDER BY COUNT(*) DESC LIMIT 50",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as usize))
            })?;
            report.per_host = rows.filter_map(|r| r.ok()).collect();
        }
        Ok(report)
    }

    async fn fetch_and_index(&self, item: Item) {
        let parsed_url = match url::Url::parse(&item.url) {
            Ok(u) => u,
            Err(_) => {
                self.mark(&item.url, &item.host, item.depth, "skip", "bad url");
                return;
            }
        };
        let scheme = parsed_url.scheme().to_string();
        let path_and_query = match parsed_url.query() {
            Some(q) => format!("{}?{}", parsed_url.path(), q),
            None => parsed_url.path().to_string(),
        };

        let robots = self.robots_for(&item.host, &scheme).await;
        if !robots.allowed(&path_and_query) {
            self.report.lock().unwrap().robots_blocked += 1;
            self.mark(&item.url, &item.host, item.depth, "skip", "robots");
            return;
        }
        let effective_delay = robots
            .crawl_delay
            .map(|d| d.max(self.config.delay))
            .unwrap_or(self.config.delay);
        if eeff(&robots, self.config.delay) > self.config.delay {
            let mut hosts = self.hosts.lock().unwrap();
            if let Some(state) = hosts.get_mut(&item.host) {
                state.next_allowed = state.next_allowed.max(Instant::now() + effective_delay);
            }
        }

        let response = match self.client.get(&item.url).send().await {
            Ok(r) => r,
            Err(_) => {
                self.report.lock().unwrap().errors += 1;
                self.mark(&item.url, &item.host, item.depth, "error", "request failed");
                return;
            }
        };
        let status = response.status();
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let done = self.fetched.fetch_add(1, Ordering::Relaxed) + 1;
        if done % 25 == 0 {
            eprintln!("  … {done}/{} pages fetched", self.config.max_pages);
        }

        if !status.is_success() {
            self.mark(&item.url, &item.host, item.depth, "skip", &format!("http {status}"));
            if status.as_u16() >= 400 && status.as_u16() < 500 {
                self.report.lock().unwrap().errors += 1;
            }
            return;
        }
        if !content_type.contains("text/html") && !content_type.contains("application/xhtml") {
            self.report.lock().unwrap().non_html += 1;
            self.mark(&item.url, &item.host, item.depth, "skip", "not html");
            return;
        }
        let bytes = match response.bytes().await {
            Ok(b) => b,
            Err(_) => {
                self.report.lock().unwrap().errors += 1;
                return;
            }
        };
        if bytes.len() > 4_000_000 {
            self.mark(&item.url, &item.host, item.depth, "skip", "too large");
            return;
        }
        self.bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);
        let html = String::from_utf8_lossy(&bytes).to_string();
        let page = extract::parse(&html, &parsed_url);

        if page.title.is_empty() && page.body.len() < 200 {
            self.mark(&item.url, &item.host, item.depth, "skip", "empty");
            return;
        }

        let kind = classify(&page, &parsed_url);
        if page.noindex {
            self.report.lock().unwrap().noindex_skipped += 1;
        } else {
            let mut store = self.store.lock().unwrap();
            match store.upsert(&item.url, &page, status.as_u16(), kind) {
                Ok(result) => {
                    let mut report = self.report.lock().unwrap();
                    if result.duplicate_of.is_some() {
                        report.duplicates += 1;
                    } else if result.updated {
                        report.updated += 1;
                    } else {
                        report.indexed += 1;
                    }
                }
                Err(_) => {
                    self.report.lock().unwrap().errors += 1;
                }
            }
        }
        self.mark(&item.url, &item.host, item.depth, "done", "");

        if page.nofollow || item.depth >= self.config.max_depth {
            return;
        }
        self.enqueue_links(&page, &parsed_url, item.depth + 1);
    }

    fn enqueue_links(&self, page: &Page, base: &url::Url, depth: usize) {
        let base_host = base.host_str().unwrap_or_default().to_ascii_lowercase();
        let mut queue = self.queue.lock().unwrap();
        let mut seen = self.seen.lock().unwrap();
        let mut hosts = self.hosts.lock().unwrap();
        for link in &page.links {
            let Some(url) = extract::normalize_url(&link.url) else {
                continue;
            };
            let Ok(parsed) = url::Url::parse(&url) else {
                continue;
            };
            let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
            let same_host = host == base_host;
            if !same_host && !self.config.follow_external {
                continue;
            }
            // Skip obvious non-pages.
            let path = parsed.path().to_ascii_lowercase();
            if [".jpg", ".jpeg", ".png", ".gif", ".svg", ".webp", ".mp4", ".mp3", ".zip", ".gz",
                ".pdf", ".css", ".js", ".ico", ".woff", ".woff2", ".xml", ".json"]
                .iter()
                .any(|ext| path.ends_with(ext))
            {
                continue;
            }
            if path.contains("/search") || path.contains("/login") || path.contains("/signin") {
                continue;
            }
            if !same_host {
                // External links only count towards discovery: give each host a
                // small budget so the crawl stays balanced.
                let state = hosts.entry(host.clone()).or_insert_with(|| HostState {
                    in_flight: false,
                    next_allowed: Instant::now(),
                    fetched: self.config.per_host_limit, // no direct crawling
                    robots: None,
                    robots_done: false,
                });
                let _ = state;
            }
            if seen.insert(url.clone()) {
                queue.push(Item { url, host, depth });
            }
        }
    }
}

fn eeff(robots: &Robots, base: Duration) -> Duration {
    robots.crawl_delay.map(|d| d.max(base)).unwrap_or(base)
}

/// Decide whether a page is article-like (news), a gallery or a video page.
/// Only real page signals are used; nothing is invented.
fn classify(page: &Page, url: &url::Url) -> &'static str {
    let path = url.path().to_ascii_lowercase();
    if page.video.is_some() || path.contains("/video") || page.og_type.contains("video") {
        return "video";
    }
    let newsish = page.og_type.eq_ignore_ascii_case("article")
        || page.published_at.is_some()
        || ["/news/", "/blog/", "/2025/", "/2026/", "/post/", "/article"]
            .iter()
            .any(|p| path.contains(p));
    if newsish {
        return "news";
    }
    if page.image.is_some() && page.body.split_whitespace().count() < 120 {
        return "image";
    }
    "web"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn robots_star_disallow() {
        let r = Robots::parse("User-agent: *\nDisallow: /private/\nAllow: /private/public\n");
        assert!(r.allowed("/docs"));
        assert!(!r.allowed("/private/secret"));
        assert!(r.allowed("/private/public/page"));
    }

    #[test]
    fn robots_specific_agent_overrides_star() {
        let body = "User-agent: *\nDisallow: /\n\nUser-agent: XiroSearchBot\nDisallow: /admin\n";
        let r = Robots::parse(body);
        assert!(r.allowed("/docs"), "our own group should win");
        assert!(!r.allowed("/admin/x"));
    }

    #[test]
    fn robots_crawl_delay() {
        let r = Robots::parse("User-agent: *\nCrawl-delay: 5\n");
        assert_eq!(r.crawl_delay, Some(Duration::from_secs(5)));
    }

    #[test]
    fn wildcard_patterns() {
        assert!(pattern_matches("/w/*", "/w/index.php"));
        assert!(pattern_matches("/*.pdf$", "/files/a.pdf"));
        assert!(!pattern_matches("/*.pdf$", "/files/a.pdf.zip"));
        assert!(!pattern_matches("/wiki", "/w"));
    }

    #[test]
    fn classifies_articles() {
        let url = url::Url::parse("https://example.com/blog/post-1").unwrap();
        let page = Page {
            published_at: Some(1_700_000_000),
            ..Default::default()
        };
        assert_eq!(classify(&page, &url), "news");
    }
}
