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

/// Where to put a popup of `width`×`height` in a window of size `window` (CSS
/// pixels): below the anchor, else above, shrunk to fit the window. Returns
/// `(x, y, width, height)`.
pub fn place_popup(anchor: Anchor, align: Align, width: f64, height: f64, window: (f64, f64)) -> (f64, f64, f64, f64) {
    const MARGIN: f64 = 6.0;
    let width = width.min(window.0 - 2.0 * MARGIN).max(1.0);
    let x = match align {
        Align::Left => anchor.x,
        Align::Right => anchor.x + anchor.width - width,
    };
    let x = x.min(window.0 - width - MARGIN).max(MARGIN);
    let below = anchor.y + anchor.height;
    let room_below = window.1 - below - MARGIN;
    let room_above = anchor.y - MARGIN;
    let (y, height) = if height <= room_below {
        (below, height)
    } else if height <= room_above {
        (anchor.y - height, height)
    } else if room_below >= room_above {
        (below, room_below)
    } else {
        (MARGIN, room_above)
    };
    (x, y.max(0.0), width, height.max(1.0))
}

/// Which native window loop to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowDragMode {
    /// The title bar: drag to move, double-click to maximise.
    Move,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[allow(dead_code)] // referenced through `serde(default = "yes")`
fn yes() -> bool {
    true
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
    /// Sent by the popup to the window's UI (selection in a list, ...).
    ToChrome { event: Value },
    // --------------------------------------------------------------- chrome
    SetChromeHeight { height: f64 },
    /// Room the UI needs to the left of the page for a vertical tab strip (CSS pixels).
    SetChromeInset { width: f64 },
    /// Starts a native move or resize: Windows then runs its own loop, so snapping,
    /// double-click-to-maximise and edge resizing behave exactly as on any window.
    WindowDrag { mode: WindowDragMode },
    /// Copies from one profile of another browser. Cookies are written straight into
    /// WebView2's own store by the engine and never travel through the interface.
    RunImport {
        family: crate::import::Family,
        profile: String,
        #[serde(default)]
        bookmarks: bool,
        #[serde(default)]
        history: bool,
        #[serde(default)]
        cookies: bool,
    },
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
    /// The popup's current content, asked for when it loads.
    OverlayContent,
    /// CPU, memory, uptime and battery for the New Tab widgets.
    SystemStats,
    /// Browsers and profiles the importer can read on this computer.
    ImportSources,
    /// Counts of what one profile holds.
    ImportPreview { profile: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn run_import_uses_the_wire_format_the_interface_sends() {
        // src/types.ts sends exactly this; the engine must accept it unchanged.
        let c: Command = serde_json::from_value(json!({
            "type": "runImport",
            "family": "chromium",
            "profile": "Default",
            "bookmarks": true,
            "history": false,
            "cookies": true
        }))
        .unwrap();
        assert_eq!(
            c,
            Command::RunImport {
                family: crate::import::Family::Chromium,
                profile: "Default".into(),
                bookmarks: true,
                history: false,
                cookies: true
            }
        );
    }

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
    fn popups_stay_inside_the_window() {
        let window = (1000.0, 700.0);
        let button = Anchor { x: 960.0, y: 44.0, width: 30.0, height: 28.0 };
        assert_eq!(place_popup(button, Align::Right, 260.0, 400.0, window), (730.0, 72.0, 260.0, 400.0));
        assert_eq!(place_popup(button, Align::Left, 260.0, 400.0, window).0, 734.0, "pushed back inside");
        let low = Anchor { x: 0.0, y: 650.0, width: 0.0, height: 0.0 };
        assert_eq!(place_popup(low, Align::Left, 200.0, 300.0, window), (6.0, 350.0, 200.0, 300.0), "flips above");
        let tall = place_popup(button, Align::Right, 260.0, 2000.0, window);
        assert_eq!((tall.1, tall.3), (72.0, 622.0), "shrunk to the room below");
    }

    #[test]
    fn time_ranges() {
        assert_eq!(TimeRange::All.since(10), 0);
        assert_eq!(TimeRange::Hour.since(3_600_001), 1);
    }
}
