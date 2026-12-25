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

/// At most this much of a response is read into memory. Fourteen of these at
/// once is the crawl's worst case, which is why it is not higher.
const MAX_BODY_BYTES: usize = 10_000_000;
/// At most this much of the document is parsed and kept.
const MAX_PARSE_BYTES: usize = 3_000_000;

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
    /// How many URLs per seed host may come from the site's own sitemap (0 = off).
    /// A sitemap is the site telling us where its content is, which beats
    /// guessing by following navigation menus.
    pub sitemap_pages: usize,
    /// Wall-clock budget for the sitemap pass; whatever is left is crawled from
    /// the seed pages and their links instead. Sitemaps are a bonus, not the
    /// purpose of the build.
    pub sitemap_budget: Duration,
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
            sitemap_pages: 0,
            sitemap_budget: Duration::from_secs(90),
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
    /// Sitemaps the site advertises, taken from `Sitemap:` lines that belong to
    /// the group we obey (or to any group, if none names us).
    pub sitemaps: Vec<String>,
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

        // `Sitemap:` is not scoped to a group; every well-formed line counts.
        let sitemaps: Vec<String> = body
            .lines()
            .filter_map(|line| {
                let (key, value) = line.split_once(':')?;
                let is_sitemap = key.trim().eq_ignore_ascii_case("sitemap");
                let url = value.trim();
                (is_sitemap && url.starts_with("http")).then(|| url.to_string())
            })
            .collect();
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
                sitemaps,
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
        let Some(tail) = path.get(position..) else { return false };
        match tail.find(part) {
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

/// URLs that are never worth fetching: session and account pages, site search,
/// carts and checkouts, infinite calendars and paginators, and the query
/// parameters that only track where a visitor came from.
///
/// The crawler already strips tracking parameters in `normalize_url`; this is
/// about whole families of pages that exist only to be interacted with.
pub fn is_trap(url: &url::Url) -> bool {
    let path = url.path().to_ascii_lowercase();
    let query = url.query().unwrap_or("").to_ascii_lowercase();
    const PATH_TRAPS: [&str; 22] = [
        "/login", "/signin", "/sign-in", "/signup", "/sign-up", "/register", "/account", "/accounts",
        "/cart", "/checkout", "/basket", "/session", "/logout", "/wp-login", "/wp-admin", "/user/login",
        "/auth/", "/oauth", "/password", "/reset", "/unsubscribe", "/preferences",
    ];
    if PATH_TRAPS.iter().any(|trap| path.contains(trap)) {
        return true;
    }
    // Site search and faceted browsing: thousands of near-identical pages.
    if path.contains("/search") || query.contains("q=") || query.contains("query=") {
        return true;
    }
    const QUERY_TRAPS: [&str; 10] = [
        "replytocom", "share=", "sort=", "orderby=", "filter=", "start=", "offset=", "calendar",
        "month=", "year=",
    ];
    if QUERY_TRAPS.iter().any(|trap| query.contains(trap)) {
        return true;
    }
    // `?page=` deeper than a handful of pages is a paginator loop, not content.
    if let Some(rest) = query.split("page=").nth(1) {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.parse::<u32>().map(|n| n > 3).unwrap_or(false) {
            return true;
        }
    }
    false
}

/// The page's own `rel=canonical`, resolved against its address.
///
/// Everything here slices on character boundaries: a page containing `▶` in a
/// script or a byline is normal, and a byte offset taken from a fixed window
/// would panic in the middle of it (which it did, until this was found by a real
/// crawl).
pub fn canonical_of(html: &str, base: &url::Url) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0usize;
    while let Some(offset) = lower[from..].find("rel=") {
        let at = from + offset;
        let tag_start = lower[..at].rfind('<').unwrap_or(at);
        let tag_end = lower[at..].find('>').map(|i| at + i).unwrap_or(lower.len());
        if lower[at..tag_end].contains("canonical") {
            let tag = &html[tag_start..tag_end];
            if let Some(href) = href_in(tag) {
                if let Ok(joined) = base.join(&href) {
                    if let Some(url) = extract::normalize_url(joined.as_str()) {
                        return Some(url);
                    }
                }
            }
        }
        if tag_end >= lower.len() {
            break;
        }
        from = tag_end;
    }
    None
}

fn href_in(tag: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find("href=")?;
    let rest = &tag[at + 5..];
    let quote = rest.chars().next()?;
    if quote == '"' || quote == '\'' {
        let tail = &rest[1..];
        let end = tail.find(quote)?;
        Some(tail[..end].to_string())
    } else {
        let end = rest.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(rest.len());
        Some(rest[..end].to_string())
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
        let sitemaps = Arc::clone(&self);
        sitemaps.seed_sitemaps().await;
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

    /// Asks each seeded host for its sitemap and queues a bounded number of the
    /// pages it lists. Only seed hosts are asked: a host discovered mid-crawl
    /// gets its normal link budget instead.
    ///
    /// Eight hosts are asked at a time and each request has a short timeout, so
    /// one slow or dead site cannot hold up the whole build.
    async fn seed_sitemaps(self: &Arc<Self>) {
        if self.config.sitemap_pages == 0 {
            return;
        }
        let mut hosts: Vec<String> = Vec::new();
        for seed in &self.config.seeds {
            let Some(url) = extract::normalize_url(seed) else { continue };
            let Ok(parsed) = url::Url::parse(&url) else { continue };
            let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) else { continue };
            if !hosts.contains(&host) {
                hosts.push(host);
            }
        }
        let started = Instant::now();
        let mut total = 0usize;
        for group in hosts.chunks(16) {
            if started.elapsed() > self.config.sitemap_budget {
                eprintln!("  sitemaps: budget of {}s used up", self.config.sitemap_budget.as_secs());
                break;
            }
            let mut tasks = Vec::new();
            for host in group {
                let crawler = Arc::clone(self);
                let host = host.clone();
                tasks.push(tokio::spawn(async move { crawler.sitemap_host(host).await }));
            }
            for task in tasks {
                if let Ok(added) = task.await {
                    total += added;
                }
            }
        }
        eprintln!(
            "  sitemaps: {total} page(s) queued from seeded hosts in {:.1}s",
            started.elapsed().as_secs_f32()
        );
    }

    /// One host's sitemap run. Returns how many URLs it added.
    async fn sitemap_host(self: Arc<Self>, host: String) -> usize {
        let scheme = "https";
        let robots = self.robots_for(&host, scheme).await;
        // Only sitemaps the site advertises in robots.txt. Guessing
        // `/sitemap.xml` costs one request per seed host and mostly answers 404.
        let maps = robots.sitemaps.clone();
        if maps.is_empty() {
            return 0;
        }
        let mut added = 0usize;
        for map in maps.iter().take(2) {
            if added >= self.config.sitemap_pages {
                break;
            }
            let locs = self.sitemap_locs(map).await;
            let (mut pages, indexes): (Vec<String>, Vec<String>) = locs
                .into_iter()
                .partition(|loc| !loc.to_ascii_lowercase().ends_with(".xml"));
            // One child of a sitemap index is enough: the others are usually the
            // same site in other languages or older years.
            if let Some(child) = indexes.first() {
                if added < self.config.sitemap_pages {
                    pages.extend(self.sitemap_locs(child).await);
                }
            }
            for page in pages {
                if added >= self.config.sitemap_pages {
                    break;
                }
                let Some(normalized) = extract::normalize_url(&page) else { continue };
                let Ok(parsed) = url::Url::parse(&normalized) else { continue };
                if parsed.host_str().map(|h| h.to_ascii_lowercase()).as_deref() != Some(host.as_str()) {
                    continue;
                }
                if is_trap(&parsed) {
                    continue;
                }
                let path_and_query = match parsed.query() {
                    Some(q) => format!("{}?{q}", parsed.path()),
                    None => parsed.path().to_string(),
                };
                if !robots.allowed(&path_and_query) {
                    continue;
                }
                let mut queue = self.queue.lock().unwrap();
                let mut seen = self.seen.lock().unwrap();
                if seen.insert(normalized.clone()) {
                    queue.push(Item { url: normalized, host: host.clone(), depth: 1 });
                    added += 1;
                }
            }
        }
        if added > 0 {
            eprintln!("  sitemap: {host} listed {added} page(s)");
        }
        added
    }

    /// The `<loc>` entries of a sitemap, or of a sitemap index.
    async fn sitemap_locs(&self, url: &str) -> Vec<String> {
        let request = self.client.get(url).send();
        let Ok(Ok(response)) = tokio::time::timeout(Duration::from_secs(8), request).await else {
            return Vec::new();
        };
        if !response.status().is_success() {
            return Vec::new();
        }
        let Ok(text) = response.text().await else { return Vec::new() };
        if text.len() > 16_000_000 {
            return Vec::new();
        }
        let mut locs = Vec::new();
        for chunk in text.split("<loc>").skip(1) {
            let Some(end) = chunk.find("</loc>") else { continue };
            let loc = chunk[..end].trim();
            if loc.starts_with("http") {
                locs.push(loc.to_string());
            }
            if locs.len() >= 5000 {
                break;
            }
        }
        locs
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
        // Read with a cap instead of downloading whatever the server sends.
        // A modern newspaper front page is 8 MB of HTML for 20 KB of text, and
        // the old 4 MB "too large" rule threw those pages away entirely.
        let mut response = response;
        let mut bytes: Vec<u8> = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    bytes.extend_from_slice(&chunk);
                    if bytes.len() >= MAX_BODY_BYTES {
                        break;
                    }
                }
                Ok(None) => break,
                Err(_) => {
                    self.report.lock().unwrap().errors += 1;
                    return;
                }
            }
        }
        self.bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);
        // Only the head of the document is parsed: it holds the title, the
        // metadata and the opening of the text, which is all the index keeps.
        let head = &bytes[..bytes.len().min(MAX_PARSE_BYTES)];
        let html = String::from_utf8_lossy(head).to_string();
        let page = extract::parse(&html, &parsed_url);

        if page.title.is_empty() && page.body.len() < 200 {
            self.mark(&item.url, &item.host, item.depth, "skip", "empty");
            return;
        }

        // A page that names another address as canonical is a duplicate of it.
        // Indexing both would put the same text in two results.
        if let Some(canonical) = canonical_of(&html, &parsed_url) {
            if canonical != item.url {
                self.report.lock().unwrap().duplicates += 1;
                self.mark(&item.url, &item.host, item.depth, "skip", "canonical");
                if let Ok(parsed) = url::Url::parse(&canonical) {
                    let same_host = parsed.host_str().map(|h| h.to_ascii_lowercase()) == Some(item.host.clone());
                    if same_host && !is_trap(&parsed) {
                        let mut queue = self.queue.lock().unwrap();
                        let mut seen = self.seen.lock().unwrap();
                        if seen.insert(canonical.clone()) {
                            queue.push(Item { url: canonical, host: item.host.clone(), depth: item.depth });
                        }
                    }
                }
                return;
            }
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
            if is_trap(&parsed) {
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

#[cfg(test)]
mod discovery_tests {
    use super::*;

    fn url(raw: &str) -> url::Url {
        url::Url::parse(raw).unwrap()
    }

    #[test]
    fn traps_are_skipped() {
        for raw in [
            "https://example.com/login",
            "https://example.com/account/settings",
            "https://example.com/cart",
            "https://example.com/search?q=rust",
            "https://example.com/list?page=9",
            "https://example.com/news?replytocom=12",
            "https://example.com/calendar?month=05",
        ] {
            assert!(discovery_says_trap(raw), "{raw} should be a trap");
        }
    }

    #[test]
    fn real_pages_are_not_traps() {
        for raw in [
            "https://example.com/",
            "https://en.wikipedia.org/wiki/Cricket",
            "https://www.bbc.co.uk/news/world",
            "https://docs.python.org/3/tutorial/index.html",
            "https://example.com/list?page=2",
        ] {
            assert!(!discovery_says_trap(raw), "{raw} should be allowed");
        }
    }

    fn discovery_says_trap(raw: &str) -> bool {
        is_trap(&url(raw))
    }

    #[test]
    fn canonical_is_found_and_resolved() {
        let base = url("https://example.com/a/b?x=1");
        let html = r#"<html><head><link rel="canonical" href="/a/b"></head></html>"#;
        assert_eq!(canonical_of(html, &base).as_deref(), Some("https://example.com/a/b"));
    }

    #[test]
    fn canonical_survives_multibyte_text() {
        // The string that used to panic: the play glyph is three bytes, and a
        // fixed 200-byte look-behind landed inside it.
        let filler = "▶ ".repeat(120);
        let html = format!(
            "<html><head><script>var x = \"{filler}\";</script>\
             <link href=\"https://example.com/canonical\" rel=\"canonical\"></head></html>"
        );
        let base = url("https://example.com/page");
        assert_eq!(
            canonical_of(&html, &base).as_deref(),
            Some("https://example.com/canonical")
        );
    }

    #[test]
    fn robots_patterns_survive_multibyte_paths() {
        let robots = Robots::parse("User-agent: *\nDisallow: /private\n");
        assert!(robots.allowed("/public/page"));
        assert!(!robots.allowed("/private/page"));
        // Must not panic on a path with multi-byte characters.
        let _ = robots.allowed("/ünïcode/▶");
    }

    #[test]
    fn sitemaps_come_from_robots() {
        let robots = Robots::parse(
            "User-agent: *\nDisallow:\nSitemap: https://example.com/sitemap.xml\n",
        );
        assert_eq!(robots.sitemaps, vec!["https://example.com/sitemap.xml".to_string()]);
    }
}
