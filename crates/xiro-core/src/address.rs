//! Turns whatever the user typed into the address bar into a safe navigation target.

use std::net::IpAddr;
use url::Url;

use crate::internal::InternalPage;

/// Where the XIRO Search service listens unless the user moves it.
pub const DEFAULT_XIRO_SEARCH: &str = "http://127.0.0.1:8720";

/// XIRO Cloud Search, as shipped. Overridable in Settings → Search.
pub const DEFAULT_CLOUD_SEARCH: &str =
    "https://hcndeseeuflgnqpbzoor.supabase.co/functions/v1/xiro-search";

/// Publishable client key for the cloud endpoint. Public by design: it is the
/// anonymous key, it is only accepted by an Edge Function that enforces its own
/// validation/rate limits, and it cannot read the crawl tables (RLS + service
/// role only). The service-role key is never shipped.
pub const DEFAULT_CLOUD_KEY: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJzdXBhYmFzZSIsInJlZiI6ImhjbmRlc2VldWZsZ25xcGJ6b29yIiwicm9sZSI6ImFub24iLCJpYXQiOjE3OTgyNzEyMDUsImV4cCI6MjExMzg0NzIwNX0.ow1U7V5W55BninKYtt9iBGEepLLUsNmhdvmzMLf89JQ";

/// Longest input we accept (Chromium's URL limit is 2 MB; nobody types that).
const MAX_INPUT_LEN: usize = 32 * 1024;

/// The search engine used for address-bar queries.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SearchEngine {
    /// XIRO's own index, served by the local `xiro-search` service.
    Xiro { base: String },
    /// XIRO Cloud Search. Queries open XIRO's own search page, which fetches the
    /// cloud API and falls back to the local index when that fails.
    XiroCloud { endpoint: String },
    #[default]
    Brave,
    Google,
    Bing,
    DuckDuckGo,
    Startpage,
    Ecosia,
    /// A URL template containing `%s`.
    Custom { name: String, template: String },
}

impl SearchEngine {
    pub fn name(&self) -> &str {
        match self {
            SearchEngine::Xiro { .. } => "XIRO Search",
            SearchEngine::XiroCloud { .. } => "XIRO Cloud Search",
            SearchEngine::Brave => "Brave",
            SearchEngine::Google => "Google",
            SearchEngine::Bing => "Bing",
            SearchEngine::DuckDuckGo => "DuckDuckGo",
            SearchEngine::Startpage => "Startpage",
            SearchEngine::Ecosia => "Ecosia",
            SearchEngine::Custom { name, .. } => name,
        }
    }

    pub fn search_url(&self, query: &str) -> Url {
        // Cloud search runs inside XIRO's own page, not on a remote results page:
        // the API returns JSON, and the page is what renders cards, attribution
        // and the fallback banner.
        if let SearchEngine::XiroCloud { .. } = self {
            let encoded: String =
                url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
            return Url::parse(&format!("xiro://search?q={encoded}"))
                .unwrap_or_else(|_| SearchEngine::Brave.search_url(query));
        }
        let (base, param) = match self {
            SearchEngine::XiroCloud { .. } => unreachable!("handled above"),
            SearchEngine::Xiro { base } => {
                let base = if base.trim().is_empty() {
                    DEFAULT_XIRO_SEARCH
                } else {
                    base.trim()
                };
                let mut target = format!("{}/search", base.trim_end_matches('/'));
                target.push_str("?q=");
                let encoded: String =
                    url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
                target.push_str(&encoded);
                return Url::parse(&target)
                    .unwrap_or_else(|_| SearchEngine::Brave.search_url(query));
            }
            SearchEngine::Brave => ("https://search.brave.com/search", "q"),
            SearchEngine::Google => ("https://www.google.com/search", "q"),
            SearchEngine::Bing => ("https://www.bing.com/search", "q"),
            SearchEngine::DuckDuckGo => ("https://duckduckgo.com/", "q"),
            SearchEngine::Startpage => ("https://www.startpage.com/sp/search", "query"),
            SearchEngine::Ecosia => ("https://www.ecosia.org/search", "q"),
            SearchEngine::Custom { template, .. } => {
                let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
                return Url::parse(&template.replace("%s", &encoded))
                    .unwrap_or_else(|_| SearchEngine::Brave.search_url(query));
            }
        };
        Url::parse_with_params(base, [(param, query)]).expect("static search base URL is valid")
    }

    /// The XIRO Search base address, when this engine is the XIRO one.
    pub fn xiro_base(&self) -> Option<&str> {
        match self {
            SearchEngine::Xiro { base } => Some(base.as_str()),
            _ => None,
        }
    }

    /// Whether `base` is usable as the address of the XIRO Search service.
    pub fn is_valid_xiro_base(base: &str) -> bool {
        let candidate = base.trim().trim_end_matches('/');
        Url::parse(candidate).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https") && u.host_str().is_some() && u.path() == "/"
        })
    }

    /// Whether `template` can be used as a custom search engine.
    pub fn is_valid_template(template: &str) -> bool {
        template.contains("%s")
            && Url::parse(&template.replace("%s", "x"))
                .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// The input was a URL (possibly after adding a scheme).
    Url(Url),
    /// The input was treated as a search query.
    Search(Url),
    /// One of XIRO's own pages.
    Internal(InternalPage),
}

impl Target {
    pub fn as_str(&self) -> String {
        match self {
            Target::Url(u) | Target::Search(u) => u.to_string(),
            Target::Internal(p) => p.url(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputError {
    Empty,
    TooLong,
    /// A scheme the address bar refuses to open (`javascript:`, `file:`, ...).
    BlockedScheme(String),
    InvalidUrl(String),
}

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InputError::Empty => write!(f, "Nothing to open"),
            InputError::TooLong => write!(f, "Address is too long"),
            InputError::BlockedScheme(s) => write!(f, "XIRO does not open {s}: addresses"),
            InputError::InvalidUrl(e) => write!(f, "Invalid address: {e}"),
        }
    }
}

impl std::error::Error for InputError {}

/// Schemes that are never opened from the address bar.
const BLOCKED_SCHEMES: &[&str] = &[
    "javascript",
    "data",
    "vbscript",
    "file",
    "blob",
    "view-source",
    "chrome",
    "edge",
    "tauri",
    "ipc",
    "ms-settings",
    "mailto",
    "tel",
    "ws",
    "wss",
    "ftp",
];

/// Resolve address bar input. `https://` is the default for public hosts and
/// `http://` for loopback and private network addresses.
pub fn resolve(input: &str, engine: &SearchEngine) -> Result<Target, InputError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(InputError::Empty);
    }
    if input.len() > MAX_INPUT_LEN {
        return Err(InputError::TooLong);
    }

    if let Some((scheme, rest)) = split_scheme(input) {
        let lower = scheme.to_ascii_lowercase();
        if lower == "http" || lower == "https" {
            return parse_web_url(input).map(Target::Url);
        }
        if lower == "about" && rest.eq_ignore_ascii_case("blank") {
            return Ok(Target::Internal(InternalPage::NewTab));
        }
        if lower == crate::internal::SCHEME {
            return InternalPage::parse(input)
                .map(Target::Internal)
                .ok_or_else(|| InputError::InvalidUrl("unknown XIRO page".into()));
        }
        // `localhost:3000` or `example.com:8080` look like a scheme but are host:port.
        if !looks_like_port(rest) {
            if BLOCKED_SCHEMES.contains(&lower.as_str()) || rest.starts_with("//") {
                return Err(InputError::BlockedScheme(lower));
            }
            // e.g. "define:entropy" or "site:rust-lang.org traits"
            return Ok(Target::Search(engine.search_url(input)));
        }
    }

    if let Some(url) = as_bare_host(input) {
        return Ok(Target::Url(url));
    }
    Ok(Target::Search(engine.search_url(input)))
}

fn parse_web_url(candidate: &str) -> Result<Url, InputError> {
    let url = Url::parse(candidate).map_err(|e| InputError::InvalidUrl(e.to_string()))?;
    if url.host_str().is_none_or(str::is_empty) {
        return Err(InputError::InvalidUrl("missing host".into()));
    }
    Ok(url)
}

/// Splits `scheme:rest` if the input starts with a syntactically valid scheme.
fn split_scheme(input: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = input.split_once(':')?;
    let mut chars = scheme.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    (first_ok && rest_ok).then_some((scheme, rest))
}

fn looks_like_port(rest: &str) -> bool {
    let port = rest.split(['/', '?', '#']).next().unwrap_or("");
    !port.is_empty() && port.len() <= 5 && port.chars().all(|c| c.is_ascii_digit())
}

/// Whether a host is loopback or on a private network.
pub fn is_local_host(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host.to_ascii_lowercase().ends_with(".localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| match ip {
            IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
            IpAddr::V6(v6) => v6.is_loopback(),
        })
}

/// Interprets input without a scheme as a host (with optional port and path).
fn as_bare_host(input: &str) -> Option<Url> {
    if input.chars().any(char::is_whitespace) {
        return None;
    }
    let authority = input.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }

    let (host, has_port) = if let Some(rest) = authority.strip_prefix('[') {
        // IPv6 literal: [::1]:8080
        let (inside, after) = rest.split_once(']')?;
        (inside, after.starts_with(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => (h, true),
            Some(_) => return None,
            None => (authority, false),
        }
    };

    let ip: Option<IpAddr> = host.parse().ok();
    let is_localhost = host.eq_ignore_ascii_case("localhost");
    let has_explicit_slash = input.len() > authority.len() && input[authority.len()..].starts_with('/');

    let looks_like_domain = host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with("..")
        && host.trim_end_matches('.').rsplit('.').next().is_some_and(|tld| {
            tld.len() >= 2 && (tld.chars().all(char::is_alphabetic) || tld.starts_with("xn--"))
        });

    let is_host = ip.is_some() || is_localhost || looks_like_domain || has_port || has_explicit_slash;
    // Things like "3.14" or "1.5/2" are not addresses.
    let numeric_but_not_ip =
        ip.is_none() && !host.is_empty() && host.chars().all(|c| c.is_ascii_digit() || c == '.');
    if !is_host || numeric_but_not_ip {
        return None;
    }

    let scheme = if is_local_host(host) { "http" } else { "https" };
    parse_web_url(&format!("{scheme}://{input}")).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url_of(input: &str) -> String {
        match resolve(input, &SearchEngine::Brave) {
            Ok(Target::Url(u)) => u.to_string(),
            other => panic!("expected URL for {input:?}, got {other:?}"),
        }
    }

    fn is_search(input: &str) -> bool {
        matches!(resolve(input, &SearchEngine::Brave), Ok(Target::Search(_)))
    }

    #[test]
    fn keeps_explicit_web_urls() {
        assert_eq!(url_of("https://example.com/a?b=1#c"), "https://example.com/a?b=1#c");
        assert_eq!(url_of("HTTP://Example.COM"), "http://example.com/");
    }

    #[test]
    fn internal_pages() {
        let go = |s: &str| resolve(s, &SearchEngine::Brave);
        assert_eq!(go("about:blank"), Ok(Target::Internal(InternalPage::NewTab)));
        assert_eq!(go("xiro://history"), Ok(Target::Internal(InternalPage::History)));
        assert!(matches!(go("xiro://nope"), Err(InputError::InvalidUrl(_))));
    }

    #[test]
    fn upgrades_bare_public_hosts_to_https() {
        assert_eq!(url_of("example.com"), "https://example.com/");
        assert_eq!(url_of("  wikipedia.org/wiki/Rust  "), "https://wikipedia.org/wiki/Rust");
        assert_eq!(url_of("example.com:8443/x"), "https://example.com:8443/x");
        assert_eq!(url_of("bücher.example"), "https://xn--bcher-kva.example/");
    }

    #[test]
    fn uses_http_for_local_addresses() {
        assert_eq!(url_of("localhost"), "http://localhost/");
        assert_eq!(url_of("localhost:3000/app"), "http://localhost:3000/app");
        assert_eq!(url_of("127.0.0.1:8080"), "http://127.0.0.1:8080/");
        assert_eq!(url_of("192.168.1.1"), "http://192.168.1.1/");
        assert_eq!(url_of("[::1]:5173/"), "http://[::1]:5173/");
    }

    #[test]
    fn xiro_search_resolves_queries() {
        let engine = SearchEngine::Xiro { base: DEFAULT_XIRO_SEARCH.into() };
        let target = resolve("rust memory safety", &engine).unwrap();
        assert_eq!(target.as_str(), "http://127.0.0.1:8720/search?q=rust+memory+safety");
        assert!(matches!(target, Target::Search(_)));
        // A direct address still opens as a URL, not a search.
        assert_eq!(url_of("xiro.example"), "https://xiro.example/");
        // And a moved service address is honoured.
        let moved = SearchEngine::Xiro { base: "http://127.0.0.1:9100/".into() };
        assert_eq!(moved.search_url("a&b").as_str(), "http://127.0.0.1:9100/search?q=a%26b");
    }

    #[test]
    fn treats_words_as_searches() {
        for q in ["rust", "what is webview2", "3.14", "define:entropy", "me@example.com", "site:rust-lang.org traits"] {
            assert!(is_search(q), "{q:?} should be a search");
        }
    }

    #[test]
    fn refuses_dangerous_schemes() {
        for bad in ["javascript:alert(1)", "file:///C:/x", "data:text/html,hi", "edge://flags", "unknown://x"] {
            assert!(matches!(resolve(bad, &SearchEngine::Brave), Err(InputError::BlockedScheme(_))), "{bad}");
        }
        assert_eq!(resolve("   ", &SearchEngine::Brave), Err(InputError::Empty));
    }

    #[test]
    fn search_engines_encode_the_query() {
        let cases = [
            (SearchEngine::Brave, "https://search.brave.com/search?q=a+%26+b"),
            (SearchEngine::Google, "https://www.google.com/search?q=a+%26+b"),
            (SearchEngine::Bing, "https://www.bing.com/search?q=a+%26+b"),
            (SearchEngine::DuckDuckGo, "https://duckduckgo.com/?q=a+%26+b"),
            (SearchEngine::Startpage, "https://www.startpage.com/sp/search?query=a+%26+b"),
            (SearchEngine::Ecosia, "https://www.ecosia.org/search?q=a+%26+b"),
            (
                SearchEngine::Custom { name: "Mine".into(), template: "https://s.example/?t=%s&x=1".into() },
                "https://s.example/?t=a+%26+b&x=1",
            ),
        ];
        for (engine, expected) in cases {
            assert_eq!(engine.search_url("a & b").as_str(), expected);
        }
    }

    #[test]
    fn validates_custom_templates() {
        assert!(SearchEngine::is_valid_template("https://s.example/search?q=%s"));
        for bad in ["https://s.example/", "javascript:%s", "%s", "file:///%s"] {
            assert!(!SearchEngine::is_valid_template(bad), "{bad}");
        }
    }
}
