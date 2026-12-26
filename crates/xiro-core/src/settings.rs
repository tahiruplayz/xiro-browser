//! User settings of one XIRO profile, with defaults and validation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{address::SearchEngine, permissions::PermissionKind};

/// Where searches are answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum XiroBackend {
    /// The index on this computer, served by `xiro-search`.
    Local,
    /// XIRO Cloud Search only: a failure is reported, not silently switched.
    Cloud,
    /// Cloud first, local when the cloud is unreachable. Default.
    #[default]
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Startup {
    #[default]
    RestoreSession,
    NewTab,
    Pages,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SearchEngineKind {
    /// XIRO's own index, served locally by `xiro-search`.
    #[default]
    Xiro,
    Brave,
    Google,
    Bing,
    DuckDuckGo,
    Startpage,
    Ecosia,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MemorySaver {
    Off,
    #[default]
    Balanced,
    Maximum,
}

impl MemorySaver {
    /// Seconds a tab stays hidden before it is suspended, then discarded.
    pub fn thresholds(self) -> Option<(u64, u64)> {
        match self {
            MemorySaver::Off => None,
            MemorySaver::Balanced => Some((5 * 60, 2 * 60 * 60)),
            MemorySaver::Maximum => Some((60, 15 * 60)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum TrackingPrevention {
    Off,
    Basic,
    #[default]
    Balanced,
    Strict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ColorScheme {
    #[default]
    System,
    Light,
    Dark,
}

/// What happens when a site asks for a permission it has no saved answer for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PermissionDefault {
    #[default]
    Ask,
    Block,
}

/// A site the user pinned to the New Tab page. These come before the ones the
/// browser suggests, in the order they were added. (Not to be confused with
/// `crate::shortcuts::Shortcut`, which is a keyboard shortcut.)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedSite {
    /// What the tile says. Falls back to the host when it is blank.
    pub name: String,
    /// Absolute address, e.g. `https://youtube.com`.
    pub url: String,
}

/// The most shortcuts a profile keeps; the interface offers the same number.
pub const MAX_SHORTCUTS: usize = 12;

/// Turns what a person typed into an absolute address, or `None`.
///
/// `youtube.com` becomes `https://youtube.com`, `http://intranet` is kept as it is,
/// and text with spaces or without a dot is refused rather than guessed at.
pub fn shortcut_url(input: &str) -> Option<String> {
    let text = input.trim();
    if text.is_empty() || text.contains(char::is_whitespace) {
        return None;
    }
    if let Some(rest) = text.strip_prefix("https://") {
        return (!rest.is_empty()).then(|| format!("https://{rest}"));
    }
    if let Some(rest) = text.strip_prefix("http://") {
        return (!rest.is_empty()).then(|| format!("http://{rest}"));
    }
    if text.contains("://") {
        return None;
    }
    if !text.split('/').next().unwrap_or_default().contains('.') {
        return None;
    }
    Some(format!("https://{text}"))
}

/// The host of an absolute address, for a tile with no name.
fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// How much of the interface's animation and background work XIRO spends.
///
/// It is a real switch, not a label: `performance` turns off animated wallpapers,
/// background blur and non-essential transitions, lengthens the suggestion
/// debounce and shortens the favicon cache; `quality` keeps everything on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PerformanceMode {
    Performance,
    #[default]
    Balanced,
    Quality,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub startup: Startup,
    pub startup_pages: Vec<String>,
    /// Empty means the new tab page.
    pub homepage: String,
    pub show_home_button: bool,
    pub show_bookmarks_bar: bool,
    /// macOS-style window buttons on the left; `false` puts them on the right.
    pub window_buttons_left: bool,
    pub search_engine: SearchEngineKind,
    pub custom_search_name: String,
    pub custom_search_url: String,
    /// Base address of the local XIRO Search service.
    pub xiro_search_url: String,
    /// Where searches are answered: the local index, XIRO Cloud Search, or
    /// cloud-with-local-fallback. `auto` is the default: the cloud answers when
    /// it can, and the answer says which engine produced it.
    #[serde(default)]
    pub xiro_backend: XiroBackend,
    /// Cloud endpoint. Empty means the shipped default.
    #[serde(default)]
    pub xiro_cloud_url: String,
    /// Publishable key for the cloud endpoint. This is a public client key by
    /// design (it is the same key any browser using the API would send); it is
    /// not the service-role key, which never leaves the server.
    #[serde(default)]
    pub xiro_cloud_key: String,
    /// When cloud search fails, fall back to the local index instead of showing
    /// an error page.
    #[serde(default = "default_true")]
    pub xiro_cloud_fallback: bool,
    /// Start `xiro-search.exe` with the browser and stop it on exit.
    pub xiro_search_autostart: bool,
    /// How much animation and background work the interface spends.
    pub performance_mode: PerformanceMode,
    /// When XIRO's own index has nothing for a query, send the same search to a
    /// public engine instead of showing an empty page. Only ever for XIRO Search:
    /// a public engine is already the whole web.
    pub search_web_fallback: bool,
    /// Which engine answers when the local index cannot.
    pub search_web_fallback_engine: SearchEngineKind,
    /// Pinned New Tab shortcuts, shown before the suggested sites.
    #[serde(default)]
    pub shortcuts: Vec<PinnedSite>,
    /// Empty means the Windows Downloads folder.
    pub download_dir: String,
    pub ask_download_location: bool,
    pub memory_saver: MemorySaver,
    pub tracking_prevention: TrackingPrevention,
    pub https_only: bool,
    pub smartscreen: bool,
    pub save_passwords: bool,
    pub autofill: bool,
    pub block_popups: bool,
    /// Preferred colour scheme of web pages.
    pub color_scheme: ColorScheme,
    pub permission_defaults: BTreeMap<PermissionKind, PermissionDefault>,
    pub reduce_motion: bool,
    /// Wallpaper, layout and widgets of the New Tab page.
    pub new_tab: crate::newtab::NewTabConfig,
    /// Tabs down the left edge instead of across the top.
    pub vertical_tabs: bool,
    /// Which toolbar buttons are shown, in order. The address bar is always shown.
    pub toolbar_buttons: Vec<ToolbarButton>,
}

/// A button the user can put in the toolbar, keep out of it, or move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolbarButton {
    Back,
    Forward,
    Reload,
    Home,
    Downloads,
    Profile,
    Menu,
}

impl ToolbarButton {
    pub const ALL: [ToolbarButton; 7] = [
        ToolbarButton::Back,
        ToolbarButton::Forward,
        ToolbarButton::Reload,
        ToolbarButton::Home,
        ToolbarButton::Downloads,
        ToolbarButton::Profile,
        ToolbarButton::Menu,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ToolbarButton::Back => "Back",
            ToolbarButton::Forward => "Forward",
            ToolbarButton::Reload => "Reload and stop",
            ToolbarButton::Home => "Home",
            ToolbarButton::Downloads => "Downloads",
            ToolbarButton::Profile => "Profile",
            ToolbarButton::Menu => "Menu",
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            startup: Startup::RestoreSession,
            startup_pages: Vec::new(),
            homepage: String::new(),
            show_home_button: true,
            show_bookmarks_bar: true,
            // Windows convention: minimise, maximise and close sit at the top right.
            window_buttons_left: false,
            search_engine: SearchEngineKind::Xiro,
            custom_search_name: String::new(),
            custom_search_url: String::new(),
            xiro_search_url: crate::address::DEFAULT_XIRO_SEARCH.to_string(),
            xiro_backend: XiroBackend::Auto,
            xiro_cloud_url: crate::address::DEFAULT_CLOUD_SEARCH.to_string(),
            xiro_cloud_key: crate::address::DEFAULT_CLOUD_KEY.to_string(),
            xiro_cloud_fallback: true,
            performance_mode: PerformanceMode::Balanced,
            xiro_search_autostart: true,
            search_web_fallback: true,
            search_web_fallback_engine: SearchEngineKind::DuckDuckGo,
            shortcuts: Vec::new(),
            download_dir: String::new(),
            ask_download_location: false,
            memory_saver: MemorySaver::Balanced,
            tracking_prevention: TrackingPrevention::Balanced,
            https_only: true,
            smartscreen: true,
            save_passwords: true,
            autofill: true,
            block_popups: true,
            color_scheme: ColorScheme::System,
            permission_defaults: BTreeMap::new(),
            reduce_motion: false,
            new_tab: crate::newtab::NewTabConfig::default(),
            vertical_tabs: false,
            toolbar_buttons: ToolbarButton::ALL.to_vec(),
        }
    }
}

impl Settings {
    /// Whether XIRO should launch the local search service.
    ///
    /// The master switch still wins. On top of it, cloud-only search with fallback
    /// switched off is the one configuration where nothing in the interface can
    /// reach the local stack, so starting it would only load a large index next to
    /// the browser for nothing. With fallback on it is started, because a fallback
    /// that is not running is not a fallback.
    pub fn start_local_service(&self) -> bool {
        if !self.xiro_search_autostart {
            return false;
        }
        match self.xiro_backend {
            XiroBackend::Local | XiroBackend::Auto => true,
            XiroBackend::Cloud => self.xiro_cloud_fallback,
        }
    }

    pub fn engine(&self) -> SearchEngine {
        match self.search_engine {
            SearchEngineKind::Xiro => match self.xiro_backend {
                XiroBackend::Local => SearchEngine::Xiro {
                    base: self.xiro_search_url.clone(),
                },
                XiroBackend::Cloud | XiroBackend::Auto => SearchEngine::XiroCloud {
                    endpoint: self.xiro_cloud_url.clone(),
                },
            },
            SearchEngineKind::Brave => SearchEngine::Brave,
            SearchEngineKind::Google => SearchEngine::Google,
            SearchEngineKind::Bing => SearchEngine::Bing,
            SearchEngineKind::DuckDuckGo => SearchEngine::DuckDuckGo,
            SearchEngineKind::Startpage => SearchEngine::Startpage,
            SearchEngineKind::Ecosia => SearchEngine::Ecosia,
            SearchEngineKind::Custom => SearchEngine::Custom {
                name: if self.custom_search_name.trim().is_empty() {
                    "Custom".into()
                } else {
                    self.custom_search_name.trim().into()
                },
                template: self.custom_search_url.clone(),
            },
        }
    }

    /// The engine used when XIRO's index has nothing, or `None` when the fallback
    /// is switched off or the selected engine is already a public one.
    pub fn web_fallback(&self) -> Option<SearchEngine> {
        if !self.search_web_fallback || !matches!(self.search_engine, SearchEngineKind::Xiro) {
            return None;
        }
        Some(match self.search_web_fallback_engine {
            SearchEngineKind::Brave => SearchEngine::Brave,
            SearchEngineKind::Google => SearchEngine::Google,
            SearchEngineKind::Bing => SearchEngine::Bing,
            SearchEngineKind::DuckDuckGo => SearchEngine::DuckDuckGo,
            SearchEngineKind::Startpage => SearchEngine::Startpage,
            SearchEngineKind::Ecosia => SearchEngine::Ecosia,
            // Fallback engines are public ones; XIRO and a template-less custom
            // engine can never answer here.
            SearchEngineKind::Xiro | SearchEngineKind::Custom => return None,
        })
    }

    pub fn permission_default(&self, kind: PermissionKind) -> PermissionDefault {
        self.permission_defaults
            .get(&kind)
            .copied()
            .unwrap_or_default()
    }

    /// Merges a partial JSON object (camelCase keys) into the settings. Unknown
    /// keys and invalid values are rejected and leave the settings unchanged.
    pub fn apply_patch(&mut self, patch: &Value) -> Result<(), String> {
        let Value::Object(patch) = patch else {
            return Err("settings patch must be an object".into());
        };
        let mut current = serde_json::to_value(&*self).map_err(|e| e.to_string())?;
        let object = current
            .as_object_mut()
            .ok_or("settings are not an object")?;
        for (key, value) in patch {
            if !object.contains_key(key) {
                return Err(format!("unknown setting {key:?}"));
            }
            object.insert(key.clone(), value.clone());
        }
        let mut next: Settings = serde_json::from_value(current).map_err(|e| e.to_string())?;
        next.validate()?;
        *self = next;
        Ok(())
    }

    fn validate(&mut self) -> Result<(), String> {
        self.new_tab.validate()?;
        // Shortcuts: absolute addresses only, no duplicates, kept in the order given.
        let mut seen_addresses = std::collections::BTreeSet::new();
        self.shortcuts.retain_mut(|shortcut| {
            let Some(url) = shortcut_url(&shortcut.url) else { return false };
            shortcut.url = url;
            let name = shortcut.name.trim().to_string();
            shortcut.name = if name.is_empty() { host_of(&shortcut.url) } else { name };
            seen_addresses.insert(shortcut.url.clone())
        });
        self.shortcuts.truncate(MAX_SHORTCUTS);
        // A button may only appear once; unknown names never reach this list.
        let mut seen = std::collections::BTreeSet::new();
        self.toolbar_buttons.retain(|button| seen.insert(*button));
        self.homepage = self.homepage.trim().to_string();
        self.startup_pages.retain(|p| !p.trim().is_empty());
        self.startup_pages.truncate(20);
        // A fallback has to be a public engine that needs no template of its own.
        if matches!(
            self.search_web_fallback_engine,
            SearchEngineKind::Xiro | SearchEngineKind::Custom
        ) {
            self.search_web_fallback_engine = SearchEngineKind::DuckDuckGo;
        }
        self.custom_search_url = self.custom_search_url.trim().to_string();
        self.xiro_search_url = self
            .xiro_search_url
            .trim()
            .trim_end_matches('/')
            .to_string();
        self.xiro_cloud_url = self.xiro_cloud_url.trim().trim_end_matches('/').to_string();
        if self.xiro_cloud_url.is_empty() {
            self.xiro_cloud_url = crate::address::DEFAULT_CLOUD_SEARCH.to_string();
        }
        self.xiro_cloud_key = self.xiro_cloud_key.trim().to_string();
        if self.xiro_cloud_key.is_empty() {
            self.xiro_cloud_key = crate::address::DEFAULT_CLOUD_KEY.to_string();
        }
        if self.xiro_search_url.is_empty() {
            self.xiro_search_url = crate::address::DEFAULT_XIRO_SEARCH.to_string();
        }
        if self.search_engine == SearchEngineKind::Xiro
            && !SearchEngine::is_valid_xiro_base(&self.xiro_search_url)
        {
            return Err(
                "The XIRO Search address must be an http(s) address such as http://127.0.0.1:8720"
                    .into(),
            );
        }
        if self.search_engine == SearchEngineKind::Custom
            && !SearchEngine::is_valid_template(&self.custom_search_url)
        {
            return Err("A custom search URL must be an http(s) address containing %s".into());
        }
        if !self.homepage.is_empty() {
            match crate::address::resolve(&self.homepage, &self.engine()) {
                Ok(crate::address::Target::Search(_)) | Err(_) => {
                    return Err("The homepage must be a web address".into())
                }
                Ok(target) => self.homepage = target.as_str(),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_fields_use_defaults() {
        let s: Settings = serde_json::from_str(r#"{"httpsOnly":false}"#).unwrap();
        assert!(!s.https_only);
        assert_eq!(s.search_engine, SearchEngineKind::Xiro);
        assert!(s.block_popups);
    }

    #[test]
    fn patches_validate() {
        let mut s = Settings::default();
        s.apply_patch(&json!({"searchEngine": "google", "homepage": "example.com"}))
            .unwrap();
        assert_eq!(s.engine(), SearchEngine::Google);
        assert_eq!(s.homepage, "https://example.com/");
        assert!(s.apply_patch(&json!({"nope": 1})).is_err());
        assert!(s.apply_patch(&json!({"memorySaver": "lots"})).is_err());
        assert!(s.apply_patch(&json!({"searchEngine": "custom"})).is_err());
        assert!(s.apply_patch(&json!({"homepage": "two words"})).is_err());
        assert_eq!(
            s.homepage, "https://example.com/",
            "failed patches change nothing"
        );
        s.apply_patch(
            &json!({"searchEngine": "custom", "customSearchUrl": "https://x.example/?q=%s"}),
        )
        .unwrap();
        assert_eq!(
            s.engine().search_url("a").as_str(),
            "https://x.example/?q=a"
        );
    }

    #[test]
    fn cloud_search_is_the_default_engine() {
        // The default backend is `auto`: cloud answers, and the results page says
        // which engine produced them. It opens XIRO's own page because the cloud
        // API returns JSON, not HTML.
        let s = Settings::default();
        assert_eq!(s.xiro_backend, XiroBackend::Auto);
        assert_eq!(s.engine().name(), "XIRO Cloud Search");
        assert_eq!(s.engine().search_url("rust memory").as_str(), "xiro://search?q=rust+memory");
    }

    #[test]
    fn local_service_is_not_started_for_cloud_only_without_fallback() {
        let mut s = Settings::default();
        assert!(s.start_local_service(), "auto keeps the local index ready");
        s.apply_patch(&json!({"xiroBackend": "cloud"})).unwrap();
        assert!(s.start_local_service(), "fallback is on by default, so local is needed");
        s.apply_patch(&json!({"xiroCloudFallback": false})).unwrap();
        assert!(!s.start_local_service(), "cloud only, no fallback: nothing can reach it");
        s.apply_patch(&json!({"xiroBackend": "local"})).unwrap();
        assert!(s.start_local_service(), "local mode always needs the service");
        s.apply_patch(&json!({"xiroSearchAutostart": false})).unwrap();
        assert!(!s.start_local_service(), "the master switch still wins");
    }

    #[test]
    fn performance_mode_defaults_to_balanced_and_round_trips() {
        let mut s = Settings::default();
        assert_eq!(s.performance_mode, PerformanceMode::Balanced);
        s.apply_patch(&json!({"performanceMode": "performance"})).unwrap();
        assert_eq!(s.performance_mode, PerformanceMode::Performance);
        s.apply_patch(&json!({"performanceMode": "quality"})).unwrap();
        assert_eq!(s.performance_mode, PerformanceMode::Quality);
        // An unknown value is rejected rather than silently guessed at.
        assert!(s.apply_patch(&json!({"performanceMode": "turbo"})).is_err());
        assert_eq!(s.performance_mode, PerformanceMode::Quality);
    }

    #[test]
    fn local_only_mode_keeps_the_local_service() {
        let mut s = Settings::default();
        s.apply_patch(&json!({"xiroBackend": "local"})).unwrap();
        assert_eq!(s.engine().name(), "XIRO Search");
        assert_eq!(
            s.engine().search_url("rust memory").as_str(),
            "http://127.0.0.1:8720/search?q=rust+memory"
        );
    }

    #[test]
    fn cloud_endpoint_can_be_moved_and_falls_back_to_the_shipped_one() {
        let mut s = Settings::default();
        s.apply_patch(&json!({"xiroCloudUrl": "https://example.test/fn/"}))
            .unwrap();
        assert_eq!(s.xiro_cloud_url, "https://example.test/fn");
        s.apply_patch(&json!({"xiroCloudUrl": "   "})).unwrap();
        assert_eq!(s.xiro_cloud_url, crate::address::DEFAULT_CLOUD_SEARCH);
        // The shipped key is present and is a publishable one, not a service key.
        assert!(Settings::default().xiro_cloud_key.starts_with("ey"));
    }

    #[test]
    fn xiro_search_address_can_be_moved() {
        let mut s = Settings::default();
        s.apply_patch(&json!({"xiroBackend": "local"})).unwrap();
        s.apply_patch(&json!({"xiroSearchUrl": "http://127.0.0.1:9100/"}))
            .unwrap();
        assert_eq!(
            s.engine().search_url("a b").as_str(),
            "http://127.0.0.1:9100/search?q=a+b"
        );
        assert!(s
            .apply_patch(&json!({"xiroSearchUrl": "not a url"}))
            .is_err());
        assert_eq!(
            s.xiro_search_url, "http://127.0.0.1:9100",
            "a rejected patch changes nothing"
        );
    }

    #[test]
    fn new_tab_settings_survive_a_patch() {
        let mut s = Settings::default();
        s.apply_patch(&json!({
            "newTab": {
                "wallpaper": { "kind": "gradient", "from": "#101014", "to": "#2a0b12", "angle": 160 },
                "blur": 12,
                "widgets": [{ "id": 7, "kind": "weather", "x": 6, "y": 0, "w": 4, "h": 3 }]
            }
        }))
        .unwrap();
        assert_eq!(s.new_tab.blur, 12.0);
        assert_eq!(s.new_tab.widgets.len(), 1);
        assert_eq!(
            s.new_tab.widgets[0].kind,
            crate::newtab::WidgetKind::Weather
        );
        assert_eq!(s.new_tab.widgets[0].x, 6);
        // The rest of the defaults are kept.
        assert!(s.new_tab.show_search);
        // A broken wallpaper is refused and changes nothing.
        let before = s.new_tab.clone();
        assert!(s
            .apply_patch(&json!({ "newTab": { "wallpaper": { "kind": "builtin", "id": "nope" } } }))
            .is_err());
        assert_eq!(s.new_tab, before);
    }

    #[test]
    fn toolbar_buttons_keep_one_of_each_and_their_order() {
        let mut s = Settings::default();
        assert_eq!(s.toolbar_buttons, ToolbarButton::ALL.to_vec());
        s.apply_patch(&json!({
            "toolbarButtons": ["menu", "back", "back", "downloads"],
            "verticalTabs": true
        }))
        .unwrap();
        assert_eq!(
            s.toolbar_buttons,
            vec![ToolbarButton::Menu, ToolbarButton::Back, ToolbarButton::Downloads]
        );
        assert!(s.vertical_tabs);
        // An empty toolbar is allowed (the address bar still there), and a bad name is refused.
        s.apply_patch(&json!({ "toolbarButtons": [] })).unwrap();
        assert!(s.toolbar_buttons.is_empty());
        assert!(s.apply_patch(&json!({ "toolbarButtons": ["nope"] })).is_err());
    }

    #[test]
    fn every_toolbar_button_has_a_label() {
        for button in ToolbarButton::ALL {
            assert!(!button.label().is_empty());
        }
        // The wire names are camelCase, as the UI sends them.
        assert_eq!(serde_json::to_string(&ToolbarButton::Back).unwrap(), "\"back\"");
        assert_eq!(serde_json::to_string(&ToolbarButton::Downloads).unwrap(), "\"downloads\"");
    }

    #[test]
    fn permission_defaults() {
        let mut s = Settings::default();
        assert_eq!(
            s.permission_default(PermissionKind::Camera),
            PermissionDefault::Ask
        );
        s.apply_patch(&json!({"permissionDefaults": {"camera": "block"}}))
            .unwrap();
        assert_eq!(
            s.permission_default(PermissionKind::Camera),
            PermissionDefault::Block
        );
    }

    #[test]
    fn shortcut_addresses_are_made_absolute() {
        assert_eq!(shortcut_url("youtube.com").as_deref(), Some("https://youtube.com"));
        assert_eq!(shortcut_url("  youtube.com/watch?v=1 ").as_deref(), Some("https://youtube.com/watch?v=1"));
        assert_eq!(shortcut_url("http://nas:8080/").as_deref(), Some("http://nas:8080/"));
        assert_eq!(shortcut_url("https://example.com").as_deref(), Some("https://example.com"));
        // Guessing is worse than refusing.
        assert_eq!(shortcut_url(""), None);
        assert_eq!(shortcut_url("two words"), None);
        assert_eq!(shortcut_url("localhost"), None);
        assert_eq!(shortcut_url("ftp://example.com"), None);
        assert_eq!(shortcut_url("https://"), None);
    }

    #[test]
    fn pinned_shortcuts_keep_their_order_and_are_cleaned_up() {
        let mut s = Settings::default();
        s.apply_patch(&json!({
            "shortcuts": [
                { "name": "YouTube", "url": "youtube.com" },
                { "name": "  ", "url": "https://example.com/watch" },
                { "name": "Nonsense", "url": "not an address" },
                { "name": "Again", "url": "https://youtube.com" }
            ]
        }))
        .unwrap();
        assert_eq!(s.shortcuts.len(), 2, "the junk and the repeat are gone");
        assert_eq!(s.shortcuts[0].name, "YouTube");
        assert_eq!(s.shortcuts[0].url, "https://youtube.com");
        assert_eq!(s.shortcuts[1].name, "example.com", "a blank name comes from the host");
        assert_eq!(
            serde_json::to_string(&s.shortcuts[0]).unwrap(),
            "{\"name\":\"YouTube\",\"url\":\"https://youtube.com\"}"
        );
    }

    #[test]
    fn pinned_shortcuts_stop_at_the_limit() {
        let many: Vec<serde_json::Value> = (0..30)
            .map(|i| json!({ "name": format!("Site {i}"), "url": format!("site{i}.example") }))
            .collect();
        let mut s = Settings::default();
        s.apply_patch(&json!({ "shortcuts": many })).unwrap();
        assert_eq!(s.shortcuts.len(), MAX_SHORTCUTS);
        assert_eq!(s.shortcuts[0].url, "https://site0.example");
        assert_eq!(s.shortcuts[MAX_SHORTCUTS - 1].url, "https://site11.example");
        // Old settings files have no shortcuts field at all and still load.
        let old: Settings = serde_json::from_str(r#"{"homepage":"example.com"}"#).unwrap();
        assert!(old.shortcuts.is_empty());
    }

    #[test]
    fn the_web_fallback_only_applies_to_xiro_search() {
        let mut s = Settings::default();
        assert_eq!(
            s.web_fallback(),
            Some(SearchEngine::DuckDuckGo),
            "an empty local index should not be the end of a search"
        );
        s.apply_patch(&json!({ "searchWebFallbackEngine": "google" })).unwrap();
        assert_eq!(s.web_fallback(), Some(SearchEngine::Google));
        // A public engine is already the whole web.
        s.apply_patch(&json!({ "searchEngine": "google" })).unwrap();
        assert_eq!(s.web_fallback(), None);
        s.apply_patch(&json!({ "searchEngine": "xiro", "searchWebFallback": false })).unwrap();
        assert_eq!(s.web_fallback(), None, "switched off means off");
        s.apply_patch(&json!({ "searchWebFallback": true })).unwrap();
        // XIRO cannot fall back to itself, and a template-less custom engine cannot answer.
        s.apply_patch(&json!({ "searchWebFallbackEngine": "xiro" })).unwrap();
        assert_eq!(s.search_web_fallback_engine, SearchEngineKind::DuckDuckGo);
        assert!(s.apply_patch(&json!({ "searchWebFallbackEngine": "custom" })).is_ok());
        assert_eq!(s.search_web_fallback_engine, SearchEngineKind::DuckDuckGo);
    }
}
