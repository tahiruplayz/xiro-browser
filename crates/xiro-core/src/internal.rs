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
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            InternalPage::NewTab => "New Tab",
            InternalPage::History => "History",
            InternalPage::Bookmarks => "Bookmarks",
            InternalPage::Downloads => "Downloads",
            InternalPage::Settings(_) => "Settings",
        }
    }

    /// Accepts `xiro://page[/section]`. Unknown pages give `None`.
    pub fn parse(url: &str) -> Option<InternalPage> {
        let rest = url.trim();
        let (scheme, rest) = rest.split_once("://")?;
        if !scheme.eq_ignore_ascii_case(SCHEME) {
            return None;
        }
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
