//! What is saved to restore windows and tabs, and the recently closed list.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::tabs::{GroupColor, GroupId, NewTab, TabId, TabStrip};

pub const MAX_CLOSED: usize = 25;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub group: Option<u32>,
    pub favicon: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedGroup {
    pub id: u32,
    pub name: String,
    pub color: GroupColor,
    pub collapsed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SavedWindow {
    pub profile: String,
    /// Restored (not maximised) position in physical pixels.
    pub bounds: Option<Bounds>,
    pub maximized: bool,
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    pub groups: Vec<SavedGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Session {
    pub windows: Vec<SavedWindow>,
}

impl SavedWindow {
    /// The restorable tabs of a strip (private tabs are never saved).
    pub fn capture(strip: &TabStrip) -> SavedWindow {
        let tabs: Vec<_> = strip.tabs().iter().filter(|t| !t.private && !t.url.is_empty()).collect();
        let active = strip.active().and_then(|a| tabs.iter().position(|t| t.id == a)).unwrap_or(0);
        let groups = strip
            .groups()
            .iter()
            .filter(|g| tabs.iter().any(|t| t.group == Some(g.id)))
            .map(|g| SavedGroup { id: g.id.0, name: g.name.clone(), color: g.color, collapsed: g.collapsed })
            .collect();
        SavedWindow {
            tabs: tabs
                .iter()
                .map(|t| SavedTab {
                    url: t.url.clone(),
                    title: t.title.clone(),
                    pinned: t.pinned,
                    group: t.group.map(|g| g.0),
                    favicon: t.favicon.clone(),
                })
                .collect(),
            active,
            groups,
            ..Default::default()
        }
    }

    /// Recreates the tabs and groups in an empty strip. `next_id` supplies ids.
    /// Returns the ids in order; the saved active tab is activated.
    pub fn restore(&self, strip: &mut TabStrip, mut next_id: impl FnMut() -> TabId) -> Vec<TabId> {
        let groups: HashMap<u32, GroupId> = self
            .groups
            .iter()
            .filter(|g| self.tabs.iter().any(|t| t.group == Some(g.id)))
            .map(|g| (g.id, strip.restore_group(g.name.clone(), g.color, false)))
            .collect();
        let mut ids = Vec::new();
        let base = strip.len();
        for (i, tab) in self.tabs.iter().enumerate() {
            let id = next_id();
            let spec = NewTab {
                url: tab.url.clone(),
                title: tab.title.clone(),
                favicon: tab.favicon.clone(),
                pinned: tab.pinned,
                index: Some(base + i),
                group: tab.group.and_then(|g| groups.get(&g).copied()),
                ..Default::default()
            };
            strip.open_with_id(id, spec, false);
            ids.push(id);
        }
        if let Some(&active) = ids.get(self.active).or(ids.first()) {
            strip.activate(active);
        }
        for g in self.groups.iter().filter(|g| g.collapsed) {
            if let Some(&id) = groups.get(&g.id) {
                strip.set_collapsed(id, true);
            }
        }
        ids
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ClosedEntry {
    Tab { tab: SavedTab, index: usize, group: Option<SavedGroup> },
    Window { window: SavedWindow },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ClosedList(Vec<ClosedEntry>);

impl ClosedList {
    pub fn push(&mut self, entry: ClosedEntry) {
        let empty = match &entry {
            ClosedEntry::Tab { tab, .. } => tab.url.is_empty() || tab.url == "xiro://newtab",
            ClosedEntry::Window { window } => window.tabs.iter().all(|t| t.url == "xiro://newtab"),
        };
        if empty {
            return;
        }
        self.0.push(entry);
        if self.0.len() > MAX_CLOSED {
            self.0.remove(0);
        }
    }

    /// Takes an entry; `index` 0 is the most recently closed.
    pub fn take(&mut self, index: usize) -> Option<ClosedEntry> {
        let at = self.0.len().checked_sub(index + 1)?;
        Some(self.0.remove(at))
    }

    /// Most recent first.
    pub fn entries(&self) -> impl Iterator<Item = &ClosedEntry> {
        self.0.iter().rev()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_and_restore_keep_order_pins_groups_and_active() {
        let mut s = TabStrip::new();
        let a = s.open(NewTab::url("https://a.example/"), true);
        let b = s.open(NewTab::url("https://b.example/"), false);
        let c = s.open(NewTab::url("https://c.example/"), false);
        s.open(NewTab { url: "https://secret.example/".into(), private: true, ..Default::default() }, false);
        s.set_pinned(c, true);
        let g = s.new_group(a, "Work", Some(GroupColor::Green)).unwrap();
        s.add_to_group(b, g);
        s.activate(b);
        let saved = SavedWindow::capture(&s);
        assert_eq!(saved.tabs.len(), 3, "private tabs are not saved");

        let mut restored = TabStrip::new();
        let mut next = 100;
        let ids = saved.restore(&mut restored, || {
            next += 1;
            TabId(next)
        });
        assert_eq!(ids.len(), 3);
        let urls: Vec<_> = restored.tabs().iter().map(|t| t.url.as_str()).collect();
        assert_eq!(urls, ["https://c.example/", "https://a.example/", "https://b.example/"]);
        assert!(restored.tabs()[0].pinned);
        assert_eq!(restored.groups()[0].name, "Work");
        assert_eq!(restored.tabs()[1].group, restored.tabs()[2].group);
        assert_eq!(restored.active(), Some(ids[2]));
        restored.check_invariants().unwrap();
        let json = serde_json::to_string(&Session { windows: vec![saved.clone()] }).unwrap();
        assert_eq!(serde_json::from_str::<Session>(&json).unwrap().windows[0], saved);
    }

    #[test]
    fn closed_list_is_bounded_and_skips_empty_tabs() {
        let mut list = ClosedList::default();
        let entry = |url: &str| ClosedEntry::Tab {
            tab: SavedTab { url: url.into(), ..Default::default() },
            index: 0,
            group: None,
        };
        list.push(entry("xiro://newtab"));
        assert!(list.is_empty());
        for i in 0..MAX_CLOSED + 5 {
            list.push(entry(&format!("https://{i}.example/")));
        }
        assert_eq!(list.entries().count(), MAX_CLOSED);
        match list.take(0) {
            Some(ClosedEntry::Tab { tab, .. }) => assert_eq!(tab.url, "https://29.example/"),
            other => panic!("{other:?}"),
        }
        assert!(list.take(99).is_none());
    }
}
