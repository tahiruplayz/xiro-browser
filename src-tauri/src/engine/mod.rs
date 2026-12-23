//! Native WebView2 tab engine.
//!
//! Every tab is its own `ICoreWebView2Controller` hosted in its own child window
//! of the Tauri main window. All controllers come from one
//! `ICoreWebView2Environment` (one user data folder), so tabs share cookies and
//! storage like tabs in any browser while keeping separate documents, history
//! and (with site isolation) renderer processes. Tabs are deliberately **not**
//! Tauri WebViews: web content gets no Tauri IPC and no injected scripts.
//!
//! Threading: WebView2 is single-threaded-apartment COM. Everything here runs on
//! the UI thread. Other threads go through `AppHandle::run_on_main_thread` and
//! [`current`]. No `RefCell` borrow is held across a WebView2 call, because
//! WebView2 may call back into us.

mod dispatcher;
mod environment;
mod events;
mod host;
pub mod process;

use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, time::Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
// The glob above exports its own one-parameter `Result`; keep the standard one.
use std::result::Result;
use windows::{
    core::{w, Interface, HSTRING},
    Win32::{
        Foundation::{HWND, RECT},
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::GetClientRect},
    },
};
use xiro_core::tabs::{NewTab, Tab, TabId, TabStatus, TabStrip};

use self::events::PendingPopup;
use crate::{log_error, log_info};

/// Oldest WebView2 Runtime the engine accepts (Dec 2023). Newer interfaces are
/// obtained with `cast()` and degrade gracefully.
pub const MIN_RUNTIME_VERSION: &str = "120.0.2210.55";
pub const BLANK: &str = "about:blank";
/// Height of the React chrome in CSS pixels until the UI reports its own.
const DEFAULT_CHROME_HEIGHT: f64 = 84.0;
const MAX_BROWSER_RECOVERIES_PER_MINUTE: usize = 3;

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Profile folder for web content (cookies, storage, cache).
    pub user_data_dir: PathBuf,
    /// Fixed Version runtime folder; `None` uses the installed Evergreen runtime.
    pub runtime_dir: Option<PathBuf>,
    pub additional_browser_args: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum EngineStatus {
    Starting,
    Ready {
        #[serde(rename = "runtimeVersion")]
        runtime_version: String,
    },
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub engine: EngineStatus,
    pub tabs: Vec<Tab>,
    pub active: Option<TabId>,
}

impl Snapshot {
    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }
}

#[derive(Debug, Default, Clone)]
pub struct OpenTab {
    /// Already-resolved URL; `None` opens a blank tab.
    pub url: Option<String>,
    pub private: bool,
    pub background: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    NewTab,
    CloseTab,
    NextTab,
    PreviousTab,
    FocusAddress,
}

struct View {
    host: host::HostWindow,
    controller: Option<ICoreWebView2Controller>,
    webview: Option<ICoreWebView2>,
    navigate_when_ready: Option<String>,
    popup: Option<PendingPopup>,
    /// Id of the latest allowed top-level navigation.
    navigation_id: u64,
    /// Navigation the user stopped. WebView2 reports it as a failed
    /// connection, which must not be shown as an error.
    stopped_navigation: Option<u64>,
}

impl Drop for View {
    fn drop(&mut self) {
        // Completes a half-created popup so its opener is not left hanging.
        self.popup.take();
        self.webview.take();
        if let Some(controller) = self.controller.take() {
            // SAFETY: called on the UI thread that created the controller.
            if let Err(e) = unsafe { controller.Close() } {
                log_error!("closing WebView failed: {e}");
            }
        }
        // `host` is dropped afterwards and destroys the child window.
    }
}

struct State {
    status: EngineStatus,
    env: Option<ICoreWebView2Environment>,
    strip: TabStrip,
    views: HashMap<TabId, View>,
    chrome_height: f64,
    window_visible: bool,
    /// Incremented when the environment is replaced after a browser crash.
    generation: u32,
    recoveries: Vec<Instant>,
    total_recoveries: u32,
    publish_pending: bool,
    shutting_down: bool,
}

pub struct Engine {
    app: AppHandle,
    parent: HWND,
    config: EngineConfig,
    state: RefCell<State>,
}

thread_local! {
    static ENGINE: RefCell<Option<Rc<Engine>>> = const { RefCell::new(None) };
}

/// The engine of this (UI) thread.
pub fn current() -> Option<Rc<Engine>> {
    ENGINE.with(|e| e.borrow().clone())
}

/// Closes every WebView. Safe to call more than once.
pub fn shutdown() {
    if let Some(engine) = current() {
        engine.shutdown();
    }
}

/// The chrome WebView fills the window and tab views are stacked on top of it.
/// wry creates its container without `WS_CLIPSIBLINGS`, which lets toolbar
/// repaints draw over the tabs.
pub fn clip_siblings(chrome: HWND) {
    host::clip_siblings(chrome);
}

/// Calls a DevTools Protocol method on a WebView (used by diagnostics/tests).
pub fn cdp(
    webview: &ICoreWebView2,
    method: &str,
    params: &str,
    done: impl FnOnce(Result<String, String>) + 'static,
) {
    let done = Rc::new(RefCell::new(Some(done)));
    let done_in_handler = done.clone();
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
        move |result: windows::core::Result<()>, json: String| {
            if let Some(done) = done_in_handler.borrow_mut().take() {
                done(result.map(|()| json).map_err(|e| e.to_string()));
            }
            Ok(())
        },
    ));
    // SAFETY: UI thread; strings outlive the call.
    let started = unsafe {
        webview.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params), &handler)
    };
    if let Err(e) = started {
        if let Some(done) = done.borrow_mut().take() {
            done(Err(e.to_string()));
        }
    }
}

impl Engine {
    /// Creates the engine and starts the (asynchronous) environment creation.
    pub fn start(app: AppHandle, parent: HWND, config: EngineConfig) -> Rc<Engine> {
        dispatcher::install();
        let engine = Rc::new(Engine {
            app,
            parent,
            config,
            state: RefCell::new(State {
                status: EngineStatus::Starting,
                env: None,
                strip: TabStrip::new(),
                views: HashMap::new(),
                chrome_height: DEFAULT_CHROME_HEIGHT,
                window_visible: true,
                generation: 0,
                recoveries: Vec::new(),
                total_recoveries: 0,
                publish_pending: false,
                shutting_down: false,
            }),
        });
        ENGINE.with(|e| *e.borrow_mut() = Some(engine.clone()));
        engine.create_environment();
        engine
    }

    // ---------------------------------------------------------------- tabs

    pub fn open_tab(self: &Rc<Self>, open: OpenTab) -> TabId {
        let url = open.url.unwrap_or_else(|| BLANK.to_string());
        let id = {
            let mut s = self.state.borrow_mut();
            let spec = NewTab { url: url.clone(), private: open.private, opener: None };
            s.strip.open(spec, !open.background)
        };
        self.create_view(id, Some(url), None);
        self.show_active();
        self.publish();
        id
    }

    /// Closes a tab and releases its WebView. Closing the last tab opens a
    /// blank one so the window always has content.
    pub fn close_tab(self: &Rc<Self>, id: TabId) {
        let (view, activated, now_empty) = {
            let mut s = self.state.borrow_mut();
            let Some(closed) = s.strip.close(id) else { return };
            let now_empty = s.strip.is_empty() && !s.shutting_down;
            (s.views.remove(&id), closed.activated, now_empty)
        };
        if now_empty {
            drop(view);
            self.open_tab(OpenTab::default());
            return;
        }
        // Show the next tab before destroying this one, so the chrome WebView
        // underneath is never exposed. Focus comes last: destroying a focused
        // window moves the focus elsewhere.
        if activated.is_some() {
            self.show_active();
        }
        drop(view);
        if activated.is_some() {
            self.focus_content();
        }
        self.publish();
    }

    pub fn activate_tab(self: &Rc<Self>, id: TabId) -> bool {
        if !self.state.borrow_mut().strip.activate(id) {
            return false;
        }
        self.show_active();
        self.focus_content();
        self.publish();
        true
    }

    pub fn cycle_tab(self: &Rc<Self>, forward: bool) {
        let next = self.state.borrow().strip.neighbour(forward);
        if let Some(id) = next {
            self.activate_tab(id);
        }
    }

    // ---------------------------------------------------------- navigation

    pub fn navigate(self: &Rc<Self>, id: TabId, url: &str) -> Result<(), String> {
        let webview = {
            let mut s = self.state.borrow_mut();
            let view = s.views.get_mut(&id).ok_or("no such tab")?;
            if view.webview.is_none() {
                view.navigate_when_ready = Some(url.to_string());
            }
            view.webview.clone()
        };
        // Navigations the user asked for may show their target right away.
        let target = url.to_string();
        self.update_tab(id, |t| t.url = target);
        if let Some(webview) = webview {
            // SAFETY: UI thread; `url` outlives the call.
            unsafe { webview.Navigate(&HSTRING::from(url)) }.map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn go_back(&self, id: TabId) {
        self.with_webview(id, |w| unsafe { w.GoBack() });
    }

    pub fn go_forward(&self, id: TabId) {
        self.with_webview(id, |w| unsafe { w.GoForward() });
    }

    /// Reloads the page; also restarts a crashed renderer.
    pub fn reload(&self, id: TabId) {
        self.with_webview(id, |w| unsafe { w.Reload() });
    }

    pub fn stop(self: &Rc<Self>, id: TabId) {
        let loading = self.state.borrow().strip.get(id).is_some_and(|t| t.loading);
        if loading {
            if let Some(view) = self.state.borrow_mut().views.get_mut(&id) {
                view.stopped_navigation = Some(view.navigation_id);
            }
        }
        self.with_webview(id, |w| unsafe { w.Stop() });
        self.update_tab(id, |t| t.loading = false);
    }

    fn with_webview(&self, id: TabId, f: impl FnOnce(&ICoreWebView2) -> windows::core::Result<()>) {
        if let Some(webview) = self.webview(id) {
            if let Err(e) = f(&webview) {
                log_error!("WebView call failed for tab {}: {e}", id.0);
            }
        }
    }

    pub fn webview(&self, id: TabId) -> Option<ICoreWebView2> {
        self.state.borrow().views.get(&id).and_then(|v| v.webview.clone())
    }

    fn controller(&self, id: TabId) -> Option<ICoreWebView2Controller> {
        self.state.borrow().views.get(&id).and_then(|v| v.controller.clone())
    }

    fn active_tab(&self) -> Option<Tab> {
        let s = self.state.borrow();
        s.strip.active().and_then(|id| s.strip.get(id)).cloned()
    }

    // ------------------------------------------------------- views / layout

    fn create_view(self: &Rc<Self>, id: TabId, navigate: Option<String>, popup: Option<PendingPopup>) {
        let host = match host::HostWindow::create(self.parent) {
            Ok(host) => host,
            Err(e) => {
                self.view_failed(id, &format!("could not create window: {e}"));
                return;
            }
        };
        let view = View {
            host,
            controller: None,
            webview: None,
            navigate_when_ready: navigate,
            popup,
            navigation_id: 0,
            stopped_navigation: None,
        };
        self.state.borrow_mut().views.insert(id, view);
        self.create_controller(id);
    }

    /// Starts controller creation. Before the environment exists this is a
    /// no-op; `on_environment` calls it again.
    fn create_controller(self: &Rc<Self>, id: TabId) {
        let (env, host, private, generation) = {
            let s = self.state.borrow();
            let Some(env) = s.env.clone() else { return };
            let Some(view) = s.views.get(&id) else { return };
            let private = s.strip.get(id).is_some_and(|t| t.private);
            (env, view.host.hwnd(), private, s.generation)
        };

        let weak = Rc::downgrade(self);
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |result, controller: Option<ICoreWebView2Controller>| {
                match weak.upgrade() {
                    Some(engine) => engine.on_controller(id, generation, result, controller),
                    None => {
                        if let Some(c) = controller {
                            let _ = unsafe { c.Close() };
                        }
                    }
                }
                Ok(())
            },
        ));

        // SAFETY: UI thread, `host` is a live window owned by the view.
        let started = unsafe {
            (|| -> windows::core::Result<()> {
                let env10: ICoreWebView2Environment10 = env.cast()?;
                let options = env10.CreateCoreWebView2ControllerOptions()?;
                if private {
                    // Separate in-memory profile: no cookies, cache or storage
                    // shared with normal tabs, nothing written to disk.
                    options.SetIsInPrivateModeEnabled(true)?;
                    options.SetProfileName(w!("xiro-private"))?;
                }
                env10.CreateCoreWebView2ControllerWithOptions(host, &options, &handler)
            })()
        };
        if let Err(e) = started {
            self.view_failed(id, &format!("could not create WebView: {e}"));
        }
    }

    fn on_controller(
        self: &Rc<Self>,
        id: TabId,
        generation: u32,
        result: windows::core::Result<()>,
        controller: Option<ICoreWebView2Controller>,
    ) {
        let stale = {
            let s = self.state.borrow();
            s.shutting_down || s.generation != generation || !s.views.contains_key(&id)
        };
        if stale {
            // The tab was closed while its WebView was being created.
            if let Some(c) = controller {
                let _ = unsafe { c.Close() };
            }
            return;
        }
        let controller = match (result, controller) {
            (Ok(()), Some(c)) => c,
            (result, _) => {
                self.view_failed(id, &format!("WebView creation failed: {result:?}"));
                return;
            }
        };

        let setup = || -> windows::core::Result<ICoreWebView2> {
            // SAFETY: UI thread, controller just created.
            let webview = unsafe { controller.CoreWebView2()? };
            events::configure(&webview)?;
            events::attach(self, id, generation, &controller, &webview)?;
            Ok(webview)
        };
        let webview = match setup() {
            Ok(webview) => webview,
            Err(e) => {
                let _ = unsafe { controller.Close() };
                self.view_failed(id, &format!("WebView setup failed: {e}"));
                return;
            }
        };

        let (navigate, popup) = {
            let mut s = self.state.borrow_mut();
            let Some(view) = s.views.get_mut(&id) else { return };
            view.controller = Some(controller.clone());
            view.webview = Some(webview.clone());
            (view.navigate_when_ready.take(), view.popup.take())
        };
        self.layout_tab(id);
        self.apply_visibility();

        if let Some(popup) = popup {
            // WebView2 performs the navigation and keeps `window.opener`.
            popup.complete(Some(&webview));
            if self.state.borrow().strip.active() == Some(id) {
                self.focus_content();
            }
        } else if let Some(url) = navigate.filter(|u| u != BLANK) {
            // SAFETY: UI thread.
            if let Err(e) = unsafe { webview.Navigate(&HSTRING::from(url.as_str())) } {
                self.view_failed(id, &format!("navigation failed: {e}"));
                return;
            }
            if self.state.borrow().strip.active() == Some(id) {
                self.focus_content();
            }
        }
        self.publish();
    }

    fn view_failed(self: &Rc<Self>, id: TabId, message: &str) {
        log_error!("tab {}: {message}", id.0);
        let popup = self.state.borrow_mut().views.get_mut(&id).and_then(|v| v.popup.take());
        drop(popup);
        let code = message.to_string();
        self.update_tab(id, |t| {
            t.loading = false;
            t.status = TabStatus::Error { code };
        });
    }

    /// Client area of the main window below the chrome, in physical pixels.
    fn content_rect(&self) -> RECT {
        let mut rc = RECT::default();
        // SAFETY: `parent` is the live Tauri window.
        let dpi = unsafe {
            let _ = GetClientRect(self.parent, &mut rc);
            GetDpiForWindow(self.parent)
        };
        let scale = if dpi == 0 { 1.0 } else { f64::from(dpi) / 96.0 };
        let top = (self.state.borrow().chrome_height * scale).round() as i32;
        RECT { left: 0, top: top.clamp(0, rc.bottom), right: rc.right, bottom: rc.bottom }
    }

    fn layout_tab(&self, id: TabId) {
        let rect = self.content_rect();
        let Some((hwnd, controller)) =
            self.state.borrow().views.get(&id).map(|v| (v.host.hwnd(), v.controller.clone()))
        else {
            return;
        };
        host::set_bounds(hwnd, rect);
        if let Some(controller) = controller {
            let inner = RECT { left: 0, top: 0, right: rect.right - rect.left, bottom: rect.bottom - rect.top };
            // SAFETY: UI thread.
            if let Err(e) = unsafe { controller.SetBounds(inner) } {
                log_error!("resize failed for tab {}: {e}", id.0);
            }
        }
    }

    /// Re-positions the visible tab. Hidden tabs are resized when shown.
    pub fn layout(&self) {
        let active = self.state.borrow().strip.active();
        if let Some(id) = active {
            self.layout_tab(id);
        }
    }

    pub fn set_chrome_height(&self, height: f64) {
        if !height.is_finite() {
            return;
        }
        self.state.borrow_mut().chrome_height = height.clamp(0.0, 400.0);
        self.layout();
    }

    fn show_active(&self) {
        self.layout();
        self.apply_visibility();
    }

    /// Only the active tab is visible. Hidden tabs keep their document, scroll
    /// position, timers and network connections; nothing is destroyed.
    fn apply_visibility(&self) {
        let views: Vec<(HWND, Option<ICoreWebView2Controller>, bool)> = {
            let s = self.state.borrow();
            let active = s.strip.active();
            s.views
                .iter()
                .map(|(id, v)| {
                    (v.host.hwnd(), v.controller.clone(), s.window_visible && Some(*id) == active)
                })
                .collect()
        };
        // Show the new tab before hiding the old one to avoid a flash.
        for (hwnd, controller, visible) in views.iter().filter(|v| v.2).chain(views.iter().filter(|v| !v.2)) {
            if let Some(c) = controller {
                // SAFETY: UI thread.
                if let Err(e) = unsafe { c.SetIsVisible(*visible) } {
                    log_error!("visibility change failed: {e}");
                }
            }
            host::show(*hwnd, *visible);
        }
    }

    /// Called when the window is minimised or restored.
    pub fn set_window_visible(&self, visible: bool) {
        let changed = {
            let mut s = self.state.borrow_mut();
            std::mem::replace(&mut s.window_visible, visible) != visible
        };
        if changed {
            self.apply_visibility();
        }
    }

    /// WebView2 needs this to place its own popups (dropdowns, autofill).
    pub fn parent_moved(&self) {
        let controllers: Vec<_> =
            self.state.borrow().views.values().filter_map(|v| v.controller.clone()).collect();
        for c in controllers {
            let _ = unsafe { c.NotifyParentWindowPositionChanged() };
        }
    }

    pub fn focus_content(&self) {
        let Some(tab) = self.active_tab() else { return };
        if tab.url == BLANK && tab.opener.is_none() {
            return; // keep focus in the address bar on a new tab
        }
        if let Some(c) = self.controller(tab.id) {
            let _ = unsafe { c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
        }
    }

    fn focus_address_bar(&self) {
        if let Some(window) = self.app.get_webview_window("main") {
            let _ = window.with_webview(|platform| {
                // SAFETY: `with_webview` runs on the UI thread.
                let _ = unsafe {
                    platform.controller().MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
                };
            });
        }
        let _ = self.app.emit("browser://focus-address", ());
    }

    fn run_shortcut(self: &Rc<Self>, shortcut: Shortcut) {
        let active = self.state.borrow().strip.active();
        match shortcut {
            Shortcut::NewTab => {
                self.open_tab(OpenTab::default());
                self.focus_address_bar();
            }
            Shortcut::CloseTab => {
                if let Some(id) = active {
                    self.close_tab(id);
                }
            }
            Shortcut::NextTab => self.cycle_tab(true),
            Shortcut::PreviousTab => self.cycle_tab(false),
            Shortcut::FocusAddress => self.focus_address_bar(),
        }
    }

    // ------------------------------------------------------------- state

    fn update_tab(self: &Rc<Self>, id: TabId, f: impl FnOnce(&mut Tab)) {
        {
            let mut s = self.state.borrow_mut();
            let Some(tab) = s.strip.get_mut(id) else { return };
            f(tab);
        }
        self.publish();
    }

    pub fn snapshot(&self) -> Snapshot {
        let s = self.state.borrow();
        Snapshot { engine: s.status.clone(), tabs: s.strip.tabs().to_vec(), active: s.strip.active() }
    }

    /// Sends the state to the chrome UI once per event-loop turn.
    fn publish(self: &Rc<Self>) {
        if std::mem::replace(&mut self.state.borrow_mut().publish_pending, true) {
            return;
        }
        let weak = Rc::downgrade(self);
        dispatcher::defer(move || {
            if let Some(engine) = weak.upgrade() {
                engine.state.borrow_mut().publish_pending = false;
                let snapshot = engine.snapshot();
                if let Err(e) = engine.app.emit_to("main", "browser://state", snapshot) {
                    log_error!("could not update the UI: {e}");
                }
            }
        });
    }

    fn shutdown(&self) {
        let (views, env) = {
            let mut s = self.state.borrow_mut();
            s.shutting_down = true;
            let views: Vec<View> = s.views.drain().map(|(_, v)| v).collect();
            (views, s.env.take())
        };
        if !views.is_empty() {
            log_info!("closing {} WebView(s)", views.len());
        }
        drop(views);
        drop(env);
    }

    // ------------------------------------------------- diagnostics (tests)

    /// Runs a DevTools Protocol method against one tab.
    pub fn call_cdp(
        &self,
        id: TabId,
        method: &str,
        params: &str,
        done: impl FnOnce(Result<String, String>) + 'static,
    ) {
        match self.webview(id) {
            Some(webview) => cdp(&webview, method, params, done),
            None => done(Err("tab has no WebView".into())),
        }
    }

    /// Position of a tab's host window in main-window client coordinates.
    pub fn host_rect(&self, id: TabId) -> Option<(i32, i32, i32, i32)> {
        let hwnd = self.state.borrow().views.get(&id).map(|v| v.host.hwnd())?;
        host::rect_in_parent(hwnd, self.parent)
    }

    pub fn environment(&self) -> Option<ICoreWebView2Environment> {
        self.state.borrow().env.clone()
    }

    pub fn browser_process_id(&self, id: TabId) -> Option<u32> {
        let webview = self.webview(id)?;
        let mut pid = 0u32;
        unsafe { webview.BrowserProcessId(&mut pid) }.ok()?;
        Some(pid)
    }

    pub fn recovery_count(&self) -> u32 {
        self.state.borrow().total_recoveries
    }

    pub fn host_window(&self, id: TabId) -> Option<isize> {
        self.state.borrow().views.get(&id).map(|v| v.host.hwnd().0 as isize)
    }

    pub fn view_count(&self) -> usize {
        self.state.borrow().views.len()
    }

    /// `(tab, controller.IsVisible, host window visible)` for every tab.
    pub fn visibility_report(&self) -> Vec<(TabId, Option<bool>, bool)> {
        let views: Vec<(TabId, HWND, Option<ICoreWebView2Controller>)> = self
            .state
            .borrow()
            .views
            .iter()
            .map(|(id, v)| (*id, v.host.hwnd(), v.controller.clone()))
            .collect();
        views
            .into_iter()
            .map(|(id, hwnd, controller)| {
                let controller_visible = controller.and_then(|c| {
                    let mut visible = Default::default();
                    unsafe { c.IsVisible(&mut visible) }.ok()?;
                    Some(visible.as_bool())
                });
                (id, controller_visible, host::is_shown(hwnd))
            })
            .collect()
    }

    /// Child windows of the main window, top first: `(handle, class, style)`.
    pub fn window_stack(&self) -> Vec<(isize, String, u32)> {
        host::stacking(self.parent)
    }

    /// Live host child windows under the main window.
    pub fn host_window_count(&self) -> usize {
        host::count_children(self.parent)
    }

    /// `(IsWebMessageEnabled, AreHostObjectsAllowed)` of a tab.
    pub fn content_channel_settings(&self, id: TabId) -> Option<(bool, bool)> {
        let webview = self.webview(id)?;
        unsafe {
            let settings = webview.Settings().ok()?;
            let mut web_messages = Default::default();
            settings.IsWebMessageEnabled(&mut web_messages).ok()?;
            let mut host_objects = Default::default();
            settings.AreHostObjectsAllowed(&mut host_objects).ok()?;
            Some((web_messages.as_bool(), host_objects.as_bool()))
        }
    }
}
