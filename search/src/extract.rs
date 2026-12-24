//! HTML → structured page data.  No scripts are run, no external assets are
//! fetched here; the crawler only ever parses the document it downloaded.

use scraper::{Html, Selector};

#[derive(Debug, Default, Clone)]
pub struct Page {
    pub title: String,
    pub description: String,
    pub headings: String,
    pub body: String,
    pub anchors: String,
    pub lang: String,
    pub site_name: String,
    pub author: String,
    pub published_at: Option<i64>,
    pub og_type: String,
    pub image: Option<String>,
    pub video: Option<String>,
    pub favicon: Option<String>,
    pub links: Vec<Link>,
    pub word_count: usize,
    pub noindex: bool,
    pub nofollow: bool,
}

#[derive(Debug, Clone)]
pub struct Link {
    pub url: String,
    pub text: String,
}

fn sel(css: &str) -> Selector {
    Selector::parse(css).expect("static selector")
}

fn meta(document: &Html, name: &str) -> Option<String> {
    let prop = sel(&format!("meta[property=\"{name}\"]"));
    if let Some(el) = document.select(&prop).next() {
        if let Some(content) = el.value().attr("content") {
            let trimmed = content.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    let name_sel = sel(&format!("meta[name=\"{name}\"]"));
    document
        .select(&name_sel)
        .next()
        .and_then(|el| el.value().attr("content"))
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Parse an ISO-8601-ish date (also common RFC-1123 forms) into a Unix
/// timestamp.  Returns `None` rather than guessing.
pub fn parse_date(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    let digits: String = raw.chars().take(10).collect();
    let parts: Vec<&str> = digits.split('-').collect();
    if parts.len() == 3 {
        let (year, month, day) = (
            parts[0].parse::<i32>().ok()?,
            parts[1].parse::<u32>().ok()?,
            parts[2].parse::<u32>().ok()?,
        );
        if (1970..=2200).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day) {
            return Some(days_from_civil(year, month, day) * 86_400);
        }
    }
    // RFC 1123, e.g. "Tue, 03 Jun 2025 10:00:00 GMT"
    let cleaned = raw.replace(',', " ");
    let fields: Vec<&str> = cleaned.split_whitespace().collect();
    if fields.len() >= 3 {
        let day = fields[1].parse::<u32>().ok()?;
        let month = match fields[2].to_ascii_lowercase().as_str() {
            "jan" => 1,
            "feb" => 2,
            "mar" => 3,
            "apr" => 4,
            "may" => 5,
            "jun" => 6,
            "jul" => 7,
            "aug" => 8,
            "sep" => 9,
            "oct" => 10,
            "nov" => 11,
            "dec" => 12,
            _ => return None,
        };
        let year = fields[3].parse::<i32>().ok()?;
        if (1970..=2200).contains(&year) {
            return Some(days_from_civil(year, month, day) * 86_400);
        }
    }
    None
}

fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn parse(html: &str, base: &url::Url) -> Page {
    let document = Html::parse_document(html);
    let mut page = Page::default();

    page.title = document
        .select(&sel("title"))
        .next()
        .map(|el| collapse(&el.text().collect::<String>()))
        .or_else(|| meta(&document, "og:title"))
        .unwrap_or_default();
    if page.title.is_empty() {
        if let Some(h1) = document.select(&sel("h1")).next() {
            page.title = collapse(&h1.text().collect::<String>());
        }
    }
    page.description = meta(&document, "description")
        .or_else(|| meta(&document, "og:description"))
        .unwrap_or_default();
    page.site_name = meta(&document, "og:site_name").unwrap_or_default();
    page.author = meta(&document, "author")
        .or_else(|| meta(&document, "article:author"))
        .unwrap_or_default();
    page.og_type = meta(&document, "og:type").unwrap_or_default();
    page.published_at = meta(&document, "article:published_time")
        .or_else(|| meta(&document, "datePublished"))
        .or_else(|| meta(&document, "pubdate"))
        .and_then(|raw| parse_date(&raw))
        .or_else(|| {
            document
                .select(&sel("time[datetime]"))
                .next()
                .and_then(|el| el.value().attr("datetime"))
                .and_then(parse_date)
        });

    // Page-level robots directives (the crawler also obeys robots.txt).
    if let Some(robots) = meta(&document, "robots") {
        let lower = robots.to_ascii_lowercase();
        page.noindex = lower.contains("noindex") || lower.contains("none");
        page.nofollow = lower.contains("nofollow") || lower.contains("none");
    }

    page.lang = document
        .select(&sel("html"))
        .next()
        .and_then(|el| el.value().attr("lang"))
        .unwrap_or("en")
        .split('-')
        .next()
        .unwrap_or("en")
        .to_lowercase();

    if let Some(img) = meta(&document, "og:image").or_else(|| meta(&document, "twitter:image")) {
        page.image = resolve(base, &img);
    }
    if page.image.is_none() {
        if let Some(img) = document
            .select(&sel("article img[src], main img[src], img[src]"))
            .next()
            .and_then(|el| el.value().attr("src"))
        {
            page.image = resolve(base, img);
        }
    }
    page.video = meta(&document, "og:video")
        .or_else(|| meta(&document, "og:video:url"))
        .and_then(|v| resolve(base, &v));

    for css in [
        "link[rel=\"icon\"]",
        "link[rel=\"shortcut icon\"]",
        "link[rel=\"apple-touch-icon\"]",
    ] {
        if page.favicon.is_some() {
            break;
        }
        if let Some(href) = document.select(&sel(css)).next().and_then(|el| el.value().attr("href")) {
            page.favicon = resolve(base, href);
        }
    }
    if page.favicon.is_none() {
        if let Ok(origin) = base.origin().ascii_serialization().parse::<url::Url>() {
            page.favicon = origin.join("/favicon.ico").ok().map(|u| u.to_string());
        }
    }

    // Headings carry a lot of topical signal; keep them separate for ranking.
    let mut headings = Vec::new();
    for css in ["h1", "h2", "h3"] {
        for el in document.select(&sel(css)).take(40) {
            let text = collapse(&el.text().collect::<String>());
            if !text.is_empty() {
                headings.push(text);
            }
        }
    }
    page.headings = headings.join(" · ");

    // Body text: paragraphs, list items and table cells, with chrome removed.
    let mut body = String::new();
    for css in ["nav", "footer", "header", "aside", "script", "style", "noscript", "form"] {
        for el in document.select(&sel(css)) {
            let _ = el.value();
        }
    }
    for css in ["p", "li", "td", "dd", "blockquote", "pre"] {
        for el in document.select(&sel(css)) {
            let text = collapse(&el.text().collect::<String>());
            if text.len() < 25 {
                continue;
            }
            if body.len() + text.len() > 40_000 {
                break;
            }
            body.push_str(&text);
            body.push('\n');
        }
    }
    if body.trim().is_empty() {
        // Fall back to the whole document when a page uses divs for prose.
        let text = collapse(&document.root_element().text().collect::<String>());
        body = text.chars().take(20_000).collect();
    }
    page.word_count = body.split_whitespace().count();
    page.body = body;

    let mut links = Vec::new();
    for el in document.select(&sel("a[href]")) {
        let href = el.value().attr("href").unwrap_or_default();
        let text = collapse(&el.text().collect::<String>());
        if let Some(url) = resolve(base, href) {
            links.push(Link { url, text });
        }
        if links.len() >= 400 {
            break;
        }
    }
    page.anchors = links
        .iter()
        .map(|l| l.text.as_str())
        .filter(|t| !t.is_empty())
        .take(120)
        .collect::<Vec<_>>()
        .join(" ");
    page.links = links;

    page
}

fn resolve(base: &url::Url, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with("data:") || href.starts_with("javascript:") {
        return None;
    }
    let joined = base.join(href).ok()?;
    if joined.scheme() != "http" && joined.scheme() != "https" {
        return None;
    }
    Some(joined.to_string())
}

/// Normalise a URL for de-duplication: drop the fragment, tracking noise and
/// a trailing slash, fold the host case.
pub fn normalize_url(raw: &str) -> Option<String> {
    let mut parsed = url::Url::parse(raw).ok()?;
    parsed.set_fragment(None);
    parsed.set_host(Some(&parsed.host_str()?.to_ascii_lowercase())).ok()?;
    if (parsed.scheme() == "http" && parsed.port() == Some(80))
        || (parsed.scheme() == "https" && parsed.port() == Some(443))
    {
        let _ = parsed.set_port(None);
    }
    if parsed.path().len() > 1 && parsed.path().ends_with('/') {
        let trimmed = parsed.path().trim_end_matches('/').to_string();
        parsed.set_path(&trimmed);
    }
    let noise = [
        "utm_source", "utm_medium", "utm_campaign", "utm_term", "utm_content", "gclid", "fbclid",
        "ref", "ref_src", "spm", "mc_cid", "mc_eid", "igshid",
    ];
    if parsed.query().is_some() {
        let pairs: Vec<(String, String)> = parsed
            .query_pairs()
            .filter(|(k, _)| !noise.contains(&k.as_ref()))
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        if pairs.is_empty() {
            parsed.set_query(None);
        } else {
            let mut qs = String::new();
            for (i, (k, v)) in pairs.iter().enumerate() {
                if i > 0 {
                    qs.push('&');
                }
                qs.push_str(&form_urlencoded_encode(k));
                qs.push('=');
                qs.push_str(&form_urlencoded_encode(v));
            }
            parsed.set_query(Some(&qs));
        }
    }
    Some(parsed.to_string())
}

fn form_urlencoded_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HTML: &str = r#"<html lang="en-GB"><head>
        <title>  Rust   ownership  </title>
        <meta name="description" content="How ownership works in Rust.">
        <meta property="article:published_time" content="2025-03-04T10:00:00Z">
        <link rel="icon" href="/img/fav.png">
        <meta property="og:image" content="/img/hero.png">
    </head><body><nav>skip me</nav><h1>Ownership</h1>
        <p>Ownership is the set of rules that govern how Rust manages memory without a garbage collector.</p>
        <a href="/learn/borrowing">Borrowing</a>
        <a href="https://example.org/x">External</a>
        <a href="javascript:void(0)">Bad</a>
    </body></html>"#;

    #[test]
    fn extracts_fields() {
        let base = url::Url::parse("https://doc.example.com/book/ch04.html").unwrap();
        let page = parse(HTML, &base);
        assert_eq!(page.title, "Rust ownership");
        assert_eq!(page.lang, "en");
        assert!(page.body.contains("garbage collector"));
        assert_eq!(page.favicon.as_deref(), Some("https://doc.example.com/img/fav.png"));
        assert_eq!(page.image.as_deref(), Some("https://doc.example.com/img/hero.png"));
        assert!(page.published_at.is_some());
        assert_eq!(page.links.len(), 2);
        assert_eq!(page.links[0].url, "https://doc.example.com/learn/borrowing");
    }

    #[test]
    fn normalises_urls() {
        assert_eq!(
            normalize_url("HTTPS://Example.COM:443/a/?utm_source=x&b=2#frag").as_deref(),
            Some("https://example.com/a?b=2")
        );
    }

    #[test]
    fn parses_dates() {
        assert!(parse_date("2025-03-04T10:00:00Z").is_some());
        assert!(parse_date("Tue, 03 Jun 2025 10:00:00 GMT").is_some());
        assert!(parse_date("not a date").is_none());
    }
}
