//! Tab operations: opening, closing, moving, groups, navigation and zoom.

use std::rc::Rc;

use std::result::Result;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{Interface, HSTRING};
use xiro_core::{
    internal::InternalPage,
    permissions::host_of,
    session::{ClosedEntry, ClosedList, SavedGroup, SavedTab},
    tabs::{GroupColor, GroupId, NewTab, TabId, TabStatus},
};

use super::{host, now_ms, Engine, Showing, WindowId, WindowSpec, WindowTabs, NEW_TAB};
use crate::log_error;

/// Chrome's zoom steps.
pub const ZOOM_LEVELS: [f64; 17] =
    [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];

const PAUSE_MEDIA: &str = "document.querySelectorAll('video,audio').forEach(m => m.pause())";

#[derive(Debug, Default, Clone)]
pub struct OpenTab {
    /// Resolved address; `None` opens the new tab page.
    pub url: Option<String>,
    /// An isolated InPrivate tab (all tabs of private windows are private).
    pub private: bool,
    pub background: bool,
    /// `None` uses the primary window.
    pub window: Option<WindowId>,
    pub opener: Option<TabId>,
    pub index: Option<usize>,
    pub pinned: bool,
    pub group: Option<GroupId>,
    pub title: String,
    pub favicon: Option<String>,
    /// Not loaded until activated.
    pub asleep: bool,
    /// Close the tab if its first load turns into a download.
    pub close_if_download: bool,
    /// The address was typed by the user.
    pub typed: bool,
}

impl Engine {
    pub fn open_tab(self: &Rc<Self>, open: OpenTab) -> TabId {
        let window = open.window.or_else(|| self.primary_window());
        let url = open.url.unwrap_or_else(|| NEW_TAB.to_string());
        let page = InternalPage::parse(&url);
        let id = self.state.borrow_mut().new_tab_id();
        let Some(window) = window else {
            log_error!("no window to open a tab in");
            return id;
        };
        {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return id };
            let spec = NewTab {
                url,
                title: page.as_ref().map_or(open.title, |p| p.title().to_string()),
                favicon: open.favicon,
                private: w.private || open.private,
                pinned: open.pinned,
                opener: open.opener,
                index: open.index,
                group: open.group,
            };
            w.strip.open_with_id(id, spec, !open.background);
            if let Some(tab) = w.strip.get_mut(id) {
                tab.asleep = open.asleep && page.is_none();
            }
            if open.close_if_download {
                s.close_if_download.insert(id);
            }
            if open.typed {
                s.typed.insert(id);
            }
            s.session_dirty = true;
        }
        if !open.background {
            self.hide_overlay(window, true);
            // Lay out before creating, so the page starts at its final size.
            self.show_active(window);
        }
        if !open.asleep && page.is_none() {
            self.ensure_view(id, None);
        }
        if !open.background {
            self.show_active(window);
        }
        self.publish();
        id
    }

    /// Closes a tab and releases its WebView. Closing the last tab closes the
    /// window (or, in tests, opens a new tab).
    pub fn close_tab(self: &Rc<Self>, id: TabId) {
        let Some(window) = self.window_of(id) else { return };
        self.remember_closed_tab(window, id);
        self.cancel_prompts_for(id);
        let (closed, now_empty, view) = {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return };
            let Some(closed) = w.strip.close(id) else { return };
            let now_empty = w.strip.is_empty() && !s.shutting_down;
            s.extras.remove(&id);
            s.typed.remove(&id);
            s.close_if_download.remove(&id);
            // A download needs its WebView until it ends.
            let downloading = s.downloads.iter().any(|d| d.tab == id && d.is_active());
            let view = if downloading {
                s.detached.insert(id);
                None
            } else {
                s.views.remove(&id)
            };
            s.session_dirty = true;
            (closed, now_empty, view)
        };
        if self.state.borrow().detached.contains(&id) {
            self.hide_view(id);
        }
        if now_empty {
            drop(view);
            if self.config.close_window_with_last_tab {
                self.close_window(window);
            } else {
                self.open_tab(OpenTab { window: Some(window), ..Default::default() });
            }
            return;
        }
        // Show the next tab before destroying this one, so the UI WebView
        // underneath is never exposed. Focus comes last: destroying a focused
        // window moves the focus elsewhere.
        if closed.activated.is_some() {
            self.hide_overlay(window, true);
            if let Some(next) = closed.activated {
                self.wake(next);
            }
            self.show_active(window);
        }
        drop(view);
        if closed.activated.is_some() {
            self.focus_window_content(window);
        }
        self.publish();
    }

    pub fn close_tabs(self: &Rc<Self>, ids: Vec<TabId>) {
        for id in ids {
            self.close_tab(id);
        }
    }

    pub fn activate_tab(self: &Rc<Self>, id: TabId) -> bool {
        let Some(window) = self.window_of(id) else { return false };
        {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return false };
            w.strip.activate(id);
            s.session_dirty = true;
        }
        self.hide_overlay(window, true);
        self.wake(id);
        self.show_active(window);
        self.focus_window_content(window);
        self.publish();
        true
    }

    /// Loads a tab that has no WebView yet (restored or discarded).
    pub(super) fn wake(self: &Rc<Self>, id: TabId) {
        let needs_view = {
            let s = self.state.borrow();
            !s.views.contains_key(&id) && s.tab(id).is_some_and(|t| InternalPage::parse(&t.url).is_none())
        };
        if needs_view {
            self.ensure_view(id, None);
        }
    }

    pub fn cycle_tab(self: &Rc<Self>, window: WindowId, forward: bool) {
        let next = self.state.borrow().windows.get(&window).and_then(|w| w.strip.neighbour(forward));
        if let Some(id) = next {
            self.activate_tab(id);
        }
    }

    pub fn duplicate_tab(self: &Rc<Self>, id: TabId) {
        let Some(window) = self.window_of(id) else { return };
        let spec = {
            let s = self.state.borrow();
            let Some(w) = s.windows.get(&window) else { return };
            let Some(tab) = w.strip.get(id) else { return };
            OpenTab {
                url: Some(tab.url.clone()),
                private: tab.private,
                window: Some(window),
                index: w.strip.index_of(id).map(|i| i + 1),
                pinned: tab.pinned,
                group: tab.group,
                title: tab.title.clone(),
                favicon: tab.favicon.clone(),
                ..Default::default()
            }
        };
        self.open_tab(spec);
    }

    pub fn move_tab(self: &Rc<Self>, id: TabId, index: usize) {
        self.strip_change(id, |strip| {
            strip.move_tab(id, index);
        });
    }

    pub fn pin_tab(self: &Rc<Self>, id: TabId, pinned: bool) {
        self.strip_change(id, |strip| {
            strip.set_pinned(id, pinned);
        });
    }

    fn strip_change(self: &Rc<Self>, id: TabId, change: impl FnOnce(&mut xiro_core::tabs::TabStrip)) {
        let Some(window) = self.window_of(id) else { return };
        {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return };
            change(&mut w.strip);
            s.session_dirty = true;
        }
        self.publish();
    }

    pub fn set_muted(self: &Rc<Self>, id: TabId, muted: bool) {
        self.update_tab(id, |t| t.muted = muted);
        if let Some(webview) = self.webview_of(id).and_then(|w| w.cast::<ICoreWebView2_8>().ok()) {
            // SAFETY: UI thread.
            if let Err(e) = unsafe { webview.SetIsMuted(muted) } {
                log_error!("cannot mute: {e}");
            }
        }
    }

    pub fn move_tab_to_new_window(self: &Rc<Self>, id: TabId) {
        let Some(window) = self.window_of(id) else { return };
        let (profile, private, alone) = {
            let s = self.state.borrow();
            let Some(w) = s.windows.get(&window) else { return };
            (w.profile.clone(), w.private, w.strip.len() < 2)
        };
        if alone {
            return;
        }
        self.new_window(WindowSpec { profile, private, tabs: WindowTabs::Adopt(id), ..Default::default() });
    }

    // --------------------------------------------------------------- groups

    /// Adds a tab to `group`, or to a new group.
    pub fn group_tab(self: &Rc<Self>, id: TabId, group: Option<GroupId>) -> Option<GroupId> {
        let mut result = None;
        self.strip_change(id, |strip| {
            result = match group {
                Some(g) => strip.add_to_group(id, g).then_some(g),
                None => strip.new_group(id, "", None),
            };
        });
        result
    }

    pub fn ungroup_tab(self: &Rc<Self>, id: TabId) {
        self.strip_change(id, |strip| {
            strip.ungroup_tab(id);
        });
    }

    pub fn update_group(
        self: &Rc<Self>,
        window: WindowId,
        group: GroupId,
        name: Option<String>,
        color: Option<GroupColor>,
        collapsed: Option<bool>,
    ) {
        {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return };
            if let Some(name) = name {
                w.strip.rename_group(group, name.chars().take(60).collect());
            }
            if let Some(color) = color {
                w.strip.set_group_color(group, color);
            }
            if let Some(collapsed) = collapsed {
                w.strip.set_collapsed(group, collapsed);
            }
            s.session_dirty = true;
        }
        self.show_active(window);
        self.publish();
    }

    pub fn ungroup(self: &Rc<Self>, window: WindowId, group: GroupId) {
        if let Some(w) = self.state.borrow_mut().windows.get_mut(&window) {
            w.strip.ungroup(group);
        }
        self.publish();
    }

    pub fn close_group(self: &Rc<Self>, window: WindowId, group: GroupId) {
        let members = match self.state.borrow().windows.get(&window) {
            Some(w) => w.strip.group_members(group),
            None => return,
        };
        self.close_tabs(members);
    }

    // ------------------------------------------------------- recently closed

    pub(super) fn closed_list(&self, profile: &str) -> ClosedList {
        let data = self.stores.get(profile);
        let text = data.store.meta("closed").ok().flatten().unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub(super) fn save_closed_list(self: &Rc<Self>, profile: &str, list: &ClosedList) {
        let data = self.stores.get(profile);
        match serde_json::to_string(list) {
            Ok(text) => {
                if let Err(e) = data.store.set_meta("closed", &text) {
                    log_error!("cannot save closed tabs: {e}");
                }
            }
            Err(e) => log_error!("cannot save closed tabs: {e}"),
        }
        self.bump(|v| v.closed += 1);
    }

    fn remember_closed_tab(self: &Rc<Self>, window: WindowId, id: TabId) {
        let entry = {
            let s = self.state.borrow();
            let Some(w) = s.windows.get(&window) else { return };
            if w.private {
                return;
            }
            let (Some(tab), Some(index)) = (w.strip.get(id), w.strip.index_of(id)) else { return };
            if tab.private {
                return;
            }
            let group = tab.group.and_then(|g| w.strip.group(g)).map(|g| SavedGroup {
                id: g.id.0,
                name: g.name.clone(),
                color: g.color,
                collapsed: false,
            });
            let saved = SavedTab {
                url: tab.url.clone(),
                title: tab.title.clone(),
                pinned: tab.pinned,
                group: tab.group.map(|g| g.0),
                favicon: tab.favicon.clone(),
            };
            (w.profile.clone(), ClosedEntry::Tab { tab: saved, index, group })
        };
        let mut list = self.closed_list(&entry.0);
        list.push(entry.1);
        self.save_closed_list(&entry.0, &list);
    }

    /// Reopens the `index`-th most recently closed tab or window.
    pub fn reopen_closed(self: &Rc<Self>, window: WindowId, index: usize) {
        let Some((profile, private)) = self.profile_of_window(window) else { return };
        if private {
            return;
        }
        let mut list = self.closed_list(&profile);
        let Some(entry) = list.take(index) else { return };
        self.save_closed_list(&profile, &list);
        match entry {
            ClosedEntry::Tab { tab, index, group } => {
                let group = group.and_then(|saved| {
                    let mut s = self.state.borrow_mut();
                    let strip = &mut s.windows.get_mut(&window)?.strip;
                    let existing = strip
                        .groups()
                        .iter()
                        .find(|g| g.name == saved.name && g.color == saved.color)
                        .map(|g| g.id);
                    Some(existing.unwrap_or_else(|| strip.restore_group(saved.name, saved.color, false)))
                });
                self.open_tab(OpenTab {
                    url: Some(tab.url),
                    window: Some(window),
                    index: Some(index),
                    pinned: tab.pinned,
                    group,
                    title: tab.title,
                    favicon: tab.favicon,
                    ..Default::default()
                });
            }
            ClosedEntry::Window { window: saved } => {
                self.new_window(WindowSpec {
                    profile,
                    bounds: saved.bounds,
                    maximized: saved.maximized,
                    tabs: WindowTabs::Restore(saved),
                    ..Default::default()
                });
            }
        }
    }

    // ----------------------------------------------------------- navigation

    /// Loads address-bar input (URL or search) in a tab.
    pub fn navigate(self: &Rc<Self>, id: TabId, input: &str) -> Result<(), String> {
        let window = self.window_of(id).ok_or("no such tab")?;
        let url = self.resolve_in(window, input)?;
        self.load(id, &url, true)
    }

    /// Loads a resolved address in a tab.
    pub fn load(self: &Rc<Self>, id: TabId, url: &str, typed: bool) -> Result<(), String> {
        let window = self.window_of(id).ok_or("no such tab")?;
        self.cancel_prompts_for(id);
        match InternalPage::parse(url) {
            Some(page) => self.show_internal(id, &page),
            None => self.show_web(id, url, typed)?,
        }
        self.show_active(window);
        let active = self.state.borrow().windows.get(&window).and_then(|w| w.strip.active()) == Some(id);
        if active {
            self.focus_window_content(window);
        }
        self.publish();
        Ok(())
    }

    fn show_internal(self: &Rc<Self>, id: TabId, page: &InternalPage) {
        let url = page.url();
        let has_content = self.state.borrow().views.get(&id).is_some_and(|v| v.committed);
        let (position, drop_view) = {
            let mut s = self.state.borrow_mut();
            // Closing a WebView would cancel its downloads.
            let downloading = s.downloads.iter().any(|d| d.tab == id && d.is_active());
            let extra = s.extras.entry(id).or_default();
            match extra.showing {
                Showing::Web if has_content => (Showing::After, false),
                Showing::Web => {
                    extra.before = None;
                    extra.after = None;
                    (Showing::Web, !downloading)
                }
                other => (other, false),
            }
        };
        if drop_view {
            let view = self.state.borrow_mut().views.remove(&id);
            drop(view);
            if let Some(tab) = self.state.borrow_mut().tab_mut(id) {
                tab.url = url.clone();
            }
        }
        self.show_internal_position(id, url, position);
    }

    /// Shows an internal page at a place in the tab's history, hiding (and
    /// keeping) the web page.
    fn show_internal_position(self: &Rc<Self>, id: TabId, url: String, position: Showing) {
        let title = InternalPage::parse(&url).map_or(String::new(), |p| p.title().to_string());
        {
            let mut s = self.state.borrow_mut();
            let extra = s.extras.entry(id).or_default();
            match position {
                Showing::Before => extra.before = Some(url.clone()),
                Showing::After => extra.after = Some(url.clone()),
                Showing::Web => {}
            }
            extra.showing = position;
        }
        self.pause_media(id);
        self.update_tab(id, |t| {
            t.url = url;
            t.title = title;
            t.loading = false;
            t.status = TabStatus::Ok;
            t.favicon = None;
            t.asleep = false;
            t.zoom = 1.0;
        });
        self.update_history_buttons(id);
        if let Some(window) = self.window_of(id) {
            self.show_active(window);
        }
    }

    fn pause_media(&self, id: TabId) {
        if let Some(webview) = self.webview_of(id) {
            let done = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
            // SAFETY: UI thread.
            let _ = unsafe { webview.ExecuteScript(&HSTRING::from(PAUSE_MEDIA), &done) };
        }
    }

    fn show_web(self: &Rc<Self>, id: TabId, url: &str, typed: bool) -> Result<(), String> {
        let (has_view, webview) = {
            let mut s = self.state.borrow_mut();
            let current = s.tab(id).ok_or("no such tab")?.url.clone();
            let has_view = s.views.contains_key(&id);
            let committed = s.views.get(&id).is_some_and(|v| v.committed);
            let extra = s.extras.entry(id).or_default();
            if !committed && InternalPage::parse(&current).is_some() {
                extra.before = Some(current);
            }
            if extra.showing == Showing::After || !has_view {
                extra.after = None;
            }
            extra.showing = Showing::Web;
            let webview = s.views.get_mut(&id).map(|view| {
                view.typed = typed;
                view.upgraded_from = None;
                if view.webview.is_none() {
                    view.navigate_when_ready = Some(url.to_string());
                }
                view.webview.clone()
            });
            if typed && !has_view {
                s.typed.insert(id);
            }
            (has_view, webview.flatten())
        };
        // Addresses the user asked for may show right away.
        let target = url.to_string();
        self.update_tab(id, |t| {
            t.url = target;
            t.title = String::new();
            t.status = TabStatus::Ok;
            t.asleep = false;
        });
        if !has_view {
            self.ensure_view(id, None);
            return Ok(());
        }
        if let Some(webview) = webview {
            // SAFETY: UI thread; `url` outlives the call.
            unsafe { webview.Navigate(&HSTRING::from(url)) }.map_err(|e| e.to_string())?;
        }
        self.update_history_buttons(id);
        Ok(())
    }

    /// Back to the web page from an internal page.
    fn return_to_web(self: &Rc<Self>, id: TabId) {
        let Some(webview) = self.webview_of(id) else { return };
        if let Some(extra) = self.state.borrow_mut().extras.get_mut(&id) {
            extra.showing = Showing::Web;
        }
        let read = |f: &dyn Fn(*mut windows::core::PWSTR) -> windows::core::Result<()>| {
            let mut value = windows::core::PWSTR::null();
            f(&mut value).ok().map(|()| take_pwstr(value)).unwrap_or_default()
        };
        // SAFETY: UI thread.
        let url = read(&|p| unsafe { webview.Source(p) });
        let title = read(&|p| unsafe { webview.DocumentTitle(p) });
        self.update_tab(id, |t| {
            t.url = url.clone();
            t.title = title;
        });
        self.apply_site_data(id, &url);
        self.update_history_buttons(id);
        self.restore_document_status(id);
        if let Some(window) = self.window_of(id) {
            self.focus_window_content(window);
        }
    }

    fn history_state(&self, id: TabId) -> (Showing, Option<String>, Option<String>) {
        let s = self.state.borrow();
        match s.extras.get(&id) {
            Some(e) => (e.showing, e.before.clone(), e.after.clone()),
            None => (Showing::Web, None, None),
        }
    }

    pub fn go_back(self: &Rc<Self>, id: TabId) {
        let (showing, before, _) = self.history_state(id);
        match showing {
            Showing::Web => {
                let webview = self.webview_of(id);
                let can = webview.as_ref().is_some_and(|w| can_go(w, false));
                match webview {
                    // SAFETY: UI thread.
                    Some(w) if can => {
                        let _ = unsafe { w.GoBack() };
                    }
                    _ => {
                        if let Some(before) = before {
                            self.show_internal_position(id, before, Showing::Before);
                        }
                    }
                }
            }
            Showing::After => self.return_to_web(id),
            Showing::Before => {}
        }
    }

    pub fn go_forward(self: &Rc<Self>, id: TabId) {
        let (showing, _, after) = self.history_state(id);
        match showing {
            Showing::Web => {
                let webview = self.webview_of(id);
                let can = webview.as_ref().is_some_and(|w| can_go(w, true));
                match webview {
                    // SAFETY: UI thread.
                    Some(w) if can => {
                        let _ = unsafe { w.GoForward() };
                    }
                    _ => {
                        if let Some(after) = after {
                            self.show_internal_position(id, after, Showing::After);
                        }
                    }
                }
            }
            Showing::Before => self.return_to_web(id),
            Showing::After => {}
        }
    }

    pub(super) fn update_history_buttons(self: &Rc<Self>, id: TabId) {
        let webview = self.webview_of(id);
        let (showing, before, after) = self.history_state(id);
        let (back, forward) = match (&webview, showing) {
            (w, Showing::Web) => (
                w.as_ref().is_some_and(|w| can_go(w, false)) || before.is_some(),
                w.as_ref().is_some_and(|w| can_go(w, true)) || after.is_some(),
            ),
            (Some(_), Showing::Before) => (false, true),
            (Some(_), Showing::After) => (true, false),
            (None, _) => (false, false),
        };
        self.update_tab(id, |t| {
            t.can_go_back = back;
            t.can_go_forward = forward;
        });
    }

    pub fn reload(self: &Rc<Self>, id: TabId, ignore_cache: bool) {
        let (url, status, asleep) = {
            let s = self.state.borrow();
            let Some(t) = s.tab(id) else { return };
            (t.url.clone(), t.status.clone(), t.asleep)
        };
        if InternalPage::parse(&url).is_some() {
            self.bump(|v| {
                v.history += 1;
                v.bookmarks += 1;
                v.downloads += 1;
            });
            return;
        }
        if asleep || self.webview_of(id).is_none() {
            self.wake(id);
            return;
        }
        if let TabStatus::Insecure { url } = status {
            // Try the secure version again.
            let secure = xiro_core::policy::https_upgrade(&url).unwrap_or(url);
            let _ = self.load(id, &secure, false);
            return;
        }
        let Some(webview) = self.webview_of(id) else { return };
        // SAFETY: UI thread.
        let result = unsafe {
            if ignore_cache {
                let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
                webview.CallDevToolsProtocolMethod(
                    &HSTRING::from("Page.reload"),
                    &HSTRING::from(r#"{"ignoreCache":true}"#),
                    &done,
                )
            } else {
                webview.Reload()
            }
        };
        if let Err(e) = result {
            log_error!("reload failed: {e}");
        }
    }

    pub fn stop(self: &Rc<Self>, id: TabId) {
        if let Some(view) = self.state.borrow_mut().views.get_mut(&id) {
            view.stopped_navigation = Some(view.navigation_id);
        }
        if let Some(webview) = self.webview_of(id) {
            // SAFETY: UI thread.
            let _ = unsafe { webview.Stop() };
        }
        self.update_tab(id, |t| t.loading = false);
    }

    pub fn go_home(self: &Rc<Self>, window: WindowId) {
        let Some((profile, _)) = self.profile_of_window(window) else { return };
        let home = self.stores.get(&profile).settings.borrow().homepage.clone();
        let home = if home.is_empty() { NEW_TAB.to_string() } else { home };
        let active = self.state.borrow().windows.get(&window).and_then(|w| w.strip.active());
        if let Some(id) = active {
            if let Err(e) = self.load(id, &home, false) {
                self.toast(window, e);
            }
        }
    }

    // ----------------------------------------------------------------- zoom

    pub fn zoom_step(self: &Rc<Self>, id: TabId, direction: i32) {
        let current = self.state.borrow().tab(id).map_or(1.0, |t| t.zoom);
        let next = if direction > 0 {
            ZOOM_LEVELS.iter().copied().find(|&z| z > current + 0.001).unwrap_or(5.0)
        } else {
            ZOOM_LEVELS.iter().rev().copied().find(|&z| z < current - 0.001).unwrap_or(0.25)
        };
        self.set_zoom(id, next);
    }

    pub fn set_zoom(self: &Rc<Self>, id: TabId, factor: f64) {
        if self.internal_page_of(id).is_some() || !factor.is_finite() {
            return;
        }
        let factor = factor.clamp(0.25, 5.0);
        if let Some(controller) = self.controller_of(id) {
            // SAFETY: UI thread.
            if let Err(e) = unsafe { controller.SetZoomFactor(factor) } {
                log_error!("cannot zoom: {e}");
                return;
            }
        }
        self.remember_zoom(id, factor);
    }

    /// Records a zoom change (ours or the user's Ctrl+wheel).
    pub(super) fn remember_zoom(self: &Rc<Self>, id: TabId, factor: f64) {
        let changed = self.state.borrow().tab(id).is_some_and(|t| (t.zoom - factor).abs() > 0.001);
        self.update_tab(id, |t| t.zoom = factor);
        let url = self.state.borrow().tab(id).map(|t| t.url.clone()).unwrap_or_default();
        if let (Some((profile, private)), Some(host)) = (self.profile_of_tab(id), host_of(&url)) {
            if !private {
                if let Err(e) = self.stores.get(&profile).store.set_zoom(&host, factor) {
                    log_error!("cannot save zoom: {e}");
                }
            }
        }
        if changed {
            if let Some(window) = self.window_of(id) {
                self.ui_event(window, serde_json::json!({ "type": "zoom", "tab": id, "factor": factor }));
            }
        }
    }

    /// Applies the per-site zoom and cached icon after a page commits.
    pub(super) fn apply_site_data(self: &Rc<Self>, id: TabId, url: &str) {
        let Some((profile, _)) = self.profile_of_tab(id) else { return };
        let Some(host) = host_of(url) else {
            self.update_tab(id, |t| t.favicon = None);
            return;
        };
        let data = self.stores.get(&profile);
        let factor = data.store.zoom(&host).ok().flatten().unwrap_or(1.0);
        if let Some(controller) = self.controller_of(id) {
            let mut current = 1.0;
            // SAFETY: UI thread.
            unsafe {
                if controller.ZoomFactor(&mut current).is_ok() && (current - factor).abs() > 0.001 {
                    let _ = controller.SetZoomFactor(factor);
                }
            }
        }
        let icon = data.store.favicon(&host).ok().flatten();
        self.update_tab(id, |t| {
            t.zoom = factor;
            t.favicon = icon;
        });
    }

    pub(super) fn record_visit(self: &Rc<Self>, id: TabId) {
        let Some((profile, private)) = self.profile_of_tab(id) else { return };
        let typed = {
            let mut s = self.state.borrow_mut();
            let view_typed = s.views.get_mut(&id).is_some_and(|v| std::mem::take(&mut v.typed));
            s.typed.remove(&id) || view_typed
        };
        if private {
            return;
        }
        let (url, title) = match self.state.borrow().tab(id) {
            Some(t) if t.status == TabStatus::Ok => (t.url.clone(), t.title.clone()),
            _ => return,
        };
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return;
        }
        if let Err(e) = self.stores.get(&profile).store.record_visit(&url, &title, typed, now_ms()) {
            log_error!("cannot record history: {e}");
            return;
        }
        self.bump(|v| v.history += 1);
    }

    pub(super) fn record_title(&self, id: TabId) {
        let Some((profile, private)) = self.profile_of_tab(id) else { return };
        if private {
            return;
        }
        let found = self.state.borrow().tab(id).map(|t| (t.url.clone(), t.title.clone()));
        if let Some((url, title)) = found {
            if let Err(e) = self.stores.get(&profile).store.set_title(&url, &title) {
                log_error!("cannot save the page title: {e}");
            }
        }
    }

    /// Hides a view's host window without destroying it.
    pub(super) fn hide_view(&self, id: TabId) {
        let target = self.state.borrow().views.get(&id).map(|v| (v.host.hwnd(), v.controller.clone()));
        if let Some((hwnd, controller)) = target {
            if let Some(c) = controller {
                // SAFETY: UI thread.
                let _ = unsafe { c.SetIsVisible(false) };
            }
            host::show(hwnd, false);
        }
    }
}

pub(super) fn can_go(webview: &ICoreWebView2, forward: bool) -> bool {
    let mut value = Default::default();
    // SAFETY: UI thread.
    let result = unsafe {
        if forward {
            webview.CanGoForward(&mut value)
        } else {
            webview.CanGoBack(&mut value)
        }
    };
    result.is_ok() && value.as_bool()
}
