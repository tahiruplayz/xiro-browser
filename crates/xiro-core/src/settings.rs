//! User settings of one XIRO profile, with defaults and validation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{address::SearchEngine, permissions::PermissionKind};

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
    /// Start `xiro-search.exe` with the browser and stop it on exit.
    pub xiro_search_autostart: bool,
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
            xiro_search_autostart: true,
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
    pub fn engine(&self) -> SearchEngine {
        match self.search_engine {
            SearchEngineKind::Xiro => SearchEngine::Xiro {
                base: self.xiro_search_url.clone(),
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
        // A button may only appear once; unknown names never reach this list.
        let mut seen = std::collections::BTreeSet::new();
        self.toolbar_buttons.retain(|button| seen.insert(*button));
        self.homepage = self.homepage.trim().to_string();
        self.startup_pages.retain(|p| !p.trim().is_empty());
        self.startup_pages.truncate(20);
        self.custom_search_url = self.custom_search_url.trim().to_string();
        self.xiro_search_url = self
            .xiro_search_url
            .trim()
            .trim_end_matches('/')
            .to_string();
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
    fn xiro_search_is_the_default_engine() {
        let s = Settings::default();
        assert_eq!(s.engine().name(), "XIRO Search");
        assert_eq!(
            s.engine().search_url("rust memory").as_str(),
            "http://127.0.0.1:8720/search?q=rust+memory"
        );
    }

    #[test]
    fn xiro_search_address_can_be_moved() {
        let mut s = Settings::default();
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
}
