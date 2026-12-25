//! The navigational registry: brands, their official addresses, and what each
//! site is.
//!
//! XIRO Search crawls what it is allowed to crawl, and a good number of popular
//! sites refuse an HTML crawler outright. That is why typing `youtube` used to
//! return pages that merely *mention* YouTube: there was nothing else to rank.
//! The fix is not to pretend those pages exist — it is to know the official
//! address and say so.
//!
//! A registry entry is an address and a one-line description. It never carries
//! page text, word counts, publish dates or a crawl status. [`crate::search`]
//! marks it `source: "registry"` and the UI shows "official site" instead of a
//! missed page, so a registry answer can never be mistaken for indexed content.
//!
//! The data lives in `search/data/sites.tsv` so adding a site is a one-line
//! change and not a change to any ranking code.

use std::collections::HashMap;
use std::sync::OnceLock;

/// Raw table, compiled into the binary.
const SITES: &str = include_str!("../data/sites.tsv");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub url: String,
    pub title: String,
    /// Registrable host without a leading `www.`, e.g. `github.com`.
    pub domain: String,
    pub aliases: Vec<String>,
    pub category: String,
    pub blurb: String,
}

impl Site {
    /// True when `host` is this site or one of its sub-domains.
    pub fn covers(&self, host: &str) -> bool {
        let host = host.trim_start_matches("www.").to_ascii_lowercase();
        host == self.domain || host.ends_with(&format!(".{}", self.domain))
    }
}

pub struct Registry {
    sites: Vec<Site>,
    by_alias: HashMap<String, usize>,
    by_domain: HashMap<String, usize>,
}

impl Registry {
    pub fn len(&self) -> usize {
        self.sites.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sites.is_empty()
    }

    pub fn sites(&self) -> &[Site] {
        &self.sites
    }

    /// Look up a whole query string that is one of a site's aliases.
    pub fn by_alias(&self, alias: &str) -> Option<&Site> {
        self.by_alias.get(alias).map(|idx| &self.sites[*idx])
    }

    /// Look up by host, with or without `www.`, e.g. `github.com`.
    pub fn by_domain(&self, host: &str) -> Option<&Site> {
        let host = host.trim().trim_end_matches('/').to_ascii_lowercase();
        let host = host.trim_start_matches("https://").trim_start_matches("http://");
        let host = host.trim_start_matches("www.");
        self.by_domain.get(host).map(|idx| &self.sites[*idx])
    }

    /// Nearest alias within a small edit distance: this is what makes
    /// `yotube` and `gogle` resolve without a spell-checker or a network call.
    ///
    /// Only single-word aliases of five characters or more are considered, the
    /// budget is 1 edit below ten characters and 2 above, and a tie is no
    /// match — guessing between two brands is worse than showing nothing.
    pub fn nearest(&self, word: &str) -> Option<(&Site, usize)> {
        if word.len() < 5 {
            return None;
        }
        // For a phrase ("stack overflw") the first word has to be right: that
        // keeps a fuzzy match from wandering onto a different two-word brand.
        let phrase_head = if word.contains(' ') {
            word.split_whitespace().next().unwrap_or("")
        } else {
            ""
        };
        let budget = if word.len() >= 10 { 2 } else { 1 };
        let mut best: Option<(&Site, usize)> = None;
        let mut tie = false;
        for site in &self.sites {
            for alias in &site.aliases {
                if alias.len() < 5 {
                    continue;
                }
                if alias.contains(' ') != word.contains(' ') {
                    continue;
                }
                if !phrase_head.is_empty()
                    && alias.split_whitespace().next().unwrap_or("") != phrase_head
                {
                    continue;
                }
                let distance = edit_distance(word, alias);
                if distance == 0 || distance > budget {
                    continue;
                }
                match best {
                    None => best = Some((site, distance)),
                    Some((_, d)) if distance < d => {
                        best = Some((site, distance));
                        tie = false;
                    }
                    Some((other, d)) if distance == d && other.url != site.url => tie = true,
                    _ => {}
                }
            }
        }
        if tie {
            None
        } else {
            best
        }
    }
}

/// Strip the noise people type around a site name: `open reddit`,
/// `www.github.com`, `visit  youtube . com`.
pub fn normalise(raw: &str) -> String {
    let mut text = raw.trim().to_lowercase();
    text = text.replace(['“', '”', '"', '\''], " ");
    for prefix in [
        "open ",
        "go to ",
        "goto ",
        "visit ",
        "navigate to ",
        "launch ",
        "take me to ",
        "open up ",
        "show me ",
    ] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = rest.to_string();
        }
    }
    text = text.trim().trim_start_matches("www.").to_string();
    // "youtube . com" and "youtube. com" are the same request as "youtube.com".
    while text.contains(" .") || text.contains(". ") {
        text = text.replace(" .", ".").replace(". ", ".");
    }
    text.trim_end_matches('/').trim().to_string()
}

/// Levenshtein with adjacent transpositions counted as one edit (OSA).
///
/// Swapped letters are the most common typo there is — `discrod`, `yotuube` —
/// and plain Levenshtein charges two for them, which would put the most likely
/// misspellings just outside the budget.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut rows: Vec<Vec<usize>> = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=b.len() {
        rows[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            let mut best = (rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1)
                .min(rows[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }
    rows[a.len()][b.len()]
}

fn parse(raw: &str) -> Vec<Site> {
    let mut sites = Vec::new();
    for line in raw.lines() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 5 {
            continue;
        }
        let url = fields[0].trim().to_string();
        let domain = url
            .split("://")
            .nth(1)
            .unwrap_or(&url)
            .split('/')
            .next()
            .unwrap_or("")
            .trim_start_matches("www.")
            .to_ascii_lowercase();
        if domain.is_empty() {
            continue;
        }
        let aliases = fields[2]
            .split(',')
            .map(|a| a.trim().to_ascii_lowercase())
            .filter(|a| !a.is_empty())
            .collect();
        sites.push(Site {
            url,
            title: fields[1].trim().to_string(),
            domain,
            aliases,
            category: fields[3].trim().to_string(),
            blurb: fields[4].trim().to_string(),
        });
    }
    sites
}

pub fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let sites = parse(SITES);
        let mut by_alias = HashMap::new();
        let mut by_domain: HashMap<String, usize> = HashMap::new();
        for (idx, site) in sites.iter().enumerate() {
            by_domain.insert(site.domain.clone(), idx);
            for alias in &site.aliases {
                by_alias.entry(alias.clone()).or_insert(idx);
            }
        }
        Registry {
            sites,
            by_alias,
            by_domain,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_parses_and_is_not_tiny() {
        let reg = registry();
        assert!(reg.len() >= 200, "registry has only {} sites", reg.len());
        for site in reg.sites() {
            assert!(site.url.starts_with("https://"), "{} is not https", site.url);
            assert!(!site.title.is_empty());
            assert!(!site.domain.is_empty());
        }
    }

    #[test]
    fn brands_resolve_from_their_name() {
        let reg = registry();
        for (query, expected) in [
            ("youtube", "https://www.youtube.com/"),
            ("github", "https://github.com/"),
            ("google", "https://www.google.com/"),
            ("wikipedia", "https://www.wikipedia.org/"),
            ("reddit", "https://www.reddit.com/"),
            ("stackoverflow", "https://stackoverflow.com/"),
            ("roblox", "https://www.roblox.com/"),
            ("twitch", "https://www.twitch.tv/"),
            ("discord", "https://discord.com/"),
            ("minecraft", "https://www.minecraft.net/"),
            ("steam", "https://store.steampowered.com/"),
            ("netflix", "https://www.netflix.com/"),
            ("chatgpt", "https://chatgpt.com/"),
        ] {
            let site = reg.by_alias(query).unwrap_or_else(|| panic!("{query} missing"));
            assert_eq!(site.url, expected, "{query}");
        }
    }

    #[test]
    fn domains_and_prefixes_resolve() {
        let reg = registry();
        for raw in ["github.com", "www.github.com", "https://github.com", "open github"] {
            let key = normalise(raw);
            let site = reg
                .by_alias(&key)
                .or_else(|| reg.by_domain(&key))
                .unwrap_or_else(|| panic!("{raw} did not resolve"));
            assert!(site.url.contains("github"), "{raw} -> {}", site.url);
        }
    }

    #[test]
    fn misspellings_resolve_but_rubbish_does_not() {
        let reg = registry();
        for (typo, expected) in [
            ("yotube", "youtube"),
            ("gogleh", "google"),
            ("wikipediaa", "wikipedia"),
            ("discrod", "discord"),
        ] {
            let (site, _) = reg
                .nearest(typo)
                .unwrap_or_else(|| panic!("{typo} did not resolve"));
            assert!(site.url.contains(expected), "{typo} -> {}", site.url);
        }
        assert!(reg.nearest("qwertyuiop").is_none());
        assert!(reg.nearest("search").is_none());
    }

    #[test]
    fn a_site_covers_its_own_sub_domains() {
        let reg = registry();
        let rust = reg.by_alias("rust").unwrap();
        assert!(rust.covers("doc.rust-lang.org"));
        assert!(rust.covers("www.rust-lang.org"));
        assert!(!rust.covers("rustfoundation.org"));
    }
}
