//! XIRO's own pages (`xiro://…`). They are drawn by the trusted chrome WebView,
//! never loaded by web content.

pub const SCHEME: &str = "xiro";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InternalPage {
    NewTab,
    History,
    Bookmarks,
    Downloads,
    /// Optional section, e.g. `privacy`.
    Settings(Option<String>),
    /// Results page for cloud search: `xiro://search?q=...`. The query is kept in
    /// the URL so the page survives a reload and can be bookmarked.
    Search(String),
}

const SETTINGS_SECTIONS: &[&str] =
    &["general", "appearance", "search", "privacy", "permissions", "downloads", "performance", "profiles", "shortcuts", "about"];

impl InternalPage {
    pub fn url(&self) -> String {
        match self {
            InternalPage::NewTab => "xiro://newtab".into(),
            InternalPage::History => "xiro://history".into(),
            InternalPage::Bookmarks => "xiro://bookmarks".into(),
            InternalPage::Downloads => "xiro://downloads".into(),
            InternalPage::Settings(None) => "xiro://settings".into(),
            InternalPage::Settings(Some(s)) => format!("xiro://settings/{s}"),
            InternalPage::Search(q) => {
                let encoded: String =
                    url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
                format!("xiro://search?q={encoded}")
            }
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            InternalPage::NewTab => "New Tab",
            InternalPage::History => "History",
            InternalPage::Bookmarks => "Bookmarks",
            InternalPage::Downloads => "Downloads",
            InternalPage::Settings(_) => "Settings",
            InternalPage::Search(_) => "Search",
        }
    }

    /// Accepts `xiro://page[/section]`. Unknown pages give `None`.
    pub fn parse(url: &str) -> Option<InternalPage> {
        let rest = url.trim();
        let (scheme, rest) = rest.split_once("://")?;
        if !scheme.eq_ignore_ascii_case(SCHEME) {
            return None;
        }
        let query = rest
            .split_once('?')
            .map(|(_, q)| {
                url::form_urlencoded::parse(q.as_bytes())
                    .find(|(k, _)| k == "q")
                    .map(|(_, v)| v.into_owned())
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        let rest = rest.split(['?', '#']).next().unwrap_or("").trim_end_matches('/').to_ascii_lowercase();
        let mut parts = rest.splitn(2, '/');
        let page = parts.next().unwrap_or("");
        let section = parts.next();
        match (page, section) {
            ("newtab" | "", None) => Some(InternalPage::NewTab),
            ("history", None) => Some(InternalPage::History),
            ("bookmarks", None) => Some(InternalPage::Bookmarks),
            ("downloads", None) => Some(InternalPage::Downloads),
            ("settings", None) => Some(InternalPage::Settings(None)),
            ("settings", Some(s)) if SETTINGS_SECTIONS.contains(&s) => Some(InternalPage::Settings(Some(s.into()))),
            ("search", _) => Some(InternalPage::Search(query)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for page in [
            InternalPage::NewTab,
            InternalPage::History,
            InternalPage::Bookmarks,
            InternalPage::Downloads,
            InternalPage::Settings(None),
            InternalPage::Settings(Some("privacy".into())),
            InternalPage::Search("rust programming & more".into()),
            InternalPage::Search(String::new()),
        ] {
            assert_eq!(InternalPage::parse(&page.url()), Some(page));
        }
    }

    #[test]
    fn rejects_unknown() {
        for bad in ["xiro://nope", "xiro://settings/x", "https://history", "xiro:history"] {
            assert_eq!(InternalPage::parse(bad), None, "{bad}");
        }
        assert_eq!(InternalPage::parse("XIRO://History/"), Some(InternalPage::History));
    }
}
