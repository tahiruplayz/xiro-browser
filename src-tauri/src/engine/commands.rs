//! What the UI asks for: every `Command` and `Query`, and keyboard shortcuts.
//! Only XIRO's own UI can send these; web pages have no channel to the app.

use std::{path::PathBuf, rc::Rc};

use serde_json::{json, Value};
use std::result::Result;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{Interface, HSTRING, PCWSTR};
use xiro_core::{
    bookmarks_html,
    internal::InternalPage,
    permissions::{host_of, origin_of},
    profiles::{DEFAULT_ID, COLORS},
    protocol::{ClearWhat, Command, Disposition, Query, TimeRange},
    session::ClosedEntry,
    settings::Settings,
    shortcuts::Shortcut,
    store::{BookmarkNode, Suggestion, SuggestionKind, BOOKMARKS_BAR, OTHER_BOOKMARKS},
    tabs::{TabId, TabStatus},
    time::date_label,
};

use super::{
    dispatcher, host::HostWindow, native, now_ms, view::apply_profile, Engine, OpenTab, WindowId, WindowSpec,
    WindowTabs,
};
use crate::{log_error, log_info};

/// Largest bookmarks file XIRO imports.
const MAX_IMPORT_BYTES: u64 = 20 * 1024 * 1024;
const SUGGESTIONS: usize = 8;

/// A hidden WebView made only to reach a profile's data. Dropping it closes
/// it, on a later turn so that this is safe inside its own callbacks.
struct TemporaryView {
    controller: Option<ICoreWebView2Controller>,
    host: Option<HostWindow>,
}

impl Drop for TemporaryView {
    fn drop(&mut self) {
        let (controller, host) = (self.controller.take(), self.host.take());
        dispatcher::defer(move || {
            if let Some(controller) = controller {
                // SAFETY: UI thread.
                let _ = unsafe { controller.Close() };
            }
            drop(host);
        });
    }
}

fn find_node(nodes: &[BookmarkNode], id: i64) -> Option<&BookmarkNode> {
    nodes.iter().find_map(|n| if n.id == id { Some(n) } else { find_node(&n.children, id) })
}

fn to_json<T: serde::Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn is_web(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

impl Engine {
    /// Runs a command of a window's UI (`from_popup` when the popup sent it).
    pub fn handle_command(self: &Rc<Self>, window: WindowId, from_popup: bool, command: Command) -> Result<Value, String> {
        use Command as C;
        let (profile, private) = self.profile_of_window(window).ok_or("no such window")?;
        let data = self.stores.get(&profile);
        match command {
            // ------------------------------------------------------------ tabs
            C::NewTab { url: Some(input), background } => self.open_input_in(window, &input, background),
            C::NewTab { url: None, background } => {
                self.open_tab(OpenTab { window: Some(window), background, ..Default::default() });
                if !background {
                    self.focus_address_bar(window, false);
                }
            }
            C::CloseTab { id } => self.close_tab(id),
            C::CloseOtherTabs { id } => self.close_other_tabs(id, false),
            C::CloseTabsToRight { id } => self.close_other_tabs(id, true),
            C::ActivateTab { id } => {
                self.activate_tab(id);
                // An open tab picked from the suggestions can be in another window.
                if let Some(other) = self.window_of(id).filter(|&other| other != window) {
                    self.focus_window(other);
                }
            }
            C::CycleTab { forward } => self.cycle_tab(window, forward),
            C::DuplicateTab { id } => self.duplicate_tab(id),
            C::ReopenClosed { index } => self.reopen_closed(window, index),
            C::MoveTab { id, index } => self.move_tab(id, index),
            C::PinTab { id, pinned } => self.pin_tab(id, pinned),
            C::MuteTab { id, muted } => self.set_muted(id, muted),
            C::MoveTabToNewWindow { id } => self.move_tab_to_new_window(id),
            C::GroupTab { id, group } => return to_json(self.group_tab(id, group)),
            C::UngroupTab { id } => self.ungroup_tab(id),
            C::UpdateGroup { group, name, color, collapsed } => {
                self.update_group(window, group, name, color, collapsed)
            }
            C::Ungroup { group } => self.ungroup(window, group),
            C::CloseGroup { group } => self.close_group(window, group),

            // ------------------------------------------------------ navigation
            C::Navigate { id, input } => {
                self.hide_overlay(window, true);
                self.navigate(id, &input)?;
            }
            C::Open { url, disposition } => self.open(window, &url, disposition)?,
            C::GoBack { id } => self.go_back(id),
            C::GoForward { id } => self.go_forward(id),
            C::Reload { id, ignore_cache } => self.reload(id, ignore_cache),
            C::Stop { id } => self.stop(id),
            C::GoHome => self.go_home(window),

            // ------------------------------------------------------------ page
            C::ZoomIn { id } => self.zoom_step(id, 1),
            C::ZoomOut { id } => self.zoom_step(id, -1),
            C::ZoomReset { id } => self.set_zoom(id, 1.0),
            C::Find { id, text, match_case } => self.find(id, &text, match_case),
            C::FindNext { id, forward } => self.find_next(id, forward),
            C::FindClose { id } => {
                self.find_close(id);
                self.focus_window_content(window);
            }
            C::Print { id } => self.print(id)?,
            C::DevTools { id } => self.open_dev_tools(id)?,
            C::FocusContent => self.focus_window_content(window),
            C::ToggleFullscreen => self.toggle_fullscreen(window),

            // --------------------------------------------------------- windows
            C::NewWindow { private } => {
                self.new_window(WindowSpec { profile, private, ..Default::default() });
            }
            C::CloseWindow => self.close_window(window),
            C::Minimize => self.minimize(window),
            C::ToggleMaximize => self.toggle_maximize(window),

            // ------------------------------------------------------- bookmarks
            C::BookmarkPage { id } => return self.bookmark_page(id),
            C::SaveBookmark { id, title, url, parent } => {
                let url = match url {
                    Some(input) if !input.trim().is_empty() => Some(self.resolve_in(window, &input)?),
                    _ => None,
                };
                data.store.update_bookmark(id, title.trim(), url.as_deref()).map_err(text)?;
                let current = data.store.bookmark(id).map_err(text)?.and_then(|n| n.parent);
                if current != Some(parent) {
                    data.store.move_bookmark(id, parent, None).map_err(text)?;
                }
                self.bump(|v| v.bookmarks += 1);
            }
            C::AddBookmark { parent, title, url } => {
                let url = self.resolve_in(window, &url)?;
                let title = if title.trim().is_empty() { url.clone() } else { title.trim().to_string() };
                let id = data.store.add_bookmark(parent, None, &title, &url, now_ms()).map_err(text)?;
                self.bump(|v| v.bookmarks += 1);
                return Ok(json!(id));
            }
            C::AddFolder { parent, title } => {
                let title = if title.trim().is_empty() { "New folder" } else { title.trim() };
                let id = data.store.add_folder(parent, None, title, now_ms()).map_err(text)?;
                self.bump(|v| v.bookmarks += 1);
                return Ok(json!(id));
            }
            C::MoveBookmark { id, parent, index } => {
                data.store.move_bookmark(id, parent, index).map_err(text)?;
                self.bump(|v| v.bookmarks += 1);
            }
            C::DeleteBookmark { id } => {
                data.store.delete_bookmark(id).map_err(text)?;
                self.bump(|v| v.bookmarks += 1);
            }
            C::OpenBookmarkFolder { id, new_window } => self.open_bookmark_folder(window, id, new_window)?,
            C::BookmarkAllTabs => self.bookmark_all_tabs(window)?,
            C::ImportBookmarks => self.later(window, Engine::import_bookmarks),
            C::ExportBookmarks => self.later(window, Engine::export_bookmarks),

            // --------------------------------------------------------- history
            C::DeleteVisits { ids } => {
                data.store.delete_visits(&ids).map_err(text)?;
                self.bump(|v| v.history += 1);
            }
            C::DeleteHistoryUrl { url } => {
                data.store.delete_url(&url).map_err(text)?;
                self.bump(|v| v.history += 1);
            }
            C::ClearData { what, range } => self.clear_data(window, &profile, what, range)?,

            // ------------------------------------------------------- downloads
            C::Download { id, action } => self.download_action(window, id, action)?,
            C::ClearDownloads => self.clear_downloads(window, 0),
            C::OpenDownloadsFolder => self.open_downloads_folder(window)?,

            // ----------------------------------------------------- permissions
            C::AnswerPermission { request, allow, remember } => {
                self.answer_permission(window, request, allow, remember && !private)
            }
            C::SetPermission { origin, kind, allow } => {
                let origin = origin_of(&origin).ok_or("not a website")?;
                data.store.set_permission(&origin, kind, allow, now_ms()).map_err(text)?;
                self.bump(|v| v.permissions += 1);
            }
            C::ClearSiteData { id } => self.clear_site_data(window, id)?,
            C::ProceedInsecure { id } => {
                let url = match self.state.borrow().tab(id).map(|t| t.status.clone()) {
                    Some(TabStatus::Insecure { url }) => url,
                    _ => return Err("this page was not blocked".into()),
                };
                if let Some(host) = host_of(&url) {
                    self.state.borrow_mut().insecure_allowed.insert(host);
                }
                self.load(id, &url, false)?;
            }

            // ---------------------------------------------------------- import
            C::RunImport { family, profile: source, bookmarks, history, cookies } => {
                let data = self.stores.get(&profile);
                let categories = xiro_core::import::Categories { bookmarks, history };
                let mut report =
                    super::import_host::run(&data.store, family, &source, categories, now_ms())?;
                if cookies {
                    // Decrypted here, written straight into WebView2's own jar: the
                    // values never go through the UI and are never logged.
                    match super::import_host::cookies_for(family, &source) {
                        Ok((list, app_bound)) => {
                            let views = self.live_views(&profile);
                            let (written, refused) = super::import_host::apply_cookies(&views, &list);
                            report.cookies_stored = written;
                            report.cookies_app_bound = app_bound;
                            if written > 0 {
                                report.lines.push(format!(
                                    "{written} cookie(s) written into XIRO's own cookie store. Sites that still hold a valid session may open already signed in — check each one, XIRO does not claim any did."
                                ));
                            }
                            if refused > 0 {
                                report.lines.push(format!(
                                    "{refused} cookie(s) were refused by the page engine and were not stored."
                                ));
                            }
                            if views.is_empty() && !list.is_empty() {
                                report.lines.push(
                                    "No page engine is running for this profile yet, so the cookies were not written. Open a normal tab and run the import again.".to_string()
                                );
                            }
                        }
                        Err(e) => report
                            .lines
                            .push(format!("Cookies could not be read, so none were written ({e}).")),
                    }
                }
                self.bump(|v| {
                    v.bookmarks += 1;
                    v.history += 1;
                    v.settings += 1;
                });
                return to_json(report);
            }

            // -------------------------------------------------------- settings
            C::UpdateSettings { patch } => self.update_settings(&profile, &patch)?,
            C::ChooseDownloadFolder => self.later(window, Engine::choose_download_folder),

            // -------------------------------------------------------- profiles
            C::CreateProfile { name, color } => {
                let id = self.stores.change_registry(|r| r.create(&name, &color))?;
                self.bump(|v| v.profiles += 1);
                self.start_profile(&id, Vec::new());
                return Ok(json!(id));
            }
            C::UpdateProfile { id, name, color } => {
                self.stores.change_registry(|r| r.update(&id, &name, &color))?;
                self.bump(|v| v.profiles += 1);
            }
            C::DeleteProfile { id } => self.delete_profile(&id)?,
            C::OpenProfile { id } => self.open_profile(&id)?,

            // --------------------------------------------------- popups, menus
            C::ShowOverlay { anchor, content, focus, align } => {
                self.show_overlay(window, anchor, content, focus, align)
            }
            C::HideOverlay => self.hide_overlay(window, from_popup),
            C::OverlaySize { width, height } => {
                if from_popup {
                    self.overlay_size(window, width, height);
                }
            }
            C::ToChrome { event } => self.ui_event(window, json!({ "type": "fromPopup", "event": event })),

            // ---------------------------------------------------------- chrome
            C::SetChromeHeight { height } => {
                if !from_popup {
                    self.set_chrome_height(window, height);
                }
            }
            C::WindowDrag { mode } => self.start_window_drag(window, mode),
            C::SetChromeInset { width } => {
                if !from_popup {
                    self.set_chrome_width(window, width);
                }
            }
        }
        Ok(Value::Null)
    }

    pub fn handle_query(self: &Rc<Self>, window: WindowId, query: Query) -> Result<Value, String> {
        use Query as Q;
        let (profile, private) = self.profile_of_window(window).ok_or("no such window")?;
        let data = self.stores.get(&profile);
        match query {
            Q::State => {
                self.ui_ready(window);
                to_json(self.snapshot_of(window))
            }
            Q::Settings => {
                let settings = data.settings.borrow().clone();
                let downloads = native::downloads_folder().map(|p| p.to_string_lossy().into_owned());
                Ok(json!({ "settings": to_json(settings)?, "defaultDownloadDir": downloads }))
            }
            Q::History { search, before, limit } => {
                to_json(data.store.history(&search, before, limit.min(500)).map_err(text)?)
            }
            Q::Bookmarks => to_json(data.store.bookmarks().map_err(text)?),
            Q::Downloads => Ok(self.download_list(window)),
            Q::Suggest { input } => to_json(self.suggestions(window, &input)?),
            Q::TopSites { limit } => {
                let sites = data.store.top_sites(limit.min(24)).map_err(text)?;
                let list: Vec<Value> = sites
                    .into_iter()
                    .map(|s| {
                        let icon = host_of(&s.url).and_then(|h| data.store.favicon(&h).ok().flatten());
                        json!({ "url": s.url, "title": s.title, "favicon": icon })
                    })
                    .collect();
                Ok(Value::Array(list))
            }
            Q::Profiles => {
                let registry = self.stores.registry();
                Ok(json!({
                    "profiles": to_json(&registry.profiles)?,
                    "current": profile,
                    "defaultId": DEFAULT_ID,
                    "colors": COLORS,
                }))
            }
            Q::Permissions => {
                let defaults = data.settings.borrow().permission_defaults.clone();
                Ok(json!({
                    "sites": to_json(data.store.permissions().map_err(text)?)?,
                    "defaults": to_json(defaults)?,
                }))
            }
            Q::ClosedTabs => {
                let list: Vec<Value> = if private {
                    Vec::new()
                } else {
                    self.closed_list(&profile)
                        .entries()
                        .enumerate()
                        .map(|(index, entry)| match entry {
                            ClosedEntry::Tab { tab, .. } => {
                                json!({ "index": index, "title": tab.title, "url": tab.url, "favicon": tab.favicon })
                            }
                            ClosedEntry::Window { window } => {
                                json!({ "index": index, "tabs": window.tabs.len() })
                            }
                        })
                        .collect()
                };
                Ok(Value::Array(list))
            }
            Q::SiteInfo { id } => self.site_info(window, id),
            Q::About => Ok(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "engine": to_json(self.status())?,
                "dataDir": self.config.data_dir.to_string_lossy(),
            })),
            Q::OverlayContent => Ok(self.overlay_content(window)),
            Q::SystemStats => to_json(super::sysinfo::read()),
            Q::ImportSources => Ok(json!({ "installs": to_json(super::import_host::detect())? })),
            Q::ImportPreview { profile } => Ok(json!({ "preview": to_json(super::import_host::preview(&profile)?)? })),
        }
    }

    // ------------------------------------------------------------ shortcuts

    pub fn run_shortcut(self: &Rc<Self>, window: WindowId, shortcut: Shortcut) {
        use Shortcut as S;
        let Some((profile, private)) = self.profile_of_window(window) else { return };
        let active = self.active_tab(window);
        let tab_at = |index: usize| {
            self.state.borrow().windows.get(&window).and_then(|w| w.strip.tabs().get(index)).map(|t| t.id)
        };
        match (shortcut, active) {
            (S::NewTab, _) => {
                self.open_tab(OpenTab { window: Some(window), ..Default::default() });
                self.focus_address_bar(window, false);
            }
            (S::ReopenClosedTab, _) => self.reopen_closed(window, 0),
            (S::CloseTab, Some(id)) => self.close_tab(id),
            (S::CloseWindow, _) => self.close_window(window),
            (S::NewWindow, _) => {
                self.new_window(WindowSpec { profile, ..Default::default() });
            }
            (S::NewPrivateWindow, _) => {
                self.new_window(WindowSpec { profile, private: true, ..Default::default() });
            }
            (S::NextTab, _) => self.cycle_tab(window, true),
            (S::PreviousTab, _) => self.cycle_tab(window, false),
            (S::SelectTab(n), _) => {
                if let Some(id) = tab_at(usize::from(n)) {
                    self.activate_tab(id);
                }
            }
            (S::SelectLastTab, _) => {
                let count = self.state.borrow().windows.get(&window).map_or(0, |w| w.strip.len());
                if let Some(id) = count.checked_sub(1).and_then(tab_at) {
                    self.activate_tab(id);
                }
            }
            (S::FocusAddress, _) => self.focus_address_bar(window, false),
            (S::FocusSearch, _) => self.focus_address_bar(window, true),
            (S::Back, Some(id)) => self.go_back(id),
            (S::Forward, Some(id)) => self.go_forward(id),
            (S::Home, _) => self.go_home(window),
            (S::Reload, Some(id)) => self.reload(id, false),
            (S::HardReload, Some(id)) => self.reload(id, true),
            (S::Stop, Some(id)) => self.stop(id),
            (S::BookmarkPage, Some(id)) => self.ui_event(window, json!({ "type": "bookmarkPage", "tab": id })),
            (S::BookmarkAllTabs, _) => {
                if let Err(e) = self.bookmark_all_tabs(window) {
                    self.toast(window, e);
                }
            }
            (S::ToggleBookmarksBar, _) => {
                let show = !self.stores.get(&profile).settings.borrow().show_bookmarks_bar;
                if let Err(e) = self.update_settings(&profile, &json!({ "showBookmarksBar": show })) {
                    self.toast(window, e);
                }
            }
            (S::ShowBookmarks, _) => self.open_page(window, InternalPage::Bookmarks),
            (S::ShowHistory, _) => self.open_page(window, InternalPage::History),
            (S::ShowDownloads, _) => self.open_page(window, InternalPage::Downloads),
            (S::ShowSettings, _) => self.open_page(window, InternalPage::Settings(None)),
            (S::ClearBrowsingData, _) => {
                self.open_page(window, InternalPage::Settings(Some("privacy".into())));
            }
            (S::Find, Some(id)) => self.open_find(window, id),
            (S::FindNext | S::FindPrevious, Some(id)) => {
                let open = self.state.borrow().windows.get(&window).is_some_and(|w| w.find.is_some());
                if open {
                    self.find_next(id, shortcut == S::FindNext);
                } else {
                    self.open_find(window, id);
                }
            }
            (S::ZoomIn, Some(id)) => self.zoom_step(id, 1),
            (S::ZoomOut, Some(id)) => self.zoom_step(id, -1),
            (S::ZoomReset, Some(id)) => self.set_zoom(id, 1.0),
            (S::Fullscreen, _) => self.toggle_fullscreen(window),
            (S::DevTools, Some(id)) => {
                if let Err(e) = self.open_dev_tools(id) {
                    self.toast(window, e);
                }
            }
            (S::Print, Some(id)) => {
                if let Err(e) = self.print(id) {
                    self.toast(window, e);
                }
            }
            (S::ToggleMute, Some(id)) => {
                let muted = self.state.borrow().tab(id).is_some_and(|t| t.muted);
                self.set_muted(id, !muted);
            }
            (_, None) => {}
        }
        // Private windows keep no list of closed tabs.
        let _ = private;
    }

    /// Opens a XIRO page, reusing an empty new tab or an open copy of it.
    fn open_page(self: &Rc<Self>, window: WindowId, page: InternalPage) {
        let url = page.url();
        let (existing, current) = {
            let s = self.state.borrow();
            let Some(w) = s.windows.get(&window) else { return };
            let same_page = |u: &str| match (InternalPage::parse(u), &page) {
                (Some(InternalPage::Settings(_)), InternalPage::Settings(_)) => true,
                (Some(other), page) => &other == page,
                (None, _) => false,
            };
            let existing = w.strip.tabs().iter().find(|t| same_page(&t.url)).map(|t| t.id);
            let current = w
                .strip
                .active()
                .and_then(|a| w.strip.get(a))
                .filter(|t| InternalPage::parse(&t.url) == Some(InternalPage::NewTab))
                .map(|t| t.id);
            (existing, current)
        };
        if let Some(id) = existing {
            self.activate_tab(id);
            if let Err(e) = self.load(id, &url, false) {
                log_error!("cannot show {url}: {e}");
            }
        } else if let Some(id) = current {
            if let Err(e) = self.load(id, &url, false) {
                log_error!("cannot show {url}: {e}");
            }
        } else {
            self.open_tab(OpenTab { url: Some(url), window: Some(window), ..Default::default() });
        }
        self.focus_chrome(window);
    }

    fn open_find(self: &Rc<Self>, window: WindowId, id: TabId) {
        if self.internal_page_of(id).is_some() {
            return;
        }
        self.focus_chrome(window);
        self.ui_event(window, json!({ "type": "find", "tab": id }));
    }

    fn close_other_tabs(self: &Rc<Self>, id: TabId, only_right: bool) {
        let Some(window) = self.window_of(id) else { return };
        let others: Vec<TabId> = {
            let s = self.state.borrow();
            let Some(w) = s.windows.get(&window) else { return };
            let at = w.strip.index_of(id).unwrap_or(0);
            w.strip
                .tabs()
                .iter()
                .enumerate()
                .filter(|(i, t)| t.id != id && !t.pinned && (!only_right || *i > at))
                .map(|(_, t)| t.id)
                .collect()
        };
        if others.contains(&self.active_tab(window).unwrap_or(id)) {
            self.activate_tab(id);
        }
        self.close_tabs(others);
    }

    fn open(self: &Rc<Self>, window: WindowId, input: &str, disposition: Disposition) -> Result<(), String> {
        let url = self.resolve_in(window, input)?;
        let (profile, _) = self.profile_of_window(window).ok_or("no such window")?;
        self.hide_overlay(window, true);
        match disposition {
            Disposition::Current => match self.active_tab(window) {
                Some(id) => self.load(id, &url, false)?,
                None => {
                    self.open_tab(OpenTab { url: Some(url), window: Some(window), ..Default::default() });
                }
            },
            Disposition::NewTab | Disposition::BackgroundTab => {
                self.open_tab(OpenTab {
                    url: Some(url),
                    window: Some(window),
                    background: disposition == Disposition::BackgroundTab,
                    ..Default::default()
                });
            }
            Disposition::NewWindow | Disposition::PrivateWindow => {
                self.new_window(WindowSpec {
                    profile,
                    private: disposition == Disposition::PrivateWindow,
                    tabs: WindowTabs::Urls(vec![url]),
                    ..Default::default()
                });
            }
        }
        Ok(())
    }

    // ----------------------------------------------------------------- page

    pub fn print(&self, id: TabId) -> Result<(), String> {
        let webview = self.webview_of(id).ok_or("this page cannot be printed")?;
        let webview: ICoreWebView2_16 = webview.cast().map_err(|_| "printing needs a newer WebView2 Runtime")?;
        // SAFETY: UI thread.
        unsafe { webview.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER) }.map_err(text)
    }

    pub fn open_dev_tools(&self, id: TabId) -> Result<(), String> {
        let webview = self.webview_of(id).ok_or("developer tools need a web page")?;
        // SAFETY: UI thread.
        unsafe { webview.OpenDevToolsWindow() }.map_err(text)
    }

    // ------------------------------------------------------------ bookmarks

    fn bookmark_page(self: &Rc<Self>, id: TabId) -> Result<Value, String> {
        let (profile, _) = self.profile_of_tab(id).ok_or("no such tab")?;
        let (url, title) = self.state.borrow().tab(id).map(|t| (t.url.clone(), t.title.clone())).ok_or("no such tab")?;
        if InternalPage::parse(&url).is_some() || !is_web(&url) {
            return Err("Only web pages can be bookmarked".into());
        }
        let data = self.stores.get(&profile);
        let (bookmark, created) = match data.store.bookmark_for(&url).map_err(text)? {
            Some(existing) => (existing, false),
            None => {
                let title = if title.is_empty() { url.as_str() } else { title.as_str() };
                let added = data.store.add_bookmark(BOOKMARKS_BAR, None, title, &url, now_ms()).map_err(text)?;
                (added, true)
            }
        };
        if created {
            self.bump(|v| v.bookmarks += 1);
        }
        let node = data.store.bookmark(bookmark).map_err(text)?;
        Ok(json!({ "bookmark": to_json(node)?, "created": created }))
    }

    fn open_bookmark_folder(self: &Rc<Self>, window: WindowId, id: i64, new_window: bool) -> Result<(), String> {
        let (profile, private) = self.profile_of_window(window).ok_or("no such window")?;
        let tree = self.stores.get(&profile).store.bookmarks().map_err(text)?;
        let folder = find_node(&tree, id).ok_or("no such folder")?;
        let urls: Vec<String> = folder.children.iter().filter_map(|n| n.url.clone()).take(50).collect();
        if urls.is_empty() {
            return Err("The folder has no bookmarks".into());
        }
        if new_window {
            self.new_window(WindowSpec { profile, private, tabs: WindowTabs::Urls(urls), ..Default::default() });
        } else {
            for (i, url) in urls.iter().enumerate() {
                self.open_input_in(window, url, i > 0);
            }
        }
        Ok(())
    }

    fn bookmark_all_tabs(self: &Rc<Self>, window: WindowId) -> Result<(), String> {
        let (profile, tabs) = {
            let s = self.state.borrow();
            let w = s.windows.get(&window).ok_or("no such window")?;
            let tabs: Vec<(String, String)> = w
                .strip
                .tabs()
                .iter()
                .filter(|t| is_web(&t.url))
                .map(|t| (t.title.clone(), t.url.clone()))
                .collect();
            (w.profile.clone(), tabs)
        };
        if tabs.is_empty() {
            return Err("There are no web pages to bookmark".into());
        }
        let data = self.stores.get(&profile);
        let now = now_ms();
        let name = format!("Tabs from {}", date_label(now));
        let folder = data.store.add_folder(OTHER_BOOKMARKS, None, &name, now).map_err(text)?;
        for (title, url) in &tabs {
            let title = if title.is_empty() { url } else { title };
            data.store.add_bookmark(folder, None, title, url, now).map_err(text)?;
        }
        self.bump(|v| v.bookmarks += 1);
        self.toast(window, format!("Saved {} tab(s) to \u{201c}{name}\u{201d}", tabs.len()));
        Ok(())
    }

    /// Runs a task that opens a native dialog, which pumps messages and so
    /// must not run inside a WebView2 or IPC callback.
    fn later(self: &Rc<Self>, window: WindowId, task: fn(&Rc<Engine>, WindowId)) {
        let weak = Rc::downgrade(self);
        dispatcher::defer(move || {
            if let Some(engine) = weak.upgrade() {
                task(&engine, window);
            }
        });
    }

    fn import_bookmarks(self: &Rc<Self>, window: WindowId) {
        let Some(path) = native::pick_bookmark_file(self.hwnd_of(window)) else { return };
        let Some((profile, _)) = self.profile_of_window(window) else { return };
        let result = read_import(&path).and_then(|html| {
            bookmarks_html::import(&self.stores.get(&profile).store, &html, now_ms()).map_err(text)
        });
        match result {
            Ok(0) => self.toast(window, "No bookmarks were found in that file"),
            Ok(n) => {
                self.bump(|v| v.bookmarks += 1);
                self.toast(window, format!("Imported {n} bookmark(s)"));
            }
            Err(e) => self.toast(window, format!("Import failed: {e}")),
        }
    }

    fn export_bookmarks(self: &Rc<Self>, window: WindowId) {
        let name = format!("xiro-bookmarks-{}.html", date_label(now_ms()));
        let Some(path) = native::pick_save_file(self.hwnd_of(window), &name, None) else { return };
        let Some((profile, _)) = self.profile_of_window(window) else { return };
        let result = self
            .stores
            .get(&profile)
            .store
            .bookmarks()
            .map_err(text)
            .and_then(|tree| std::fs::write(&path, bookmarks_html::export(&tree)).map_err(text));
        match result {
            Ok(()) => self.toast(window, "Bookmarks exported"),
            Err(e) => self.toast(window, format!("Export failed: {e}")),
        }
    }

    // ------------------------------------------------------------- settings

    pub(super) fn update_settings(self: &Rc<Self>, profile: &str, patch: &Value) -> Result<(), String> {
        let data = self.stores.get(profile);
        let mut next: Settings = data.settings.borrow().clone();
        next.apply_patch(patch)?;
        data.store.save_settings(&next).map_err(text)?;
        data.settings.replace(next.clone());
        self.reapply_settings(profile);
        self.bump(|v| v.settings += 1);
        Ok(())
    }

    fn choose_download_folder(self: &Rc<Self>, window: WindowId) {
        let Some(dir) = native::pick_folder(self.hwnd_of(window)) else { return };
        let Some((profile, _)) = self.profile_of_window(window) else { return };
        let patch = json!({ "downloadDir": dir.to_string_lossy() });
        if let Err(e) = self.update_settings(&profile, &patch) {
            self.toast(window, e);
        }
    }

    // ------------------------------------------------------------ site data

    fn site_info(&self, window: WindowId, id: TabId) -> Result<Value, String> {
        let (profile, private) = self.profile_of_window(window).ok_or("no such window")?;
        let (url, status, untrusted) = self
            .state
            .borrow()
            .tab(id)
            .map(|t| (t.url.clone(), t.status.clone(), t.untrusted))
            .ok_or("no such tab")?;
        let data = self.stores.get(&profile);
        let origin = origin_of(&url);
        let permissions: Vec<Value> = match &origin {
            Some(origin) => data
                .store
                .permissions()
                .map_err(text)?
                .into_iter()
                .filter(|p| &p.origin == origin)
                .map(|p| json!({ "kind": p.kind, "allow": p.allow }))
                .collect(),
            None => Vec::new(),
        };
        let failed = matches!(status, TabStatus::Error { .. });
        let secure = url.starts_with("https://") && matches!(status, TabStatus::Ok) && !untrusted;
        Ok(json!({
            "url": url,
            "origin": origin,
            "host": host_of(&url),
            "secure": secure,
            "failed": failed,
            "untrusted": untrusted,
            "private": private,
            "permissions": permissions,
        }))
    }

    fn clear_site_data(self: &Rc<Self>, window: WindowId, id: TabId) -> Result<(), String> {
        let url = self.state.borrow().tab(id).map(|t| t.url.clone()).ok_or("no such tab")?;
        let origin = origin_of(&url).ok_or("this page has no site data")?;
        let webview = self.webview_of(id).ok_or("open the site first")?;
        let params = HSTRING::from(json!({ "origin": origin, "storageTypes": "all" }).to_string());
        let weak = Rc::downgrade(self);
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, _| {
            if let Some(engine) = weak.upgrade() {
                match result {
                    Ok(()) => engine.toast(window, "Cookies and site data cleared"),
                    Err(e) => engine.toast(window, format!("Could not clear site data: {e}")),
                }
            }
            Ok(())
        }));
        // SAFETY: UI thread; the strings outlive the call.
        unsafe { webview.CallDevToolsProtocolMethod(&HSTRING::from("Storage.clearDataForOrigin"), &params, &done) }
            .map_err(text)?;
        delete_cookies(&webview, &url);
        let (profile, _) = self.profile_of_tab(id).ok_or("no such tab")?;
        let data = self.stores.get(&profile);
        for kind in xiro_core::permissions::PermissionKind::ALL {
            data.store.set_permission(&origin, kind, None, now_ms()).map_err(text)?;
        }
        if let Some(host) = host_of(&url) {
            data.store.set_zoom(&host, 1.0).map_err(text)?;
        }
        self.bump(|v| v.permissions += 1);
        Ok(())
    }

    fn clear_data(
        self: &Rc<Self>,
        window: WindowId,
        profile: &str,
        what: ClearWhat,
        range: TimeRange,
    ) -> Result<(), String> {
        let now = now_ms();
        let since = range.since(now);
        let data = self.stores.get(profile);
        if what.history {
            data.store.clear_history(since).map_err(text)?;
            if range == TimeRange::All {
                data.store.clear_favicons().map_err(text)?;
            }
            self.save_closed_list(profile, &Default::default());
            self.bump(|v| v.history += 1);
        }
        if what.downloads {
            data.store.clear_downloads(since).map_err(text)?;
            self.state.borrow_mut().downloads.retain(|d| {
                d.is_active() || d.private || d.profile != profile || d.record.started < since
            });
            self.bump(|v| v.downloads += 1);
        }
        if what.permissions {
            data.store.clear_permissions(since).map_err(text)?;
            self.bump(|v| v.permissions += 1);
        }

        let mut kinds = 0;
        if what.history {
            kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_BROWSING_HISTORY.0;
        }
        if what.downloads {
            kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_DOWNLOAD_HISTORY.0;
        }
        if what.cookies {
            kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE.0 | COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES.0;
        }
        if what.cache {
            kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0 | COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE.0;
        }
        if what.passwords {
            kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE.0;
        }
        if what.autofill {
            kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_GENERAL_AUTOFILL.0;
        }
        if kinds == 0 {
            self.toast(window, "Browsing data cleared");
            return Ok(());
        }
        let kinds = COREWEBVIEW2_BROWSING_DATA_KINDS(kinds);
        let weak = Rc::downgrade(self);
        self.with_web_profile(window, profile, move |web_profile, temporary| {
            let done = ClearBrowsingDataCompletedHandler::create(Box::new(move |result| {
                if let Some(engine) = weak.upgrade() {
                    match result {
                        Ok(()) => engine.toast(window, "Browsing data cleared"),
                        Err(e) => engine.toast(window, format!("Could not clear browsing data: {e}")),
                    }
                }
                // A temporary WebView must stay open until the data is gone.
                drop(temporary);
                Ok(())
            }));
            let web_profile: ICoreWebView2Profile2 = web_profile.cast()?;
            // SAFETY: UI thread.
            unsafe {
                if since == 0 {
                    web_profile.ClearBrowsingData(kinds, &done)
                } else {
                    let seconds = |ms: i64| ms as f64 / 1000.0;
                    // WebView2 keeps whole seconds here. Rounding the end up by one
                    // second is what makes "the last hour" remove a cookie the page
                    // set a moment ago, instead of only older ones.
                    let until = seconds(now.saturating_add(1_000));
                    web_profile.ClearBrowsingDataInTimeRange(kinds, seconds(since), until, &done)
                }
            }
        })
    }

    /// Runs `task` with the WebView2 profile of a XIRO profile, creating a
    /// temporary hidden WebView if none of its tabs has one. That WebView is
    /// closed when `task` drops it, so asynchronous work has to keep it.
    fn with_web_profile(
        self: &Rc<Self>,
        window: WindowId,
        profile: &str,
        task: impl FnOnce(ICoreWebView2Profile, Option<TemporaryView>) -> windows::core::Result<()> + 'static,
    ) -> Result<(), String> {
        let live = {
            let s = self.state.borrow();
            s.views
                .iter()
                .filter(|(id, _)| !s.tab(**id).is_some_and(|t| t.private))
                .filter(|(_, v)| s.windows.get(&v.window).is_some_and(|w| w.profile == profile && !w.private))
                .find_map(|(_, v)| v.webview.clone())
        };
        if let Some(web_profile) = live.and_then(|w| w.cast::<ICoreWebView2_13>().ok()) {
            // SAFETY: UI thread.
            let web_profile = unsafe { web_profile.Profile() }.map_err(text)?;
            return task(web_profile, None).map_err(text);
        }

        let env = self.environment().ok_or("the browser engine is not ready")?;
        let parent = self.hwnd_of(window).ok_or("no window")?;
        // Never shown.
        let host = HostWindow::create_tab(parent, false).map_err(text)?;
        let hwnd = host.hwnd();
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |result: windows::core::Result<()>, controller: Option<ICoreWebView2Controller>| {
                let run = || -> windows::core::Result<()> {
                    // Closes the WebView on failure too.
                    let view = TemporaryView { controller, host: Some(host) };
                    result?;
                    let Some(controller) = &view.controller else { return Ok(()) };
                    // SAFETY: UI thread, controller just created.
                    let web_profile = unsafe { controller.CoreWebView2()?.cast::<ICoreWebView2_13>()?.Profile()? };
                    task(web_profile, Some(view))
                };
                if let Err(e) = run() {
                    log_error!("temporary WebView failed: {e}");
                }
                Ok(())
            },
        ));
        // SAFETY: UI thread; `hwnd` stays alive until the handler runs.
        unsafe {
            let env10: ICoreWebView2Environment10 = env.cast().map_err(text)?;
            let options = env10.CreateCoreWebView2ControllerOptions().map_err(text)?;
            apply_profile(&options, profile, false).map_err(text)?;
            env10.CreateCoreWebView2ControllerWithOptions(hwnd, &options, &handler).map_err(text)
        }
    }

    // ------------------------------------------------------------- profiles

    fn open_profile(self: &Rc<Self>, id: &str) -> Result<(), String> {
        if self.stores.registry().get(id).is_none() {
            return Err("no such profile".into());
        }
        let existing = self.state.borrow().windows.values().find(|w| w.profile == id && !w.private).map(|w| w.id);
        match existing {
            Some(window) => self.focus_window(window),
            None => self.start_profile(id, Vec::new()),
        }
        Ok(())
    }

    fn delete_profile(self: &Rc<Self>, id: &str) -> Result<(), String> {
        if id == DEFAULT_ID {
            return Err("The first profile cannot be deleted".into());
        }
        if self.stores.registry().get(id).is_none() {
            return Err("no such profile".into());
        }
        // Keep XIRO open when its last windows belong to this profile.
        if self.state.borrow().windows.values().all(|w| w.profile == id) {
            self.start_profile(DEFAULT_ID, Vec::new());
        }
        let windows: Vec<WindowId> =
            self.state.borrow().windows.values().filter(|w| w.profile == id).map(|w| w.id).collect();
        let host_window = self.state.borrow().windows.values().find(|w| w.profile != id && w.hwnd.is_some()).map(|w| w.id);
        for window in windows {
            self.close_window(window);
        }
        // Delete the WebView2 profile (cookies, cache, passwords, ...).
        if let Some(window) = host_window {
            // Deleting needs no time, so the temporary WebView can go at once.
            let delete = |web_profile: ICoreWebView2Profile, _temporary: Option<TemporaryView>| {
                let web_profile: ICoreWebView2Profile8 = web_profile.cast()?;
                // SAFETY: UI thread.
                unsafe { web_profile.Delete() }
            };
            if let Err(e) = self.with_web_profile(window, id, delete) {
                log_error!("cannot delete the web data of a profile: {e}");
            }
        }
        self.state.borrow_mut().downloads.retain(|d| d.profile != id);
        self.stores.forget(id);
        self.stores.change_registry(|r| r.delete(id))?;
        log_info!("a profile was deleted");
        self.bump(|v| v.profiles += 1);
        Ok(())
    }

    // ---------------------------------------------------------- suggestions

    fn suggestions(&self, window: WindowId, input: &str) -> Result<Vec<Suggestion>, String> {
        let input = input.trim();
        if input.is_empty() {
            return Ok(Vec::new());
        }
        let (profile, _) = self.profile_of_window(window).ok_or("no such window")?;
        let data = self.stores.get(&profile);
        let engine = data.settings.borrow().engine();
        let mut out = Vec::new();
        match xiro_core::address::resolve(input, &engine) {
            Ok(xiro_core::address::Target::Search(url)) => out.push(Suggestion {
                kind: SuggestionKind::Search,
                title: input.to_string(),
                url: url.to_string(),
                score: f64::MAX,
                tab: None,
            }),
            Ok(target) => out.push(Suggestion {
                kind: SuggestionKind::Address,
                title: input.to_string(),
                url: target.as_str(),
                score: f64::MAX,
                tab: None,
            }),
            Err(_) => {}
        }
        let needle = input.to_lowercase();
        {
            let s = self.state.borrow();
            let active = s.windows.get(&window).and_then(|w| w.strip.active());
            let tabs = s
                .windows
                .values()
                .filter(|w| w.profile == profile)
                .flat_map(|w| w.strip.tabs())
                .filter(|t| Some(t.id) != active && !t.private && InternalPage::parse(&t.url).is_none())
                .filter(|t| t.title.to_lowercase().contains(&needle) || t.url.to_lowercase().contains(&needle))
                .take(3);
            for tab in tabs {
                out.push(Suggestion {
                    kind: SuggestionKind::Tab,
                    title: tab.title.clone(),
                    url: tab.url.clone(),
                    score: 0.0,
                    tab: Some(tab.id),
                });
            }
        }
        for found in data.store.suggest(input, now_ms(), SUGGESTIONS).map_err(text)? {
            if out.len() >= SUGGESTIONS {
                break;
            }
            if !out.iter().any(|s| s.url == found.url) {
                out.push(found);
            }
        }
        Ok(out)
    }
}

fn read_import(path: &PathBuf) -> Result<String, String> {
    let size = std::fs::metadata(path).map_err(text)?.len();
    if size > MAX_IMPORT_BYTES {
        return Err("the file is too large".into());
    }
    let bytes = std::fs::read(path).map_err(text)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Deletes every cookie WebView2 would send to `url`.
fn delete_cookies(webview: &ICoreWebView2, url: &str) {
    let Ok(manager) = webview.cast::<ICoreWebView2_2>().and_then(|w| {
        // SAFETY: UI thread.
        unsafe { w.CookieManager() }
    }) else {
        return;
    };
    let owner = manager.clone();
    let done = GetCookiesCompletedHandler::create(Box::new(move |result, cookies: Option<ICoreWebView2CookieList>| {
        result?;
        let Some(cookies) = cookies else { return Ok(()) };
        let mut count = 0u32;
        // SAFETY: UI thread.
        unsafe {
            cookies.Count(&mut count)?;
            for i in 0..count {
                let cookie = cookies.GetValueAtIndex(i)?;
                owner.DeleteCookie(&cookie)?;
            }
        }
        Ok(())
    }));
    let url = HSTRING::from(url);
    // SAFETY: UI thread; `url` outlives the call.
    if let Err(e) = unsafe { manager.GetCookies(PCWSTR(url.as_ptr()), &done) } {
        log_error!("cannot read cookies: {e}");
    }
}
