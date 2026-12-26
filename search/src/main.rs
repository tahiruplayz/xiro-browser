//! XIRO Search — an independent crawler, index, ranker and search API.
//!
//!   xiro-search serve  [--db PATH] [--port N]
//!   xiro-search crawl   --seeds FILE [--max-pages N] [--per-host N] [--delay-ms N] [--depth N]
//!                        [--host-caps "host=N,..."] [--sitemaps N]
//!   xiro-search coverage [--db PATH]   (per-domain outcome of the last crawl)
//!   xiro-search index   --dir PATH          (index HTML files already on disk)
//!   xiro-search stats   [--db PATH]
//!   xiro-search compact [--db PATH]        (fold the write-ahead log into the file)
//!   xiro-search eval    --file queries.tsv
//!   xiro-search bench   [--queries N]

mod crawl;
mod db;
mod eval;
mod extract;
mod hybrid;
mod intent;
mod pages;
mod providers;
mod registry;
mod search;
mod server;
mod text;

use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::db::Store;

#[derive(Debug, Clone)]
struct Args {
    command: String,
    flags: HashMap<String, String>,
}

/// Where the SearXNG endpoint comes from, in priority order:
///
/// 1. `--searxng <url>` on the command line;
/// 2. `XIRO_SEARXNG_URL` in the environment;
/// 3. a one-line `searxng.txt` next to the index database.
///
/// All three are ways to configure a deployment. None of them require a key, an
/// account or a paid service, and none of them run by default: with no endpoint
/// configured XIRO answers from its own index and says so.
fn provider_from(args: &Args, db: &Path) -> Option<std::sync::Arc<providers::searxng::Searxng>> {
    let timeout = args.number("searxng-timeout-ms", providers::searxng::DEFAULT_TIMEOUT_MS);
    let endpoint = args
        .get("searxng")
        .map(|v| v.to_string())
        .or_else(|| std::env::var("XIRO_SEARXNG_URL").ok())
        .or_else(|| {
            let side = db.parent().unwrap_or(Path::new(".")).join("searxng.txt");
            std::fs::read_to_string(side).ok()
        });
    let endpoint = endpoint.as_deref().map(str::trim).filter(|e| !e.is_empty());
    providers::searxng::Searxng::new(endpoint, timeout).map(std::sync::Arc::new)
}

fn parse_args() -> Result<Args> {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "serve".to_string());
    let mut flags = HashMap::new();
    let mut positional = Vec::new();
    while let Some(arg) = args.next() {
        if let Some(rest) = arg.strip_prefix("--") {
            if let Some((key, value)) = rest.split_once('=') {
                flags.insert(key.to_string(), value.to_string());
            } else {
                let value = args.next().unwrap_or_else(|| "true".to_string());
                flags.insert(rest.to_string(), value);
            }
        } else {
            positional.push(arg);
        }
    }
    if !positional.is_empty() {
        flags.insert("seeds-list".to_string(), positional.join("\n"));
    }
    Ok(Args { command, flags })
}

impl Args {
    fn get(&self, key: &str) -> Option<&str> {
        self.flags.get(key).map(|s| s.as_str())
    }
    fn number(&self, key: &str, default: u64) -> u64 {
        self.get(key)
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(default)
    }
    fn db_path(&self) -> PathBuf {
        self.get("db")
            .map(PathBuf::from)
            .unwrap_or_else(|| default_data_dir().join("search.db"))
    }
}

fn default_data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("XIRO_SEARCH_DATA") {
        return PathBuf::from(dir);
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local).join("XIRO").join("search");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".local").join("share").join("xiro-search");
    }
    PathBuf::from("xiro-search-data")
}

fn open_store(args: &Args) -> Result<Store> {
    let path = args.db_path();
    let store = Store::open(&path).with_context(|| format!("opening {}", path.display()))?;
    store.ensure_vocab()?;
    Ok(store)
}

fn print_stats(store: &Store) -> Result<()> {
    let stats = store.stats()?;
    println!("documents        {}", stats.documents);
    println!("sites            {}", stats.hosts);
    println!("words indexed    {}", stats.words);
    println!("links mapped     {}", stats.links);
    println!("news pages       {}", stats.news_pages);
    println!("pages w/ images  {}", stats.pages_with_images);
    println!("pages w/ video   {}", stats.pages_with_video);
    println!("vocabulary       {}", stats.vocabulary);
    if let Some(ts) = stats.last_crawl {
        println!("last crawl       {ts}");
    }
    for (host, pages) in store.top_hosts(20)? {
        println!("  {host:<40} {pages}");
    }
    Ok(())
}

/// `--host-caps "en.wikipedia.org=600,doc.rust-lang.org=200"` — host suffix to
/// page cap.  Unknown or malformed entries are ignored so a typo cannot abort a
/// long build.
fn parse_host_caps(raw: Option<&str>) -> Vec<(String, usize)> {
    let mut caps: Vec<(String, usize)> = raw
        .unwrap_or("")
        .split(',')
        .filter_map(|pair| {
            let (host, cap) = pair.split_once('=')?;
            let host = host.trim().to_ascii_lowercase();
            let cap = cap.trim().parse::<usize>().ok()?;
            (!host.is_empty() && cap > 0).then_some((host, cap))
        })
        .collect();
    // Longest suffix first so `en.wikipedia.org` beats `wikipedia.org`.
    caps.sort_by_key(|(host, _)| std::cmp::Reverse(host.len()));
    caps
}


/// Per-domain outcome of the last crawl: what is indexed, and what was refused,
/// blocked, too thin or not HTML. This is the command the coverage report is
/// written from, so a domain can never be called "covered" because it is in a
/// seed file.
fn run_coverage(args: &Args) -> Result<()> {
    let store = open_store(args)?;
    // `--json` writes the same per-host rows as a file, so the coverage of a
    // build can be committed and diffed instead of copied out of a terminal.
    let json_path = args.get("json");
    println!("{:<34}{:>7}{:>9}{:>7}{:>7}  notes", "host", "pages", "robots", "errors", "skipped");
    let mut stmt = store.conn.prepare(
        // Driven by the frontier as well as the host table: a host that was
        // only ever blocked (robots, 403, JS shell) never gets a `hosts` row,
        // and those are exactly the hosts this command exists to report.
        "WITH all_hosts(host) AS (
             SELECT host FROM hosts
             UNION
             SELECT host FROM frontier
             WHERE host <> ''
         )
         SELECT h.host,
                (SELECT COUNT(*) FROM docs d WHERE d.host = h.host),
                (SELECT COUNT(*) FROM frontier f WHERE f.host = h.host AND f.note = 'robots'),
                (SELECT COUNT(*) FROM frontier f WHERE f.host = h.host AND f.state = 'error'),
                (SELECT COUNT(*) FROM frontier f WHERE f.host = h.host AND f.state = 'skip' AND f.note <> 'robots')
         FROM all_hosts h ORDER BY 2 DESC, 1",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, i64>(4)?,
        ))
    })?;
    let mut indexed = 0;
    let mut empty = 0;
    let mut records: Vec<(String, i64, i64, i64, i64, Option<String>)> = Vec::new();
    for row in rows {
        let (host, pages, robots, errors, skipped) = row?;
        if pages == 0 {
            empty += 1;
        } else {
            indexed += 1;
        }
        // The most common reason the host's URLs did not end up indexed.
        let note: Option<String> = store
            .conn
            .query_row(
                "SELECT note FROM frontier WHERE host = ?1 AND state IN ('skip','error') AND note <> ''
                 GROUP BY note ORDER BY COUNT(*) DESC LIMIT 1",
                rusqlite::params![host],
                |row| row.get(0),
            )
            .ok();
        println!(
            "{:<34}{:>7}{:>9}{:>7}{:>7}  {}",
            host,
            pages,
            robots,
            errors,
            skipped,
            note.clone().unwrap_or_default()
        );
        records.push((host, pages, robots, errors, skipped, note));
    }
    println!();
    println!("hosts with pages   {indexed}");
    println!("hosts with none    {empty}");
    if let Some(path) = json_path {
        let hosts: Vec<serde_json::Value> = records
            .iter()
            .map(|(host, pages, robots, errors, skipped, note)| {
                serde_json::json!({
                    "host": host,
                    "pages": pages,
                    "robots_blocked": robots,
                    "errors": errors,
                    "skipped": skipped,
                    "main_reason": note,
                })
            })
            .collect();
        let doc = serde_json::json!({
            "documents": store.count_docs().unwrap_or(0),
            "hosts_with_pages": indexed,
            "hosts_without_pages": empty,
            "hosts": hosts,
        });
        std::fs::write(&path, serde_json::to_string_pretty(&doc)?)?;
        println!("wrote {path}");
    }
    Ok(())
}

async fn run_crawl(args: &Args) -> Result<()> {
    let store = Arc::new(Mutex::new(open_store(args)?));
    let mut seeds: Vec<String> = Vec::new();
    if let Some(file) = args.get("seeds") {
        let text = std::fs::read_to_string(file)
            .with_context(|| format!("reading seed list {file}"))?;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            seeds.push(line.to_string());
        }
    }
    if let Some(inline) = args.get("seeds-list") {
        seeds.extend(inline.lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
    }
    if seeds.is_empty() {
        bail!("no seeds: pass --seeds FILE or URLs on the command line");
    }
    let config = crawl::CrawlConfig {
        seeds,
        max_pages: args.number("max-pages", 200) as usize,
        per_host_limit: args.number("per-host", 25) as usize,
        host_caps: parse_host_caps(args.get("host-caps")),
        sitemap_pages: args.number("sitemaps", 0) as usize,
        sitemap_budget: Duration::from_secs(args.number("sitemap-seconds", 90)),
        delay: Duration::from_millis(args.number("delay-ms", 1000)),
        max_depth: args.number("depth", 2) as usize,
        concurrency: args.number("concurrency", 6) as usize,
        timeout: Duration::from_secs(args.number("timeout", 20)),
        follow_external: args.get("follow-external").map(|v| v == "true").unwrap_or(false),
    };
    println!(
        "crawling {} seed(s): max {} pages, {} per host, {} ms delay, depth {}, {} sitemap page(s) per host",
        config.seeds.len(),
        config.max_pages,
        config.per_host_limit,
        config.delay.as_millis(),
        config.max_depth,
        config.sitemap_pages
    );
    let crawler = Arc::new(crawl::Crawler::new(Arc::clone(&store), config)?);
    let report = crawler.run().await?;
    println!(
        "fetched {} pages, indexed {}, refreshed {}, near-duplicates {}, noindex {}, robots-blocked {}, errors {}, non-HTML {}, {:.1} MiB in {:.1}s",
        report.fetched,
        report.indexed,
        report.updated,
        report.duplicates,
        report.noindex_skipped,
        report.robots_blocked,
        report.errors,
        report.non_html,
        report.bytes as f64 / (1024.0 * 1024.0),
        report.elapsed_ms as f64 / 1000.0
    );
    {
        let store = store.lock().unwrap();
        print_stats(&store)?;
    }
    Ok(())
}

/// Index a directory of HTML files (handy for tests and for importing an
/// existing crawl without hitting the network).
/// Folds the write-ahead log into the database file and rebuilds it, so the index
/// can be shipped as a single file. A crawl that was interrupted leaves its newest
/// pages in `<db>-wal`; copying only the main file would lose them.
fn run_compact(args: &Args) -> Result<()> {
    let path = args.db_path();
    let before = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let store = open_store(args)?;
    // Truncate first so the pages reach the file, then rewrite it densely.
    store.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    store.conn.execute_batch("VACUUM;")?;
    store.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    drop(store);
    let after = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    println!(
        "compacted {} ({:.1} MB to {:.1} MB)",
        path.display(),
        before as f64 / 1e6,
        after as f64 / 1e6
    );
    Ok(())
}

fn run_index_dir(args: &Args) -> Result<()> {
    let mut store = open_store(args)?;
    let dir = args.get("dir").context("--dir is required")?.to_string();
    let mut count = 0;
    let mut stack = vec![PathBuf::from(&dir)];
    while let Some(path) = stack.pop() {
        for entry in std::fs::read_dir(&path)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if !path.extension().map(|e| e == "html" || e == "htm").unwrap_or(false) {
                continue;
            }
            let html = std::fs::read_to_string(&path)?;
            let url = format!(
                "file://{}",
                path.strip_prefix(&dir).unwrap_or(&path).display()
            );
            let base = url::Url::parse("http://localhost/").unwrap();
            let page = extract::parse(&html, &base);
            let url = format!("http://localhost/{}", url.trim_start_matches("file://"));
            store.upsert(&url, &page, 200, "web")?;
            count += 1;
        }
    }
    store.refresh_hosts()?;
    println!("indexed {count} file(s)");
    print_stats(&store)?;
    Ok(())
}

async fn run_eval(args: &Args) -> Result<()> {
    let store = open_store(args)?;
    let file = args.get("file").context("--file queries.tsv is required")?;
    let cases = eval::load_cases_with_categories(std::path::Path::new(file))?;
    if cases.is_empty() {
        bail!("no cases in {file}");
    }
    let provider = provider_from(args, std::path::Path::new(
        args.get("db").unwrap_or("index.db"),
    ));
    let report = if provider.is_some() {
        // Same query set, measured through the path users actually hit: local
        // index and external provider running in parallel.
        let shared = Arc::new(Mutex::new(store));
        let gap = args.number("gap-ms", 0);
        let mut measured = Vec::new();
        for (index, (query, expected, _)) in cases.iter().enumerate() {
            if gap > 0 && index > 0 {
                tokio::time::sleep(Duration::from_millis(gap)).await;
            }
            measured.push((query.clone(), expected.clone()));
        }
        let mut report = eval::run_hybrid(&shared, &measured, provider).await?;
        report.categories = eval::categorise(&cases, &report.details, report.mean_ms);
        report
    } else {
        eval::run_categorised(&store, &cases)?
    };
    println!("cases            {}", report.cases);
    println!("hit@1            {:.3}", report.hit_at_1);
    println!("hit@3            {:.3}", report.hit_at_3);
    println!("hit@5            {:.3}", report.hit_at_5);
    println!("hit@10           {:.3}", report.hit_at_10);
    println!("mrr@10           {:.3}", report.mrr_at_10);
    println!("ndcg@10          {:.3}", report.ndcg_at_10);
    println!("zero-result      {}", report.zero_result_queries);
    println!("mean latency     {:.2} ms", report.mean_ms);
    if let (Some(p50), Some(p95)) = (report.p50_ms, report.p95_ms) {
        println!("p50 latency      {:.2} ms", p50);
        println!("p95 latency      {:.2} ms", p95);
    }
    if let Some(provider) = &report.provider {
        println!();
        println!("provider         {}", if provider.provider.is_empty() { "none configured" } else { &provider.provider });
        println!(
            "  states         ok {} / empty {} / timeout {} / failed {} / not-configured {}",
            provider.ok, provider.empty, provider.timeout, provider.failed, provider.not_configured
        );
        println!("  success rate   {:.3}", provider.success_rate);
        println!("  dups removed   {}", provider.duplicates_removed);
        if !provider.provider.is_empty() {
            println!("  provider p50   {:.1} ms / p95 {:.1} ms", provider.p50_ms, provider.p95_ms);
        }
    }
    if !report.categories.is_empty() {
        println!();
        println!("{:<14}{:>7}{:>9}{:>8}{:>8}{:>8}", "category", "cases", "no-result", "hit@1", "hit@5", "hit@10");
        for category in &report.categories {
            println!(
                "{:<14}{:>7}{:>9}{:>8.2}{:>8.2}{:>8.2}",
                category.name,
                category.cases,
                category.zero_results,
                category.hit_at_1,
                category.hit_at_5,
                category.hit_at_10
            );
        }
    }
    println!();
    for case in &report.details {
        match case.found_at {
            Some(index) => println!("  found@{}  {}", index + 1, case.query),
            None => println!("  MISS      {}   expected {:?}", case.query, case.expected),
        }
    }
    if let Some(out) = args.get("json") {
        std::fs::write(out, serde_json::to_string_pretty(&report)?)?;
    }
    Ok(())
}

fn run_bench(args: &Args) -> Result<()> {
    let store = open_store(args)?;
    let queries = [
        "webview2",
        "rust ownership",
        "sqlite full text search",
        "http caching",
        "javascript promises",
        "python tutorial",
        "linux kernel",
        "how does a browser work",
        "robots.txt",
        "css grid",
    ];
    let n = args.number("queries", 50) as usize;
    let mut elapsed = 0.0;
    let mut results = 0;
    for index in 0..n {
        let query = queries[index % queries.len()];
        let options = search::SearchOptions {
            page: index % 3 + 1,
            ..Default::default()
        };
        let response = search::search(&store, query, &options)?;
        elapsed += response.elapsed_ms;
        results += response.results.len();
    }
    println!(
        "{n} queries, mean {:.2} ms, {:.0} results/query",
        elapsed / n as f64,
        results as f64 / n as f64
    );
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = parse_args()?;
    match args.command.as_str() {
        "serve" => {
            let store = open_store(&args)?;
            let db_path = args.get("db").unwrap_or("index.db").to_string();
            let provider = provider_from(&args, Path::new(&db_path));
            match &provider {
                Some(searxng) => println!(
                    "web provider: SearXNG at {} ({} ms timeout)",
                    searxng.endpoint(),
                    searxng.timeout().as_millis()
                ),
                None => println!(
                    "web provider: none configured (own index only). Set --searxng, \
                     XIRO_SEARXNG_URL or search/searxng.txt to add one."
                ),
            }
            let app = Arc::new(server::App::with_provider(store, provider)?);
            let port = args.number("port", 8720) as u16;
            // Loopback by default: this is a companion process for the browser
            // and nothing else on the machine should reach it. `--host 0.0.0.0`
            // is the opt-in for a real deployment behind a proxy.
            let host = args.get("host").unwrap_or("127.0.0.1").to_string();
            let addr: std::net::SocketAddr = format!("{host}:{port}")
                .parse()
                .with_context(|| format!("bad --host/--port: {host}:{port}"))?;
            if host != "127.0.0.1" && host != "localhost" && host != "::1" {
                println!("warning: listening on {host} — put a proxy and auth in front of it");
            }
            server::serve(app, addr).await?;
        }
        "crawl" => run_crawl(&args).await?,
        "coverage" => run_coverage(&args)?,
        "index" => run_index_dir(&args)?,
        "stats" => {
            let store = open_store(&args)?;
            print_stats(&store)?;
        }
        "compact" => run_compact(&args)?,
        "eval" => run_eval(&args).await?,
        "bench" => run_bench(&args)?,
        other => bail!("unknown command {other:?}; try serve, crawl, index, compact, stats, eval, bench"),
    }
    Ok(())
}
