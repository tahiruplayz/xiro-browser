//! Messages between XIRO's trusted UI (toolbar, internal pages, menus) and the
//! engine. Web content can send none of these.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    permissions::PermissionKind,
    tabs::{GroupColor, GroupId, TabId},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Disposition {
    #[default]
    Current,
    NewTab,
    BackgroundTab,
    NewWindow,
    PrivateWindow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TimeRange {
    Hour,
    Day,
    Week,
    Month,
    All,
}

impl TimeRange {
    /// Start of the range in milliseconds since the Unix epoch.
    pub fn since(self, now: i64) -> i64 {
        const HOUR: i64 = 60 * 60 * 1000;
        match self {
            TimeRange::Hour => now - HOUR,
            TimeRange::Day => now - 24 * HOUR,
            TimeRange::Week => now - 7 * 24 * HOUR,
            TimeRange::Month => now - 28 * 24 * HOUR,
            TimeRange::All => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClearWhat {
    pub history: bool,
    pub downloads: bool,
    pub cookies: bool,
    pub cache: bool,
    pub passwords: bool,
    pub autofill: bool,
    pub permissions: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadAction {
    Pause,
    Resume,
    Cancel,
    Open,
    /// Open a file type that can run code, after confirmation.
    OpenAnyway,
    ShowInFolder,
    Remove,
    Retry,
}

/// Where a popup or menu is anchored, in chrome CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Anchor {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Align {
    /// Left edges line up.
    #[default]
    Left,
    /// Right edges line up.
    Right,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Command {
    // ----------------------------------------------------------------- tabs
    NewTab {
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        background: bool,
    },
    CloseTab { id: TabId },
    CloseOtherTabs { id: TabId },
    CloseTabsToRight { id: TabId },
    ActivateTab { id: TabId },
    CycleTab { forward: bool },
    DuplicateTab { id: TabId },
    ReopenClosed {
        #[serde(default)]
        index: usize,
    },
    MoveTab { id: TabId, index: usize },
    PinTab { id: TabId, pinned: bool },
    MuteTab { id: TabId, muted: bool },
    MoveTabToNewWindow { id: TabId },
    // --------------------------------------------------------------- groups
    /// Adds the tab to `group`, or to a new group.
    GroupTab {
        id: TabId,
        #[serde(default)]
        group: Option<GroupId>,
    },
    UngroupTab { id: TabId },
    UpdateGroup {
        group: GroupId,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        color: Option<GroupColor>,
        #[serde(default)]
        collapsed: Option<bool>,
    },
    Ungroup { group: GroupId },
    CloseGroup { group: GroupId },
    // ----------------------------------------------------------- navigation
    Navigate { id: TabId, input: String },
    Open {
        url: String,
        #[serde(default)]
        disposition: Disposition,
    },
    GoBack { id: TabId },
    GoForward { id: TabId },
    Reload {
        id: TabId,
        #[serde(default)]
        ignore_cache: bool,
    },
    Stop { id: TabId },
    GoHome,
    // ----------------------------------------------------------------- page
    ZoomIn { id: TabId },
    ZoomOut { id: TabId },
    ZoomReset { id: TabId },
    Find {
        id: TabId,
        text: String,
        #[serde(default)]
        match_case: bool,
    },
    FindNext { id: TabId, forward: bool },
    FindClose { id: TabId },
    Print { id: TabId },
    DevTools { id: TabId },
    FocusContent,
    ToggleFullscreen,
    // -------------------------------------------------------------- windows
    NewWindow {
        #[serde(default)]
        private: bool,
    },
    CloseWindow,
    Minimize,
    ToggleMaximize,
    // ------------------------------------------------------------ bookmarks
    /// Bookmarks the page (if it is not yet) so the editor can show it.
    BookmarkPage { id: TabId },
    SaveBookmark {
        id: i64,
        title: String,
        #[serde(default)]
        url: Option<String>,
        parent: i64,
    },
    AddBookmark { parent: i64, title: String, url: String },
    AddFolder { parent: i64, title: String },
    MoveBookmark {
        id: i64,
        parent: i64,
        #[serde(default)]
        index: Option<usize>,
    },
    DeleteBookmark { id: i64 },
    /// Opens every bookmark in a folder.
    OpenBookmarkFolder {
        id: i64,
        #[serde(default)]
        new_window: bool,
    },
    BookmarkAllTabs,
    ImportBookmarks,
    ExportBookmarks,
    // -------------------------------------------------------------- history
    DeleteVisits { ids: Vec<i64> },
    DeleteHistoryUrl { url: String },
    ClearData { what: ClearWhat, range: TimeRange },
    // ------------------------------------------------------------ downloads
    Download { id: i64, action: DownloadAction },
    ClearDownloads,
    OpenDownloadsFolder,
    // ---------------------------------------------------------- permissions
    AnswerPermission {
        request: u64,
        allow: bool,
        #[serde(default)]
        remember: bool,
    },
    SetPermission {
        origin: String,
        kind: PermissionKind,
        #[serde(default)]
        allow: Option<bool>,
    },
    /// Deletes cookies and stored data of one site.
    ClearSiteData { id: TabId },
    /// Accepts the insecure version of a page after HTTPS-only blocked it.
    ProceedInsecure { id: TabId },
    // ------------------------------------------------------------- settings
    UpdateSettings { patch: Value },
    ChooseDownloadFolder,
    // ------------------------------------------------------------- profiles
    CreateProfile { name: String, color: String },
    UpdateProfile { id: String, name: String, color: String },
    DeleteProfile { id: String },
    OpenProfile { id: String },
    // -------------------------------------------------------- popups, menus
    ShowOverlay {
        anchor: Anchor,
        content: Value,
        #[serde(default)]
        focus: bool,
        #[serde(default)]
        align: Align,
    },
    HideOverlay,
    /// Sent by the popup once it has measured its content (CSS pixels).
    OverlaySize { width: f64, height: f64 },
    /// Sent by the popup: an item was chosen in a page context menu.
    ContextMenuResult {
        request: u64,
        #[serde(default)]
        command_id: Option<i32>,
    },
    // --------------------------------------------------------------- chrome
    SetChromeHeight { height: f64 },
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Query {
    State,
    Settings,
    History {
        #[serde(default)]
        search: String,
        #[serde(default)]
        before: Option<i64>,
        limit: usize,
    },
    Bookmarks,
    Downloads,
    Suggest { input: String },
    TopSites { limit: usize },
    Profiles,
    Permissions,
    ClosedTabs,
    SiteInfo { id: TabId },
    About,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn commands_use_camel_case() {
        let c: Command = serde_json::from_value(json!({"type": "reload", "id": 3, "ignoreCache": true})).unwrap();
        assert_eq!(c, Command::Reload { id: TabId(3), ignore_cache: true });
        let c: Command = serde_json::from_value(json!({"type": "newTab"})).unwrap();
        assert_eq!(c, Command::NewTab { url: None, background: false });
        let c: Command =
            serde_json::from_value(json!({"type": "open", "url": "a.example", "disposition": "backgroundTab"}))
                .unwrap();
        assert_eq!(c, Command::Open { url: "a.example".into(), disposition: Disposition::BackgroundTab });
        let c: Command = serde_json::from_value(
            json!({"type": "clearData", "what": {"history": true}, "range": "hour"}),
        )
        .unwrap();
        assert!(matches!(c, Command::ClearData { what: ClearWhat { history: true, cache: false, .. }, .. }));
        assert!(serde_json::from_value::<Command>(json!({"type": "shutdown"})).is_err());
        assert_eq!(
            serde_json::from_value::<Query>(json!({"type": "siteInfo", "id": 1})).unwrap(),
            Query::SiteInfo { id: TabId(1) }
        );
    }

    #[test]
    fn time_ranges() {
        assert_eq!(TimeRange::All.since(10), 0);
        assert_eq!(TimeRange::Hour.since(3_600_001), 1);
    }
}
