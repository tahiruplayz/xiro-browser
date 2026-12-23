//! Turns whatever the user typed into the address bar into a safe navigation target.

use std::net::IpAddr;
use url::Url;

/// Longest input we accept (Chromium's URL limit is 2 MB; nobody types that).
const MAX_INPUT_LEN: usize = 32 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchProvider {
    #[default]
    Brave,
    Google,
    Bing,
    DuckDuckGo,
}

impl SearchProvider {
    pub fn search_url(self, query: &str) -> Url {
        let base = match self {
            SearchProvider::Brave => "https://search.brave.com/search",
            SearchProvider::Google => "https://www.google.com/search",
            SearchProvider::Bing => "https://www.bing.com/search",
            SearchProvider::DuckDuckGo => "https://duckduckgo.com/",
        };
        Url::parse_with_params(base, [("q", query)]).expect("static search base URL is valid")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// The input was a URL (possibly after adding a scheme).
    Url(Url),
    /// The input was treated as a search query.
    Search(Url),
}

impl Target {
    pub fn url(&self) -> &Url {
        match self {
            Target::Url(u) | Target::Search(u) => u,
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
pub fn resolve(input: &str, provider: SearchProvider) -> Result<Target, InputError> {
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
            return Ok(Target::Url(Url::parse("about:blank").expect("static URL")));
        }
        // `localhost:3000` or `example.com:8080` look like a scheme but are host:port.
        if !looks_like_port(rest) {
            if BLOCKED_SCHEMES.contains(&lower.as_str()) || rest.starts_with("//") {
                return Err(InputError::BlockedScheme(lower));
            }
            // e.g. "define:entropy" or "site:rust-lang.org traits"
            return Ok(Target::Search(provider.search_url(input)));
        }
    }

    if let Some(url) = as_bare_host(input) {
        return Ok(Target::Url(url));
    }
    Ok(Target::Search(provider.search_url(input)))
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

    let local = is_localhost
        || ip.is_some_and(|ip| match ip {
            IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
            IpAddr::V6(v6) => v6.is_loopback(),
        });
    let scheme = if local { "http" } else { "https" };
    parse_web_url(&format!("{scheme}://{input}")).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url_of(input: &str) -> String {
        match resolve(input, SearchProvider::Brave) {
            Ok(Target::Url(u)) => u.to_string(),
            other => panic!("expected URL for {input:?}, got {other:?}"),
        }
    }

    fn is_search(input: &str) -> bool {
        matches!(resolve(input, SearchProvider::Brave), Ok(Target::Search(_)))
    }

    #[test]
    fn keeps_explicit_web_urls() {
        assert_eq!(url_of("https://example.com/a?b=1#c"), "https://example.com/a?b=1#c");
        assert_eq!(url_of("HTTP://Example.COM"), "http://example.com/");
        assert_eq!(url_of("about:blank"), "about:blank");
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
    fn treats_words_as_searches() {
        for q in ["rust", "what is webview2", "3.14", "define:entropy", "me@example.com", "site:rust-lang.org traits"] {
            assert!(is_search(q), "{q:?} should be a search");
        }
    }

    #[test]
    fn search_providers_encode_the_query() {
        let cases = [
            (SearchProvider::Brave, "https://search.brave.com/search?q=a+%26+b"),
            (SearchProvider::Google, "https://www.google.com/search?q=a+%26+b"),
            (SearchProvider::Bing, "https://www.bing.com/search?q=a+%26+b"),
            (SearchProvider::DuckDuckGo, "https://duckduckgo.com/?q=a+%26+b"),
        ];
        for (p, expected) in cases {
            assert_eq!(p.search_url("a & b").as_str(), expected);
        }
    }

    #[test]
    fn refuses_dangerous_schemes() {
        for bad in [
            "javascript:alert(1)",
            "JavaScript:alert(document.cookie)",
            "data:text/html,<script>1</script>",
            "file:///C:/Windows/win.ini",
            "vbscript:msgbox",
            "edge://settings",
            "tauri://localhost",
            "steam://run/1",
        ] {
            assert!(
                matches!(resolve(bad, SearchProvider::Brave), Err(InputError::BlockedScheme(_))),
                "{bad:?} should be blocked"
            );
        }
    }

    #[test]
    fn rejects_empty_and_malformed() {
        assert_eq!(resolve("   ", SearchProvider::Brave), Err(InputError::Empty));
        assert!(matches!(resolve("http://", SearchProvider::Brave), Err(InputError::InvalidUrl(_))));
        assert_eq!(resolve(&"a".repeat(40_000), SearchProvider::Brave), Err(InputError::TooLong));
    }
}
