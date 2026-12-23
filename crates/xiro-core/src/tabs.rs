//! The tab strip model of one window: ordering, activation, pinned tabs, tab
//! groups and per-tab page state.
//!
//! This is the single source of truth for what the UI shows. The engine updates
//! it from WebView2 events; it never creates or destroys WebViews itself.
//!
//! Invariants: pinned tabs come first and are never grouped; the tabs of a group
//! are contiguous; groups without tabs do not exist.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TabId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GroupId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum GroupColor {
    #[default]
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Purple,
    Grey,
}

impl GroupColor {
    const ALL: [GroupColor; 8] = [
        GroupColor::Red,
        GroupColor::Orange,
        GroupColor::Yellow,
        GroupColor::Green,
        GroupColor::Cyan,
        GroupColor::Blue,
        GroupColor::Purple,
        GroupColor::Grey,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    pub color: GroupColor,
    pub collapsed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TabStatus {
    #[default]
    Ok,
    /// The last navigation failed (DNS, connection refused, TLS, ...).
    Error { code: String },
    /// HTTPS-only mode: the secure version failed; the user may continue.
    Insecure { url: String },
    /// The renderer process for this tab died.
    Crashed { reason: String },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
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
    pub pinned: bool,
    pub group: Option<GroupId>,
    /// `data:` URL of the page icon.
    pub favicon: Option<String>,
    pub audible: bool,
    pub muted: bool,
    pub zoom: f64,
    /// Discarded to save memory (or not loaded yet after a restart).
    pub asleep: bool,
    /// The site's certificate was rejected; no padlock, even if the user
    /// chose to continue.
    pub untrusted: bool,
}

impl Tab {
    fn new(id: TabId, spec: NewTab) -> Self {
        Tab {
            id,
            url: spec.url,
            title: spec.title,
            loading: false,
            can_go_back: false,
            can_go_forward: false,
            status: TabStatus::Ok,
            private: spec.private,
            opener: spec.opener,
            blocked_popups: 0,
            pinned: spec.pinned,
            group: None,
            favicon: spec.favicon,
            audible: false,
            muted: false,
            zoom: 1.0,
            asleep: false,
            untrusted: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct NewTab {
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub private: bool,
    pub pinned: bool,
    pub opener: Option<TabId>,
    /// Desired position; clamped to the zone and group rules.
    pub index: Option<usize>,
    /// Join this group (if it exists).
    pub group: Option<GroupId>,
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
    /// Position it had.
    pub index: usize,
    /// The group it belonged to (which may be gone now).
    pub group: Option<Group>,
    /// The tab that became active because the active one was closed.
    pub activated: Option<TabId>,
}

#[derive(Debug, Default)]
pub struct TabStrip {
    tabs: Vec<Tab>,
    groups: Vec<Group>,
    active: Option<TabId>,
    last_id: u64,
    last_group: u32,
}

impl TabStrip {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a tab with the next free id. See [`TabStrip::open_with_id`].
    pub fn open(&mut self, spec: NewTab, activate: bool) -> TabId {
        let id = TabId(self.last_id + 1);
        self.open_with_id(id, spec, activate);
        id
    }

    /// Adds a tab. Ids must be unique (the engine shares one counter between
    /// windows). Tabs opened by a page (popups) go right after their opener and
    /// its other children and join its group; others go to `spec.index` or the
    /// end.
    pub fn open_with_id(&mut self, id: TabId, spec: NewTab, activate: bool) {
        debug_assert!(self.index_of(id).is_none(), "duplicate tab id");
        self.last_id = self.last_id.max(id.0);
        let pinned = spec.pinned;
        let opener = spec.opener.and_then(|o| self.index_of(o));
        let group = spec.group.filter(|g| self.group(*g).is_some());
        let position = match (opener, spec.index) {
            (_, Some(index)) => index,
            (Some(opener_idx), None) if !pinned => {
                let opener_id = self.tabs[opener_idx].id;
                let mut i = opener_idx + 1;
                while i < self.tabs.len() && self.tabs[i].opener == Some(opener_id) {
                    i += 1;
                }
                i
            }
            _ => self.tabs.len(),
        };
        let inherit = match opener {
            Some(i) if spec.index.is_none() && !pinned => self.tabs[i].group,
            _ => None,
        };
        let position = self.clamp_to_zone(position, pinned);
        self.tabs.insert(position, Tab::new(id, spec));
        if !pinned {
            if let Some(g) = group.or(inherit) {
                self.tabs[position].group = Some(g);
                self.make_contiguous(id);
            } else if let Some(g) = self.surrounding_group(position) {
                // Inserted in the middle of a group: join it.
                self.tabs[position].group = Some(g);
            }
        }
        if activate || self.active.is_none() {
            self.activate(id);
        }
    }

    /// Removes a tab. If it was active, activates its opener (if still open),
    /// otherwise the right neighbour, otherwise the left neighbour.
    pub fn close(&mut self, id: TabId) -> Option<Closed> {
        let index = self.index_of(id)?;
        let tab = self.tabs.remove(index);
        let group = tab.group.and_then(|g| self.group(g)).cloned();
        let mut activated = None;
        if self.active == Some(id) {
            let next = tab
                .opener
                .filter(|o| self.index_of(*o).is_some_and(|i| self.visible_in_strip(i)))
                .or_else(|| self.visible_from(index, true))
                .or_else(|| self.visible_from(index, false))
                .or_else(|| self.tabs.get(index).or(self.tabs.last()).map(|t| t.id));
            self.active = None;
            activated = next;
            if let Some(next) = next {
                self.activate(next);
            }
        }
        for t in &mut self.tabs {
            if t.opener == Some(id) {
                t.opener = None;
            }
        }
        self.drop_empty_groups();
        Some(Closed { tab, index, group, activated })
    }

    /// Returns false if the tab does not exist. Activating a tab expands its
    /// group.
    pub fn activate(&mut self, id: TabId) -> bool {
        let Some(index) = self.index_of(id) else { return false };
        self.active = Some(id);
        if let Some(g) = self.tabs[index].group {
            if let Some(group) = self.group_mut(g) {
                group.collapsed = false;
            }
        }
        true
    }

    /// The tab after (or before) the active one, wrapping around and skipping
    /// collapsed groups.
    pub fn neighbour(&self, forward: bool) -> Option<TabId> {
        let index = self.index_of(self.active?)?;
        let len = self.tabs.len();
        (1..=len)
            .map(|step| if forward { (index + step) % len } else { (index + len - step % len) % len })
            .find(|&i| self.visible_in_strip(i))
            .map(|i| self.tabs[i].id)
    }

    /// Ctrl+1…8 pick a tab by position; `None` picks the last one.
    pub fn nth(&self, index: Option<usize>) -> Option<TabId> {
        match index {
            Some(i) => self.tabs.get(i).map(|t| t.id),
            None => self.tabs.last().map(|t| t.id),
        }
    }

    // ------------------------------------------------------------ moving

    /// Moves a tab to `to` (its final index), staying in its pinned/unpinned
    /// zone. It joins or leaves groups depending on where it lands.
    pub fn move_tab(&mut self, id: TabId, to: usize) -> bool {
        let Some(from) = self.index_of(id) else { return false };
        let tab = self.tabs.remove(from);
        let pinned = tab.pinned;
        let own = tab.group;
        let alone = own.is_some_and(|g| !self.tabs.iter().any(|t| t.group == Some(g)));
        let to = self.clamp_to_zone(to, pinned);
        self.tabs.insert(to, tab);
        if !pinned {
            let left = to.checked_sub(1).and_then(|i| self.tabs[i].group);
            let right = self.tabs.get(to + 1).and_then(|t| t.group);
            self.tabs[to].group = match own {
                _ if left.is_some() && left == right => left,
                Some(g) if left == Some(g) || right == Some(g) || alone => Some(g),
                _ => None,
            };
        }
        self.drop_empty_groups();
        true
    }

    pub fn set_pinned(&mut self, id: TabId, pinned: bool) -> bool {
        let Some(from) = self.index_of(id) else { return false };
        if self.tabs[from].pinned == pinned {
            return true;
        }
        let mut tab = self.tabs.remove(from);
        tab.pinned = pinned;
        tab.group = None;
        // Pinning goes to the end of the pinned zone, unpinning to its boundary.
        let to = self.pinned_count();
        self.tabs.insert(to, tab);
        self.drop_empty_groups();
        true
    }

    pub fn pinned_count(&self) -> usize {
        self.tabs.iter().filter(|t| t.pinned).count()
    }

    // ------------------------------------------------------------ groups

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    fn group_mut(&mut self, id: GroupId) -> Option<&mut Group> {
        self.groups.iter_mut().find(|g| g.id == id)
    }

    /// Creates a group containing `tab` (pinned tabs are unpinned first).
    pub fn new_group(&mut self, tab: TabId, name: impl Into<String>, color: Option<GroupColor>) -> Option<GroupId> {
        self.index_of(tab)?;
        self.set_pinned(tab, false);
        self.ungroup_tab(tab);
        self.last_group += 1;
        let id = GroupId(self.last_group);
        let color = color.unwrap_or(GroupColor::ALL[(self.last_group as usize - 1) % GroupColor::ALL.len()]);
        self.groups.push(Group { id, name: name.into(), color, collapsed: false });
        let index = self.index_of(tab)?;
        self.tabs[index].group = Some(id);
        Some(id)
    }

    /// Restores a saved group (ids are remapped to stay unique).
    pub fn restore_group(&mut self, name: String, color: GroupColor, collapsed: bool) -> GroupId {
        self.last_group += 1;
        let id = GroupId(self.last_group);
        self.groups.push(Group { id, name, color, collapsed });
        id
    }

    /// Moves a tab into an existing group, next to its other tabs.
    pub fn add_to_group(&mut self, tab: TabId, group: GroupId) -> bool {
        if self.group(group).is_none() || self.index_of(tab).is_none() {
            return false;
        }
        self.set_pinned(tab, false);
        let Some(index) = self.index_of(tab) else { return false };
        if self.tabs[index].group == Some(group) {
            return true;
        }
        self.tabs[index].group = Some(group);
        self.make_contiguous(tab);
        self.drop_empty_groups();
        true
    }

    /// Removes one tab from its group, moving it just after the group if needed.
    pub fn ungroup_tab(&mut self, tab: TabId) -> bool {
        let Some(index) = self.index_of(tab) else { return false };
        let Some(group) = self.tabs[index].group else { return true };
        let last = self.tabs.iter().rposition(|t| t.group == Some(group)).unwrap_or(index);
        let mut t = self.tabs.remove(index);
        t.group = None;
        // After removal the last group member is at `last - 1` if it was after us.
        let to = if last > index { last } else { index };
        self.tabs.insert(to.min(self.tabs.len()), t);
        self.drop_empty_groups();
        true
    }

    /// Dissolves a group, keeping its tabs.
    pub fn ungroup(&mut self, group: GroupId) {
        for t in &mut self.tabs {
            if t.group == Some(group) {
                t.group = None;
            }
        }
        self.drop_empty_groups();
    }

    pub fn rename_group(&mut self, id: GroupId, name: String) {
        if let Some(g) = self.group_mut(id) {
            g.name = name;
        }
    }

    pub fn set_group_color(&mut self, id: GroupId, color: GroupColor) {
        if let Some(g) = self.group_mut(id) {
            g.color = color;
        }
    }

    /// Collapses or expands a group. Returns false if collapsing is impossible
    /// because no other tab could become active.
    pub fn set_collapsed(&mut self, id: GroupId, collapsed: bool) -> bool {
        if self.group(id).is_none() {
            return false;
        }
        if collapsed {
            let active_inside = self.active.and_then(|a| self.get(a)).is_some_and(|t| t.group == Some(id));
            if active_inside {
                let start = self.tabs.iter().position(|t| t.group == Some(id)).unwrap_or(0);
                let outside = self.tabs[start..]
                    .iter()
                    .find(|t| t.group != Some(id) && self.group_of_visible(t))
                    .or_else(|| self.tabs[..start].iter().rev().find(|t| self.group_of_visible(t)))
                    .map(|t| t.id);
                match outside {
                    Some(other) => self.active = Some(other),
                    None => return false,
                }
            }
        }
        if let Some(g) = self.group_mut(id) {
            g.collapsed = collapsed;
        }
        true
    }

    pub fn group_members(&self, id: GroupId) -> Vec<TabId> {
        self.tabs.iter().filter(|t| t.group == Some(id)).map(|t| t.id).collect()
    }

    // ------------------------------------------------------------ access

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

    // ------------------------------------------------------------ helpers

    fn group_of_visible(&self, tab: &Tab) -> bool {
        tab.group.and_then(|g| self.group(g)).is_none_or(|g| !g.collapsed)
    }

    fn visible_in_strip(&self, index: usize) -> bool {
        self.tabs.get(index).is_some_and(|t| self.group_of_visible(t))
    }

    /// First visible tab at or after `index` (or before it).
    fn visible_from(&self, index: usize, forward: bool) -> Option<TabId> {
        if forward {
            (index..self.tabs.len()).find(|&i| self.visible_in_strip(i)).map(|i| self.tabs[i].id)
        } else {
            (0..index.min(self.tabs.len())).rev().find(|&i| self.visible_in_strip(i)).map(|i| self.tabs[i].id)
        }
    }

    fn clamp_to_zone(&self, index: usize, pinned: bool) -> usize {
        let pinned_count = self.pinned_count();
        if pinned {
            index.min(pinned_count)
        } else {
            index.clamp(pinned_count, self.tabs.len())
        }
    }

    /// The group that surrounds position `index` on both sides.
    fn surrounding_group(&self, index: usize) -> Option<GroupId> {
        let left = index.checked_sub(1).and_then(|i| self.tabs.get(i)).and_then(|t| t.group);
        let right = self.tabs.get(index + 1).and_then(|t| t.group);
        left.filter(|g| right == Some(*g))
    }

    /// Moves `tab` next to the other members of its group, if it is apart.
    fn make_contiguous(&mut self, tab: TabId) {
        let Some(index) = self.index_of(tab) else { return };
        let Some(group) = self.tabs[index].group else { return };
        let others: Vec<usize> =
            (0..self.tabs.len()).filter(|&i| i != index && self.tabs[i].group == Some(group)).collect();
        let (Some(&first), Some(&last)) = (others.first(), others.last()) else { return };
        if index + 1 >= first && index <= last + 1 {
            return;
        }
        let t = self.tabs.remove(index);
        // Indices after `index` shifted down by one.
        let to = if index < first { first - 1 } else { last + 1 };
        self.tabs.insert(to, t);
    }

    fn drop_empty_groups(&mut self) {
        let tabs = &self.tabs;
        self.groups.retain(|g| tabs.iter().any(|t| t.group == Some(g.id)));
    }

    /// Checks the documented invariants (used by tests).
    pub fn check_invariants(&self) -> Result<(), String> {
        let pinned = self.pinned_count();
        if self.tabs.iter().take(pinned).any(|t| !t.pinned) {
            return Err("pinned tabs are not first".into());
        }
        if self.tabs.iter().any(|t| t.pinned && t.group.is_some()) {
            return Err("a pinned tab is grouped".into());
        }
        for g in &self.groups {
            let at: Vec<usize> = (0..self.tabs.len()).filter(|&i| self.tabs[i].group == Some(g.id)).collect();
            if at.is_empty() {
                return Err(format!("group {} is empty", g.id.0));
            }
            if at.last().unwrap() - at[0] + 1 != at.len() {
                return Err(format!("group {} is not contiguous", g.id.0));
            }
        }
        if self.tabs.iter().any(|t| t.group.is_some_and(|g| self.group(g).is_none())) {
            return Err("a tab refers to a missing group".into());
        }
        match self.active {
            Some(a) if self.get(a).is_none() => Err("active tab does not exist".into()),
            None if !self.tabs.is_empty() => Err("no active tab".into()),
            _ => Ok(()),
        }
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

    fn strip_of(n: usize) -> (TabStrip, Vec<TabId>) {
        let mut s = TabStrip::new();
        let tabs = (0..n).map(|_| open(&mut s, false)).collect();
        (s, tabs)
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
        assert_eq!((closed.activated, closed.index), (None, 1));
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
    fn neighbour_wraps_and_nth_selects() {
        let (mut s, t) = strip_of(3);
        assert_eq!(s.neighbour(false), Some(t[2]));
        assert_eq!(s.neighbour(true), Some(t[1]));
        s.activate(t[2]);
        assert_eq!(s.neighbour(true), Some(t[0]));
        assert_eq!(s.nth(Some(1)), Some(t[1]));
        assert_eq!(s.nth(Some(7)), None);
        assert_eq!(s.nth(None), Some(t[2]));
    }

    #[test]
    fn activate_unknown_tab_fails() {
        let (mut s, _) = strip_of(1);
        assert!(!s.activate(TabId(99)));
    }

    #[test]
    fn pinned_tabs_stay_first() {
        let (mut s, t) = strip_of(4);
        assert!(s.set_pinned(t[2], true));
        assert!(s.set_pinned(t[3], true));
        assert_eq!(ids(&s), vec![3, 4, 1, 2]);
        s.move_tab(t[2], 3);
        assert_eq!(ids(&s), vec![4, 3, 1, 2], "pinned tabs cannot leave the pinned zone");
        s.move_tab(t[1], 0);
        assert_eq!(ids(&s), vec![4, 3, 2, 1], "unpinned tabs cannot enter it");
        let popup = s.open(NewTab { opener: Some(t[3]), ..Default::default() }, true);
        assert_eq!(s.index_of(popup), Some(2), "a pinned tab's popup goes after the pinned zone");
        s.set_pinned(t[2], false);
        assert_eq!(ids(&s), vec![4, 3, popup.0, 2, 1]);
        s.check_invariants().unwrap();
    }

    #[test]
    fn groups_stay_contiguous() {
        let (mut s, t) = strip_of(5);
        let g = s.new_group(t[1], "work", None).unwrap();
        assert!(s.add_to_group(t[3], g));
        assert_eq!(ids(&s), vec![1, 2, 4, 3, 5]);
        assert!(s.add_to_group(t[0], g));
        assert_eq!(ids(&s), vec![1, 2, 4, 3, 5], "already adjacent");
        s.check_invariants().unwrap();
        assert!(s.ungroup_tab(t[1]));
        assert_eq!(ids(&s), vec![1, 4, 2, 3, 5]);
        assert_eq!(s.get(t[1]).unwrap().group, None);
        s.check_invariants().unwrap();
        s.ungroup(g);
        assert!(s.groups().is_empty());
        s.check_invariants().unwrap();
    }

    #[test]
    fn moving_joins_and_leaves_groups() {
        let (mut s, t) = strip_of(4);
        let g = s.new_group(t[0], "", Some(GroupColor::Blue)).unwrap();
        s.add_to_group(t[1], g);
        s.move_tab(t[3], 1);
        assert_eq!(s.get(t[3]).unwrap().group, Some(g), "dropped inside the group");
        s.move_tab(t[3], 3);
        assert_eq!(s.get(t[3]).unwrap().group, None, "moved away from it");
        let solo = s.new_group(t[2], "solo", None).unwrap();
        s.move_tab(t[2], 3);
        assert_eq!(s.get(t[2]).unwrap().group, Some(solo), "a one-tab group moves with its tab");
        s.check_invariants().unwrap();
    }

    #[test]
    fn popups_join_their_opener_group() {
        let (mut s, t) = strip_of(2);
        let g = s.new_group(t[0], "g", None).unwrap();
        let p = s.open(NewTab { opener: Some(t[0]), ..Default::default() }, true);
        assert_eq!(s.get(p).unwrap().group, Some(g));
        let other = s.open(NewTab { index: Some(1), ..Default::default() }, false);
        assert_eq!(s.get(other).unwrap().group, Some(g), "inserted inside the group");
        s.check_invariants().unwrap();
    }

    #[test]
    fn collapsing_moves_activation_out() {
        let (mut s, t) = strip_of(4);
        let g = s.new_group(t[1], "g", None).unwrap();
        s.add_to_group(t[2], g);
        s.activate(t[1]);
        assert!(s.set_collapsed(g, true));
        assert_eq!(s.active(), Some(t[3]));
        assert_eq!(s.neighbour(true), Some(t[0]), "skips the collapsed group");
        assert_eq!(s.neighbour(false), Some(t[0]));
        s.activate(t[2]);
        assert!(!s.group(g).unwrap().collapsed, "activating expands");
        let mut only = TabStrip::new();
        let a = open(&mut only, true);
        let g = only.new_group(a, "", None).unwrap();
        assert!(!only.set_collapsed(g, true), "nothing else to show");
        only.check_invariants().unwrap();
    }

    #[test]
    fn closing_the_last_member_removes_the_group() {
        let (mut s, t) = strip_of(2);
        let g = s.new_group(t[1], "x", None).unwrap();
        let closed = s.close(t[1]).unwrap();
        assert_eq!(closed.group.map(|g| g.name), Some("x".to_string()));
        assert!(s.group(g).is_none());
        s.check_invariants().unwrap();
    }

    #[test]
    fn invariants_hold_under_random_operations() {
        // Deterministic pseudo-random operations (xorshift).
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n.max(1)
        };
        let mut s = TabStrip::new();
        for step in 0..5000 {
            let tabs: Vec<TabId> = s.tabs().iter().map(|t| t.id).collect();
            let pick = tabs.get(next(tabs.len() as u64) as usize).copied();
            let groups: Vec<GroupId> = s.groups().iter().map(|g| g.id).collect();
            let group = groups.get(next(groups.len() as u64) as usize).copied();
            let op = next(11);
            match (op, pick) {
                (0, _) | (_, None) => {
                    let opener = if next(2) == 0 { pick } else { None };
                    let index = if next(4) == 0 { Some(next(20) as usize) } else { None };
                    let pinned = next(8) == 0;
                    s.open(NewTab { opener, index, pinned, group, ..Default::default() }, next(2) == 0);
                }
                (1, Some(t)) => {
                    s.close(t);
                }
                (2, Some(t)) => {
                    s.move_tab(t, next(20) as usize);
                }
                (3, Some(t)) => {
                    s.set_pinned(t, next(2) == 0);
                }
                (4, Some(t)) => {
                    s.new_group(t, "g", None);
                }
                (5, Some(t)) => {
                    if let Some(g) = group {
                        s.add_to_group(t, g);
                    }
                }
                (6, Some(t)) => {
                    s.ungroup_tab(t);
                }
                (7, _) => {
                    if let Some(g) = group {
                        s.set_collapsed(g, next(2) == 0);
                    }
                }
                (8, Some(t)) => {
                    s.activate(t);
                }
                (9, _) => {
                    if let Some(g) = group {
                        s.ungroup(g);
                    }
                }
                _ => {
                    s.neighbour(next(2) == 0);
                }
            }
            if let Err(e) = s.check_invariants() {
                panic!("step {step} (op {op}): {e}: {:?}", s.tabs().iter().map(|t| (t.id.0, t.pinned, t.group.map(|g| g.0))).collect::<Vec<_>>());
            }
        }
    }
}
