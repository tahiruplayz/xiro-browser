//! Keyboard shortcuts, shared by web content, the toolbar and the menus.
//! Keys are Windows virtual-key codes.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Shortcut {
    NewTab,
    CloseTab,
    ReopenClosedTab,
    NewWindow,
    NewPrivateWindow,
    CloseWindow,
    NextTab,
    PreviousTab,
    /// Zero-based position.
    SelectTab(u8),
    SelectLastTab,
    FocusAddress,
    FocusSearch,
    Back,
    Forward,
    Home,
    Reload,
    HardReload,
    /// Escape: stops loading (and is otherwise passed to the page).
    Stop,
    BookmarkPage,
    BookmarkAllTabs,
    ToggleBookmarksBar,
    ShowBookmarks,
    ShowHistory,
    ShowDownloads,
    ShowSettings,
    ClearBrowsingData,
    Find,
    FindNext,
    FindPrevious,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Fullscreen,
    DevTools,
    Print,
    ToggleMute,
}

mod vk {
    pub const TAB: u32 = 0x09;
    pub const ESCAPE: u32 = 0x1B;
    pub const PAGE_UP: u32 = 0x21;
    pub const PAGE_DOWN: u32 = 0x22;
    pub const HOME: u32 = 0x24;
    pub const LEFT: u32 = 0x25;
    pub const RIGHT: u32 = 0x27;
    pub const DELETE: u32 = 0x2E;
    pub const NUMPAD0: u32 = 0x60;
    pub const NUMPAD_ADD: u32 = 0x6B;
    pub const NUMPAD_SUBTRACT: u32 = 0x6D;
    pub const F3: u32 = 0x72;
    pub const F4: u32 = 0x73;
    pub const F5: u32 = 0x74;
    pub const F6: u32 = 0x75;
    pub const F11: u32 = 0x7A;
    pub const F12: u32 = 0x7B;
    pub const PLUS: u32 = 0xBB;
    pub const COMMA: u32 = 0xBC;
    pub const MINUS: u32 = 0xBD;
    // Browser keys on keyboards and mice.
    pub const BROWSER_BACK: u32 = 0xA6;
    pub const BROWSER_FORWARD: u32 = 0xA7;
    pub const BROWSER_REFRESH: u32 = 0xA8;
    pub const BROWSER_STOP: u32 = 0xA9;
    pub const BROWSER_SEARCH: u32 = 0xAA;
    pub const BROWSER_FAVORITES: u32 = 0xAB;
    pub const BROWSER_HOME: u32 = 0xAC;
}

const fn letter(c: u8) -> u32 {
    c as u32
}

/// The shortcut for a key press, if any. AltGr arrives as Ctrl+Alt and never
/// matches (no shortcut uses both).
pub fn lookup(ctrl: bool, shift: bool, alt: bool, key: u32) -> Option<Shortcut> {
    use Shortcut as S;
    const T: u32 = letter(b'T');
    const W: u32 = letter(b'W');
    const N: u32 = letter(b'N');
    Some(match (ctrl, shift, alt, key) {
        (true, false, false, T) => S::NewTab,
        (true, true, false, T) => S::ReopenClosedTab,
        (true, false, false, W) | (true, false, false, vk::F4) => S::CloseTab,
        (true, true, false, W) => S::CloseWindow,
        (true, false, false, N) => S::NewWindow,
        (true, true, false, N) => S::NewPrivateWindow,
        (true, false, false, vk::TAB) | (true, false, false, vk::PAGE_DOWN) => S::NextTab,
        (true, true, false, vk::TAB) | (true, false, false, vk::PAGE_UP) => S::PreviousTab,
        (true, false, false, 0x31..=0x38) => S::SelectTab((key - 0x31) as u8),
        (true, false, false, 0x39) => S::SelectLastTab,
        (true, false, false, k) if k == letter(b'L') => S::FocusAddress,
        (false, false, true, k) if k == letter(b'D') => S::FocusAddress,
        (false, false, false, vk::F6) => S::FocusAddress,
        (true, false, false, k) if k == letter(b'K') || k == letter(b'E') => S::FocusSearch,
        (false, false, false, vk::BROWSER_SEARCH) => S::FocusSearch,
        (false, false, true, vk::LEFT) | (false, false, false, vk::BROWSER_BACK) => S::Back,
        (false, false, true, vk::RIGHT) | (false, false, false, vk::BROWSER_FORWARD) => S::Forward,
        (false, false, true, vk::HOME) | (false, false, false, vk::BROWSER_HOME) => S::Home,
        (false, false, false, vk::F5) | (false, false, false, vk::BROWSER_REFRESH) => S::Reload,
        (true, false, false, k) if k == letter(b'R') => S::Reload,
        (true, false, false, vk::F5) | (false, true, false, vk::F5) => S::HardReload,
        (true, true, false, k) if k == letter(b'R') => S::HardReload,
        (false, false, false, vk::ESCAPE) | (false, false, false, vk::BROWSER_STOP) => S::Stop,
        (true, false, false, k) if k == letter(b'D') => S::BookmarkPage,
        (true, true, false, k) if k == letter(b'D') => S::BookmarkAllTabs,
        (true, true, false, k) if k == letter(b'B') => S::ToggleBookmarksBar,
        (true, true, false, k) if k == letter(b'O') => S::ShowBookmarks,
        (false, false, false, vk::BROWSER_FAVORITES) => S::ShowBookmarks,
        (true, false, false, k) if k == letter(b'H') => S::ShowHistory,
        (true, false, false, k) if k == letter(b'J') => S::ShowDownloads,
        (true, false, false, vk::COMMA) => S::ShowSettings,
        (true, true, false, vk::DELETE) => S::ClearBrowsingData,
        (true, false, false, k) if k == letter(b'F') => S::Find,
        (false, false, false, vk::F3) => S::FindNext,
        (true, false, false, k) if k == letter(b'G') => S::FindNext,
        (false, true, false, vk::F3) => S::FindPrevious,
        (true, true, false, k) if k == letter(b'G') => S::FindPrevious,
        (true, _, false, vk::PLUS) | (true, false, false, vk::NUMPAD_ADD) => S::ZoomIn,
        (true, _, false, vk::MINUS) | (true, false, false, vk::NUMPAD_SUBTRACT) => S::ZoomOut,
        (true, false, false, 0x30) | (true, false, false, vk::NUMPAD0) => S::ZoomReset,
        (false, false, false, vk::F11) => S::Fullscreen,
        (false, false, false, vk::F12) => S::DevTools,
        (true, true, false, k) if k == letter(b'I') => S::DevTools,
        (true, false, false, k) if k == letter(b'P') => S::Print,
        (true, false, false, k) if k == letter(b'M') => S::ToggleMute,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_shortcuts() {
        let ctrl = |k: u8| lookup(true, false, false, u32::from(k));
        assert_eq!(ctrl(b'T'), Some(Shortcut::NewTab));
        assert_eq!(lookup(true, true, false, u32::from(b'T')), Some(Shortcut::ReopenClosedTab));
        assert_eq!(ctrl(b'1'), Some(Shortcut::SelectTab(0)));
        assert_eq!(ctrl(b'8'), Some(Shortcut::SelectTab(7)));
        assert_eq!(ctrl(b'9'), Some(Shortcut::SelectLastTab));
        assert_eq!(ctrl(b'0'), Some(Shortcut::ZoomReset));
        assert_eq!(lookup(false, false, true, 0x25), Some(Shortcut::Back));
        assert_eq!(lookup(false, false, false, 0x1B), Some(Shortcut::Stop));
    }

    #[test]
    fn typing_is_never_a_shortcut() {
        for key in 0x30..=0x5A {
            assert_eq!(lookup(false, false, false, key), None, "{key:#x}");
            assert_eq!(lookup(false, true, false, key), None, "shift+{key:#x}");
            assert_eq!(lookup(true, false, true, key), None, "altgr+{key:#x}");
        }
        for editing in *b"ACVXZY" {
            assert_eq!(lookup(true, false, false, u32::from(editing)), None);
        }
    }
}
