//! Does this query name a destination, or ask a question?
//!
//! `youtube`, `github.com` and `open reddit` are navigational: the reader wants
//! a place. `how does GitHub Actions work` and `best Minecraft PvP clients` are
//! not, and must go through the normal relevance ranking untouched.
//!
//! The rule is deliberately narrow. A query is navigational only when the
//! *whole* of it — after stripping `open`, `www.`, stray spaces and a trailing
//! site word — is a registry alias, a registry domain, or a near miss for one.
//! Anything longer falls through to information search, which is why adding
//! this layer cannot quietly hijack ordinary queries.

use crate::registry::{self, Site};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// A named destination, with the registry entry that answers it.
    Navigational { site: &'static Site, matched_by: Match },
    /// Everything else: the existing ranking decides.
    Informational,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    /// The query was one of the site's names: `youtube`.
    Alias,
    /// The query was the site's address: `github.com`.
    Domain,
    /// The query was one edit away from a name: `yotube`.
    Misspelling,
}

/// Words people put after a site name that still mean "take me there".
const TRAILING: [&str; 8] = [
    " website",
    " site",
    " homepage",
    " home page",
    " official site",
    " official website",
    "web site",
    " app",
];

/// Words that turn a name into a question. If any of these is present the query
/// is informational even if it also contains a brand.
const QUESTION_WORDS: [&str; 22] = [
    "how",
    "what",
    "why",
    "when",
    "where",
    "which",
    "who",
    "tutorial",
    "tutorials",
    "download",
    "install",
    "price",
    "review",
    "reviews",
    "vs",
    "best",
    "meaning",
    "login",
    "sign in",
    "settings",
    "error",
    "fix",
];

pub fn classify(raw: &str) -> Intent {
    let query = registry::normalise(raw);
    if query.is_empty() || query.len() > 64 {
        return Intent::Informational;
    }
    // `site:` is a filter the existing engine already understands; leaving it
    // alone keeps that syntax working exactly as it did.
    if query.contains("site:") {
        return Intent::Informational;
    }

    let mut stripped = query.clone();
    for suffix in TRAILING {
        if let Some(rest) = stripped.strip_suffix(suffix) {
            stripped = rest.trim().to_string();
        }
    }
    if stripped.is_empty() {
        return Intent::Informational;
    }

    let tokens: Vec<&str> = stripped.split_whitespace().collect();
    let words = tokens.len();
    // A sentence is never a destination: five words is already a question in
    // practice, and every alias in the registry is shorter than that.
    if words > 4 {
        return Intent::Informational;
    }
    let has_question_word = QUESTION_WORDS
        .iter()
        .any(|w| stripped.split_whitespace().any(|t| t == *w));
    if has_question_word {
        return Intent::Informational;
    }

    let reg = registry::registry();
    if let Some(site) = reg.by_alias(&stripped) {
        return Intent::Navigational {
            site,
            matched_by: Match::Alias,
        };
    }
    // A typed address only counts if the registry knows the site: XIRO must not
    // silently redirect an unknown domain into its own results page.
    if let Some(site) = reg.by_domain(&stripped) {
        return Intent::Navigational {
            site,
            matched_by: Match::Domain,
        };
    }
    if let Some((site, _distance)) = reg.nearest(&stripped) {
        return Intent::Navigational {
            site,
            matched_by: Match::Misspelling,
        };
    }
    Intent::Informational
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site_of(query: &str) -> Option<String> {
        match classify(query) {
            Intent::Navigational { site, .. } => Some(site.url.clone()),
            Intent::Informational => None,
        }
    }

    #[test]
    fn bare_brand_names_are_navigational() {
        for (query, expected) in [
            ("youtube", "https://www.youtube.com/"),
            ("GitHub", "https://github.com/"),
            ("google", "https://www.google.com/"),
            ("reddit", "https://www.reddit.com/"),
            ("wikipedia", "https://www.wikipedia.org/"),
            ("roblox", "https://www.roblox.com/"),
            ("twitch", "https://www.twitch.tv/"),
            ("discord", "https://discord.com/"),
            ("minecraft", "https://www.minecraft.net/"),
            ("steam", "https://store.steampowered.com/"),
        ] {
            assert_eq!(site_of(query).as_deref(), Some(expected), "{query}");
        }
    }

    #[test]
    fn forms_people_actually_type() {
        for query in [
            "open reddit",
            "reddit.com",
            "www.reddit.com",
            "reddit website",
            "https://reddit.com",
            "  Reddit  ",
            "go to reddit",
        ] {
            assert!(
                matches!(classify(query), Intent::Navigational { .. }),
                "{query} should be navigational"
            );
        }
        // A near miss resolves to the same site as the correct spelling.
        assert_eq!(site_of("yotube"), site_of("youtube"));
        assert_eq!(site_of("discrod"), site_of("discord"));
    }

    #[test]
    fn questions_are_not_hijacked() {
        for query in [
            "how does GitHub Actions work",
            "best Minecraft PvP clients",
            "rust documentation site:rust-lang.org",
            "youtube download",
            "why is reddit slow",
            "github actions tutorial",
            "python list comprehension",
            "cricket world cup winners",
            "how to install minecraft",
            "what is a web browser",
        ] {
            assert_eq!(
                classify(query),
                Intent::Informational,
                "{query} must stay informational"
            );
        }
    }

    #[test]
    fn unknown_domains_are_not_redirected() {
        for query in ["example.com", "some-random-site.io", "notarealbrand"] {
            assert_eq!(classify(query), Intent::Informational, "{query}");
        }
    }

    #[test]
    fn matching_is_recorded_so_the_ui_can_explain_it() {
        match classify("yotube") {
            Intent::Navigational { matched_by, .. } => assert_eq!(matched_by, Match::Misspelling),
            other => panic!("{other:?}"),
        }
        match classify("github.com") {
            Intent::Navigational { matched_by, .. } => assert_eq!(matched_by, Match::Domain),
            other => panic!("{other:?}"),
        }
    }
}
