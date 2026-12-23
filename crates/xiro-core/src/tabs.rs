//! The tab strip model: ordering, activation and per-tab page state.
//!
//! This is the single source of truth for what the UI shows. The engine updates
//! it from WebView2 events; it never creates or destroys WebViews itself.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TabId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TabStatus {
    #[default]
    Ok,
    /// The last navigation failed (DNS, connection refused, TLS, ...).
    Error { code: String },
    /// The renderer process for this tab died.
    Crashed { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub status: TabStatus,
    /// True only for tabs backed by an isolated InPrivate WebView2 profile.
    pub private: bool,
    pub opener: Option<TabId>,
    pub blocked_popups: u32,
}

impl Tab {
    fn new(id: TabId, spec: NewTab) -> Self {
        Tab {
            id,
            url: spec.url,
            title: String::new(),
            loading: false,
            can_go_back: false,
            can_go_forward: false,
            status: TabStatus::Ok,
            private: spec.private,
            opener: spec.opener,
            blocked_popups: 0,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct NewTab {
    pub url: String,
    pub private: bool,
    pub opener: Option<TabId>,
}

impl NewTab {
    pub fn url(url: impl Into<String>) -> Self {
        NewTab { url: url.into(), ..Default::default() }
    }
}

/// Result of closing a tab.
#[derive(Debug)]
pub struct Closed {
    pub tab: Tab,
    /// The tab that became active because the active one was closed.
    pub activated: Option<TabId>,
}

#[derive(Debug, Default)]
pub struct TabStrip {
    tabs: Vec<Tab>,
    active: Option<TabId>,
    last_id: u64,
}

impl TabStrip {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a tab. Tabs opened by a page (popups) go right after their opener and
    /// its other children; others go at the end. IDs are never reused.
    pub fn open(&mut self, spec: NewTab, activate: bool) -> TabId {
        self.last_id += 1;
        let id = TabId(self.last_id);
        let position = match spec.opener.and_then(|o| self.index_of(o)) {
            Some(opener_idx) => {
                let opener = self.tabs[opener_idx].id;
                let mut i = opener_idx + 1;
                while i < self.tabs.len() && self.tabs[i].opener == Some(opener) {
                    i += 1;
                }
                i
            }
            None => self.tabs.len(),
        };
        self.tabs.insert(position, Tab::new(id, spec));
        if activate || self.active.is_none() {
            self.active = Some(id);
        }
        id
    }

    /// Removes a tab. If it was active, activates its opener (if still open),
    /// otherwise the right neighbour, otherwise the left neighbour.
    pub fn close(&mut self, id: TabId) -> Option<Closed> {
        let index = self.index_of(id)?;
        let tab = self.tabs.remove(index);
        let mut activated = None;
        if self.active == Some(id) {
            let next = tab
                .opener
                .filter(|o| self.index_of(*o).is_some())
                .or_else(|| self.tabs.get(index).map(|t| t.id))
                .or_else(|| self.tabs.last().map(|t| t.id));
            self.active = next;
            activated = next;
        }
        for t in &mut self.tabs {
            if t.opener == Some(id) {
                t.opener = None;
            }
        }
        Some(Closed { tab, activated })
    }

    /// Returns false if the tab does not exist.
    pub fn activate(&mut self, id: TabId) -> bool {
        if self.index_of(id).is_none() {
            return false;
        }
        self.active = Some(id);
        true
    }

    /// The tab after (or before) the active one, wrapping around.
    pub fn neighbour(&self, forward: bool) -> Option<TabId> {
        let index = self.index_of(self.active?)?;
        let len = self.tabs.len();
        let next = if forward { (index + 1) % len } else { (index + len - 1) % len };
        Some(self.tabs[next].id)
    }

    pub fn active(&self) -> Option<TabId> {
        self.active
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(strip: &TabStrip) -> Vec<u64> {
        strip.tabs().iter().map(|t| t.id.0).collect()
    }

    fn open(strip: &mut TabStrip, activate: bool) -> TabId {
        strip.open(NewTab::url("about:blank"), activate)
    }

    #[test]
    fn first_tab_is_active_even_if_opened_in_background() {
        let mut s = TabStrip::new();
        let a = open(&mut s, false);
        assert_eq!(s.active(), Some(a));
    }

    #[test]
    fn ids_are_never_reused() {
        let mut s = TabStrip::new();
        let a = open(&mut s, true);
        s.close(a).unwrap();
        let b = open(&mut s, true);
        assert_ne!(a, b);
    }

    #[test]
    fn popups_are_inserted_after_opener_and_siblings() {
        let mut s = TabStrip::new();
        let a = open(&mut s, true);
        let b = open(&mut s, false);
        let p1 = s.open(NewTab { opener: Some(a), ..Default::default() }, true);
        let p2 = s.open(NewTab { opener: Some(a), ..Default::default() }, false);
        assert_eq!(ids(&s), vec![a.0, p1.0, p2.0, b.0]);
        assert_eq!(s.active(), Some(p1));
    }

    #[test]
    fn closing_active_tab_prefers_opener_then_right_then_left() {
        let mut s = TabStrip::new();
        let a = open(&mut s, true);
        let b = open(&mut s, false);
        let c = open(&mut s, false);

        let popup = s.open(NewTab { opener: Some(c), ..Default::default() }, true);
        assert_eq!(s.close(popup).unwrap().activated, Some(c));

        s.activate(b);
        assert_eq!(s.close(b).unwrap().activated, Some(c));
        assert_eq!(s.close(c).unwrap().activated, Some(a));
        assert_eq!(s.close(a).unwrap().activated, None);
        assert!(s.is_empty());
    }

    #[test]
    fn closing_background_tab_keeps_active() {
        let mut s = TabStrip::new();
        let a = open(&mut s, true);
        let b = open(&mut s, false);
        let closed = s.close(b).unwrap();
        assert_eq!(closed.activated, None);
        assert_eq!(s.active(), Some(a));
        assert!(s.close(b).is_none());
    }

    #[test]
    fn closing_opener_clears_references() {
        let mut s = TabStrip::new();
        let a = open(&mut s, true);
        let p = s.open(NewTab { opener: Some(a), ..Default::default() }, true);
        s.close(a).unwrap();
        assert_eq!(s.get(p).unwrap().opener, None);
    }

    #[test]
    fn neighbour_wraps() {
        let mut s = TabStrip::new();
        let a = open(&mut s, true);
        let b = open(&mut s, false);
        let c = open(&mut s, false);
        assert_eq!(s.neighbour(false), Some(c));
        assert_eq!(s.neighbour(true), Some(b));
        s.activate(c);
        assert_eq!(s.neighbour(true), Some(a));
    }

    #[test]
    fn activate_unknown_tab_fails() {
        let mut s = TabStrip::new();
        open(&mut s, true);
        assert!(!s.activate(TabId(99)));
    }
}
