//! Native WebView2 browser engine.
//!
//! Every web tab is its own `ICoreWebView2Controller` hosted in its own child
//! window of a XIRO window. All controllers come from one
//! `ICoreWebView2Environment` (one user data folder); XIRO profiles map to
//! WebView2 profiles inside it, private windows to InPrivate profiles. Tabs are
//! deliberately **not** Tauri WebViews: web content gets no Tauri IPC and no
//! injected host objects. XIRO's own pages (`xiro://…`) are drawn by the
//! trusted UI and need no web WebView at all.
//!
//! Threading: WebView2 is single-threaded-apartment COM. Everything here runs on
//! the UI thread. Other threads go through `AppHandle::run_on_main_thread` and
//! [`current`]. No `RefCell` borrow is held across a WebView2 or Tauri call,
//! because they may call back into us.

mod commands;
mod context_menu;
mod data;
mod diagnostics;
pub mod dispatcher;
mod downloads;
mod environment;
mod events;
mod find;
mod frame;
mod import_host;
mod host;
mod memory;
pub mod native;
mod overlay;
mod permissions;
pub mod process;
mod search_service;
pub(crate) mod sysinfo;
mod tabs;
mod view;
mod window;

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::PathBuf,
    rc::Rc,
    time::Instant,
};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::Win32::{
    Foundation::HWND,
    System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED},
};
use xiro_core::{
    address::Target,
    internal::InternalPage,
    profiles::Profile,
    settings::ColorScheme,
    tabs::{Group, Tab, TabId, TabStrip},
};

pub use self::diagnostics::cdp;
pub use self::tabs::OpenTab;
pub use self::window::{WindowSpec, WindowTabs};
use self::{data::ProfileStores, view::View, window::BuildTask};
use crate::{log_error, log_info};

/// Oldest WebView2 Runtime the engine accepts (Dec 2023). Newer interfaces are
/// obtained with `cast()` and degrade gracefully.
pub const MIN_RUNTIME_VERSION: &str = "120.0.2210.55";
/// The address of the new tab page.
pub const NEW_TAB: &str = "xiro://newtab";
/// Height of the UI above web content, in CSS pixels, until the UI reports it.
const DEFAULT_CHROME_HEIGHT: f64 = 88.0;
const MAX_BROWSER_RECOVERIES_PER_MINUTE: usize = 3;

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Holds `profiles.json`, one database per profile and the WebView2 data.
    pub data_dir: PathBuf,
    /// Fixed Version runtime folder; `None` uses the installed Evergreen runtime.
    pub runtime_dir: Option<PathBuf>,
    pub additional_browser_args: String,
    /// Closing the last tab closes the window (off in self-tests).
    pub close_window_with_last_tab: bool,
}

impl EngineConfig {
    /// User data of the WebViews showing web pages.
    pub fn webview_data_dir(&self) -> PathBuf {
        self.data_dir.join("webview2")
    }

    /// User data of XIRO's own UI.
    pub fn ui_data_dir(&self) -> PathBuf {
        self.data_dir.join("ui")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct WindowId(pub u32);

impl WindowId {
    pub fn label(self) -> String {
        format!("w{}", self.0)
    }

    pub fn from_label(label: &str) -> Option<WindowId> {
        label.strip_prefix('w')?.parse().ok().map(WindowId)
    }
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

/// Settings the UI needs on every render.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiSettings {
    pub show_home_button: bool,
    pub show_bookmarks_bar: bool,
    pub window_buttons_left: bool,
    /// Tabs down the left edge.
    pub vertical_tabs: bool,
    /// Toolbar buttons, in order.
    pub toolbar_buttons: Vec<xiro_core::settings::ToolbarButton>,
    pub search_engine_name: String,
    /// True when the address bar searches XIRO's own index.
    pub search_engine_is_xiro: bool,
    /// Base address of the local XIRO Search service.
    pub xiro_search_url: String,
    pub reduce_motion: bool,
    pub homepage: String,
    pub color_scheme: ColorScheme,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowInfo {
    pub id: u32,
    pub private: bool,
    pub profile: Profile,
    pub profile_count: usize,
    pub maximized: bool,
    /// The UI is hidden (F11 or a page element in fullscreen).
    pub fullscreen: bool,
    pub settings: UiSettings,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FindInfo {
    pub tab: TabId,
    pub text: String,
    pub match_case: bool,
    pub matches: i32,
    /// 1-based; 0 when nothing is selected.
    pub active: i32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptInfo {
    pub request: u64,
    pub origin: String,
    pub kind: xiro_core::permissions::PermissionKind,
    pub phrase: &'static str,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DownloadSummary {
    pub active: usize,
    /// 0..1 over active downloads with known sizes.
    pub progress: Option<f64>,
    /// A download finished since the list was last looked at.
    pub attention: bool,
}

/// Counters that tell the UI which lists to reload.
#[derive(Debug, Clone, Copy, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Versions {
    pub bookmarks: u64,
    pub history: u64,
    pub downloads: u64,
    pub settings: u64,
    pub profiles: u64,
    pub permissions: u64,
    pub closed: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub engine: EngineStatus,
    pub window: WindowInfo,
    pub tabs: Vec<Tab>,
    pub groups: Vec<Group>,
    pub active: Option<TabId>,
    /// The active tab's address is bookmarked.
    pub bookmarked: bool,
    pub find: Option<FindInfo>,
    pub prompt: Option<PromptInfo>,
    pub downloads: DownloadSummary,
    pub versions: Versions,
}

impl Snapshot {
    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }
}

/// Which part of a tab's history is on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Showing {
    /// The WebView (or the tab has no web history).
    #[default]
    Web,
    /// The internal page before the web history.
    Before,
    /// An internal page visited after the web history.
    After,
}

/// Internal pages around a tab's web history.
#[derive(Debug, Clone, Default)]
struct TabExtra {
    /// Internal page the web history started from ("Back" returns to it).
    before: Option<String>,
    /// Internal page visited after the web history ("Forward" returns to it).
    after: Option<String>,
    showing: Showing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Fullscreen {
    #[default]
    No,
    /// F11.
    User,
    /// A page element (video player, ...), remembering the F11 state.
    Element { tab: TabId, user: bool },
}

struct BrowserWindow {
    id: WindowId,
    profile: String,
    private: bool,
    strip: TabStrip,
    /// Set once the Tauri window exists.
    hwnd: Option<HWND>,
    chrome_height: f64,
    /// Width reserved to the left of web content (vertical tabs).
    chrome_width: f64,
    visible: bool,
    maximized: bool,
    fullscreen: Fullscreen,
    overlay: Option<overlay::Overlay>,
    find: Option<FindInfo>,
    /// Restored (not maximised) bounds, saved with the session.
    bounds: Option<xiro_core::session::Bounds>,
    /// The page (rather than the UI) has the keyboard.
    content_focus: bool,
    /// Title shown in the taskbar.
    title: String,
    /// The UI has loaded and receives events.
    ui_ready: bool,
    pending_ui: Vec<serde_json::Value>,
}

impl BrowserWindow {
    fn new(id: WindowId, profile: String, private: bool) -> BrowserWindow {
        BrowserWindow {
            id,
            profile,
            private,
            strip: TabStrip::default(),
            hwnd: None,
            chrome_height: DEFAULT_CHROME_HEIGHT,
            chrome_width: 0.0,
            visible: true,
            maximized: false,
            fullscreen: Fullscreen::No,
            overlay: None,
            find: None,
            bounds: None,
            content_focus: false,
            title: String::new(),
            ui_ready: false,
            pending_ui: Vec::new(),
        }
    }
}

struct State {
    status: EngineStatus,
    env: Option<ICoreWebView2Environment>,
    windows: BTreeMap<WindowId, BrowserWindow>,
    views: HashMap<TabId, View>,
    extras: HashMap<TabId, TabExtra>,
    /// Views of closed tabs that are kept until their downloads end.
    detached: HashSet<TabId>,
    prompts: Vec<permissions::Prompt>,
    downloads: Vec<downloads::Download>,
    /// Tabs that close if their first load is a download.
    close_if_download: HashSet<TabId>,
    /// Tabs whose next recorded visit was typed.
    typed: HashSet<TabId>,
    /// Hosts the user chose to open without HTTPS (this run only).
    insecure_allowed: HashSet<String>,
    /// Hosts whose certificate was rejected (this run only).
    certificate_errors: HashSet<String>,
    next_tab: u64,
    next_window: u32,
    next_request: u64,
    focused: Option<WindowId>,
    /// Incremented when the environment is replaced after a browser crash.
    generation: u32,
    recoveries: Vec<Instant>,
    total_recoveries: u32,
    versions: Versions,
    publish_pending: bool,
    session_dirty: bool,
    downloads_attention: bool,
    shutting_down: bool,
    /// Profiles whose windows have been opened this run.
    started: HashSet<String>,
    /// A window or popup WebView is being created (which pumps messages).
    building: bool,
    build_queue: VecDeque<BuildTask>,
}

impl State {
    fn window_of(&self, tab: TabId) -> Option<WindowId> {
        self.windows.values().find(|w| w.strip.index_of(tab).is_some()).map(|w| w.id)
    }

    fn tab(&self, id: TabId) -> Option<&Tab> {
        self.windows.values().find_map(|w| w.strip.get(id))
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.windows.values_mut().find_map(|w| w.strip.get_mut(id))
    }

    fn new_tab_id(&mut self) -> TabId {
        self.next_tab += 1;
        TabId(self.next_tab)
    }

    fn request_id(&mut self) -> u64 {
        self.next_request += 1;
        self.next_request
    }

    /// The window to act on when none is given.
    fn primary(&self) -> Option<WindowId> {
        self.focused
            .filter(|id| self.windows.contains_key(id))
            .or_else(|| self.windows.keys().next().copied())
    }
}

pub struct Engine {
    app: AppHandle,
    config: EngineConfig,
    stores: ProfileStores,
    state: RefCell<State>,
    /// The XIRO Search sidecar: started with the browser, stopped with it.
    search: RefCell<search_service::SearchService>,
    /// Interval the housekeeping tick is currently armed with, in ms.
    tick_ms: std::cell::Cell<u32>,
    /// Answers to "can XIRO Search answer these words?", so pressing Enter on
    /// the same query again costs no socket at all. The index only changes when
    /// something crawls, so a few minutes of memory is always right.
    match_memo: RefCell<std::collections::HashMap<String, (bool, Instant)>>,
}

/// How many previous address-bar questions are remembered, and for how long.
const MATCH_MEMO: usize = 64;
const MATCH_MEMO_TTL: std::time::Duration = std::time::Duration::from_secs(300);

/// Housekeeping interval while something is happening (a load, a download, a
/// tab about to be suspended).
const BUSY_TICK_MS: u32 = 1000;
/// The same housekeeping with nothing to do: half the wake-ups, and every step
/// it drives is timer based, so nothing runs late.
const IDLE_TICK_MS: u32 = 2000;

thread_local! {
    static ENGINE: RefCell<Option<Rc<Engine>>> = const { RefCell::new(None) };
}

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The engine of this (UI) thread.
pub fn current() -> Option<Rc<Engine>> {
    ENGINE.with(|e| e.borrow().clone())
}

/// Saves the session and closes every WebView. Safe to call more than once.
pub fn shutdown() {
    if let Some(engine) = current() {
        engine.shutdown();
    }
}

impl Engine {
    /// Creates the engine and starts the (asynchronous) environment creation.
    pub fn start(app: AppHandle, config: EngineConfig) -> Result<Rc<Engine>, String> {
        // WebView2 and the file dialogs need a single-threaded apartment, and
        // no Tauri window (which would set one up) exists yet.
        // SAFETY: first COM use on the UI thread; S_FALSE (already done) is fine.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        com.ok().map_err(|e| format!("cannot initialise COM: {e}"))?;
        dispatcher::install(&crate::instance::window_name(&config.data_dir));
        let stores = ProfileStores::open(&config.data_dir)?;
        let engine = Rc::new(Engine {
            app,
            config,
            stores,
            state: RefCell::new(State {
                status: EngineStatus::Starting,
                env: None,
                windows: BTreeMap::new(),
                views: HashMap::new(),
                extras: HashMap::new(),
                detached: HashSet::new(),
                prompts: Vec::new(),
                downloads: Vec::new(),
                close_if_download: HashSet::new(),
                typed: HashSet::new(),
                insecure_allowed: HashSet::new(),
                certificate_errors: HashSet::new(),
                next_tab: 0,
                next_window: 0,
                next_request: 0,
                focused: None,
                generation: 0,
                recoveries: Vec::new(),
                total_recoveries: 0,
                versions: Versions::default(),
                publish_pending: false,
                session_dirty: false,
                downloads_attention: false,
                shutting_down: false,
                started: HashSet::new(),
                building: false,
                build_queue: VecDeque::new(),
            }),
            search: RefCell::default(),
            tick_ms: std::cell::Cell::new(BUSY_TICK_MS),
            match_memo: RefCell::new(std::collections::HashMap::new()),
        });
        ENGINE.with(|e| *e.borrow_mut() = Some(engine.clone()));
        let weak = Rc::downgrade(&engine);
        dispatcher::set_tick(1000, move || {
            if let Some(engine) = weak.upgrade() {
                engine.tick();
            }
        });
        let weak = Rc::downgrade(&engine);
        dispatcher::set_message_handler(move |message| {
            if let Some(engine) = weak.upgrade() {
                engine.open_from_other_instance(&message);
            }
        });
        engine.create_environment();
        Ok(engine)
    }

    fn tick(self: &Rc<Self>) {
        self.run_memory_saver(Instant::now());
        self.save_session_if_dirty();
        self.tick_search();
        self.retune_tick();
    }

    /// Slows the tick down when the browser is idle and speeds it up again as
    /// soon as there is work, so an open window is not woken twice a second for
    /// nothing while a loading tab is still serviced every second.
    fn retune_tick(self: &Rc<Self>) {
        let busy = {
            let s = self.state.borrow();
            s.downloads.iter().any(|d| d.is_active())
                || s.windows.values().any(|w| w.strip.tabs().iter().any(|t| t.loading))
                || s.views.values().any(|v| v.hidden_since.is_some() && !v.low_memory)
        } || self.search.borrow().wants_fast_tick(Instant::now());
        let wanted = if busy { BUSY_TICK_MS } else { IDLE_TICK_MS };
        if self.tick_ms.get() != wanted {
            self.tick_ms.set(wanted);
            dispatcher::retune_tick(wanted);
        }
    }

    /// Keeps the local XIRO Search service running next to the browser.
    fn tick_search(self: &Rc<Self>) {
        let plan = self.search_plan();
        self.search.borrow_mut().tick(plan);
    }

    /// What the service should be doing right now, from the open profile's
    /// settings. A profile is always open by the time a window exists, so the
    /// first ticks simply do nothing.
    fn search_plan(&self) -> Option<search_service::SearchPlan> {
        let settings = self.stores.open_profiles().into_iter().next()?.settings.borrow().clone();
        let url = settings.xiro_search_url.clone();
        Some(search_service::SearchPlan {
            port: xiro_core::searchsvc::port_of(&url).unwrap_or(8720),
            url,
            exe: search_service::find_exe(),
            db: xiro_core::searchsvc::db_path(&self.config.data_dir),
            // Cloud-only search with fallback off does not start the local
            // stack at all — see Settings::start_local_service.
            autostart: settings.start_local_service(),
        })
    }

    // ------------------------------------------------------------- state

    pub fn primary_window(&self) -> Option<WindowId> {
        self.state.borrow().primary()
    }

    pub fn window_ids(&self) -> Vec<WindowId> {
        self.state.borrow().windows.keys().copied().collect()
    }

    pub fn window_of(&self, tab: TabId) -> Option<WindowId> {
        self.state.borrow().window_of(tab)
    }

    /// Changes when the browser process is replaced after a crash.
    fn generation(&self) -> u32 {
        self.state.borrow().generation
    }

    pub fn status(&self) -> EngineStatus {
        self.state.borrow().status.clone()
    }

    pub fn snapshot_of(&self, id: WindowId) -> Option<Snapshot> {
        let downloads = self.download_summary(id);
        let s = self.state.borrow();
        let w = s.windows.get(&id)?;
        let data = self.stores.get(&w.profile);
        let registry = self.stores.registry();
        let profile = registry.get(&w.profile).cloned().unwrap_or_else(|| registry.profiles[0].clone());
        let profile_count = registry.profiles.len();
        drop(registry);
        let settings = data.settings.borrow();
        let active_url = w.strip.active().and_then(|a| w.strip.get(a)).map(|t| t.url.clone());
        let bookmarked = active_url.is_some_and(|u| matches!(data.store.bookmark_for(&u), Ok(Some(_))));
        let active = w.strip.active();
        let prompt = s.prompts.iter().find(|p| Some(p.tab) == active).map(|p| p.info());
        Some(Snapshot {
            engine: s.status.clone(),
            window: WindowInfo {
                id: id.0,
                private: w.private,
                profile,
                profile_count,
                maximized: w.maximized,
                fullscreen: w.fullscreen != Fullscreen::No,
                settings: UiSettings {
                    show_home_button: settings.show_home_button,
                    show_bookmarks_bar: settings.show_bookmarks_bar,
                    window_buttons_left: settings.window_buttons_left,
                    vertical_tabs: settings.vertical_tabs,
                    toolbar_buttons: settings.toolbar_buttons.clone(),
                    search_engine_name: settings.engine().name().to_string(),
                    search_engine_is_xiro: settings.engine().xiro_base().is_some(),
                    xiro_search_url: settings.xiro_search_url.clone(),
                    reduce_motion: settings.reduce_motion,
                    homepage: settings.homepage.clone(),
                    color_scheme: settings.color_scheme,
                },
            },
            tabs: w.strip.tabs().to_vec(),
            groups: w.strip.groups().to_vec(),
            active,
            bookmarked,
            find: w.find.clone().filter(|f| Some(f.tab) == active),
            prompt,
            downloads,
            versions: s.versions,
        })
    }

    /// Sends the state to every window's UI once per event-loop turn.
    fn publish(self: &Rc<Self>) {
        if std::mem::replace(&mut self.state.borrow_mut().publish_pending, true) {
            return;
        }
        let weak = Rc::downgrade(self);
        dispatcher::defer(move || {
            let Some(engine) = weak.upgrade() else { return };
            engine.state.borrow_mut().publish_pending = false;
            let ids: Vec<WindowId> = engine.state.borrow().windows.values().filter(|w| w.hwnd.is_some()).map(|w| w.id).collect();
            for id in ids {
                // The title shown by the taskbar and Alt+Tab.
                engine.update_window_title(id);
                if let Some(snapshot) = engine.snapshot_of(id) {
                    if let Err(e) = engine.app.emit_to(id.label(), "browser://state", snapshot) {
                        log_error!("could not update the UI: {e}");
                    }
                }
            }
        });
    }

    /// Tells a window's UI to do something (focus the address bar, ...), after
    /// any state update already scheduled.
    fn ui_event(&self, window: WindowId, event: serde_json::Value) {
        dispatcher::defer(move || {
            let Some(engine) = current() else { return };
            {
                let mut s = engine.state.borrow_mut();
                let Some(w) = s.windows.get_mut(&window) else { return };
                if !w.ui_ready {
                    w.pending_ui.push(event);
                    return;
                }
            }
            // Typing must reach the UI, also when it was not ready earlier.
            if event["type"] == "focusAddress" {
                engine.focus_chrome(window);
            }
            if let Err(e) = engine.app.emit_to(window.label(), "browser://ui", event) {
                log_error!("could not send a UI event: {e}");
            }
        });
    }

    /// The window's UI has loaded: deliver what was waiting for it.
    fn ui_ready(&self, window: WindowId) {
        let pending = match self.state.borrow_mut().windows.get_mut(&window) {
            Some(w) => {
                w.ui_ready = true;
                std::mem::take(&mut w.pending_ui)
            }
            None => return,
        };
        for event in pending {
            self.ui_event(window, event);
        }
    }

    fn toast(&self, window: WindowId, text: impl Into<String>) {
        self.ui_event(window, serde_json::json!({ "type": "toast", "text": text.into() }));
    }

    fn update_tab(self: &Rc<Self>, id: TabId, f: impl FnOnce(&mut Tab)) {
        {
            let mut s = self.state.borrow_mut();
            let Some(tab) = s.tab_mut(id) else { return };
            f(tab);
            s.session_dirty = true;
        }
        self.publish();
    }

    fn bump(self: &Rc<Self>, f: impl FnOnce(&mut Versions)) {
        f(&mut self.state.borrow_mut().versions);
        self.publish();
    }

    fn profile_of_window(&self, window: WindowId) -> Option<(String, bool)> {
        self.state.borrow().windows.get(&window).map(|w| (w.profile.clone(), w.private))
    }

    fn profile_of_tab(&self, tab: TabId) -> Option<(String, bool)> {
        let s = self.state.borrow();
        let window = s.window_of(tab).and_then(|w| s.windows.get(&w))?;
        let private = window.private || window.strip.get(tab).is_some_and(|t| t.private);
        Some((window.profile.clone(), private))
    }

    fn internal_page_of(&self, tab: TabId) -> Option<InternalPage> {
        self.state.borrow().tab(tab).and_then(|t| InternalPage::parse(&t.url))
    }

    fn focus_window_content(&self, window: WindowId) {
        let target = {
            let s = self.state.borrow();
            let Some(w) = s.windows.get(&window) else { return };
            let Some(tab) = w.strip.active().and_then(|a| w.strip.get(a)) else { return };
            if InternalPage::parse(&tab.url).is_some() {
                None
            } else {
                // A popup that has not navigated yet keeps the UI focus.
                s.views.get(&tab.id).and_then(|v| v.controller.clone())
            }
        };
        match target {
            Some(c) => {
                // SAFETY: UI thread.
                let _ = unsafe { c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
            }
            None => self.focus_chrome(window),
        }
    }

    fn focus_chrome(&self, window: WindowId) {
        if let Some(webview) = self.chrome_webview(window) {
            if let Err(e) = webview.set_focus() {
                log_error!("cannot focus the UI: {e}");
            }
        }
    }

    fn focus_address_bar(&self, window: WindowId, search: bool) {
        self.focus_chrome(window);
        self.ui_event(window, serde_json::json!({ "type": "focusAddress", "search": search }));
    }

    fn open_from_other_instance(self: &Rc<Self>, message: &str) {
        let urls: Vec<String> = serde_json::from_str(message).unwrap_or_default();
        log_info!("another XIRO start asked to open {} page(s)", urls.len());
        let window = self.primary_window();
        match window {
            Some(window) if !urls.is_empty() => {
                for (i, input) in urls.iter().enumerate() {
                    self.open_input_in(window, input, i > 0);
                }
                self.focus_window(window);
            }
            _ => {
                let profile = self.stores.registry().last_used.clone();
                self.new_window(WindowSpec { profile, ..Default::default() });
            }
        }
    }

    /// Opens address-bar style input (a URL or search) in a new tab.
    pub fn open_input_in(self: &Rc<Self>, window: WindowId, input: &str, background: bool) {
        match self.resolve_in(window, input) {
            Ok(url) => {
                self.open_tab(OpenTab { url: Some(url), background, window: Some(window), ..Default::default() });
            }
            Err(e) => {
                log_error!("ignoring start page: {e}");
                self.toast(window, e);
            }
        }
    }

    /// Resolves address-bar input with the window profile's search engine.
    ///
    /// XIRO Search answers from an index that lives on this machine, so a query
    /// outside what has been crawled would otherwise end on an empty page. When
    /// the index says it has nothing (and only then), the same query goes to the
    /// public engine the profile picked. The query is never logged.
    fn resolve_in(&self, window: WindowId, input: &str) -> Result<String, String> {
        let profile = self.profile_of_window(window).map(|(p, _)| p).ok_or("no such window")?;
        // `data` has to outlive the borrow of its settings, and must be dropped
        // before anything below can touch the store again.
        let data = self.stores.get(&profile);
        let (engine, fallback) = {
            let settings = data.settings.borrow();
            (settings.engine(), settings.web_fallback())
        };
        let target = xiro_core::address::resolve(input, &engine).map_err(|e| e.to_string())?;
        if let (Target::Search(_), Some(fallback), Some(base)) = (&target, fallback, engine.xiro_base()) {
            let query = input.trim();
            // `Some(0)` is "the index has nothing"; `None` is "the index could not be
            // asked", which means the local page would fail to load anyway.
            if !query.is_empty() && !self.xiro_search_answers(base, query) {
                log_info!(
                    "XIRO Search cannot answer this query; searching the web with {}",
                    fallback.name()
                );
                return Ok(fallback.search_url(query).to_string());
            }
        }
        Ok(target.as_str())
    }

    /// Whether the local index has anything for `query`, remembered briefly.
    ///
    /// This runs on the UI thread, so the answer for a query that was already
    /// asked is served from memory instead of another loopback request.
    fn xiro_search_answers(&self, base: &str, query: &str) -> bool {
        let key = format!("{base}|{query}");
        if let Some((answers, at)) = self.match_memo.borrow().get(&key) {
            if at.elapsed() < MATCH_MEMO_TTL {
                return *answers;
            }
        }
        let answers = !matches!(search_service::match_count(base, query), Some(0) | None);
        let mut memo = self.match_memo.borrow_mut();
        let now = Instant::now();
        memo.retain(|_, (_, at)| now.saturating_duration_since(*at) < MATCH_MEMO_TTL);
        if memo.len() >= MATCH_MEMO {
            if let Some(oldest) = memo.iter().min_by_key(|(_, (_, at))| *at).map(|(k, _)| k.clone()) {
                memo.remove(&oldest);
            }
        }
        memo.insert(key, (answers, now));
        answers
    }

    fn shutdown(self: &Rc<Self>) {
        if self.state.borrow().shutting_down {
            return;
        }
        self.save_session_now();
        // The service is a child process: it goes down with the browser.
        self.search.borrow_mut().stop();
        for data in self.stores.open_profiles() {
            if let Err(e) = data.store.delete_meta("running") {
                log_error!("could not record a clean exit: {e}");
            }
        }
        let (views, env, overlays, prompts, downloads) = {
            let mut s = self.state.borrow_mut();
            s.shutting_down = true;
            let views: Vec<View> = s.views.drain().map(|(_, v)| v).collect();
            let overlays: Vec<overlay::Overlay> = s.windows.values_mut().filter_map(|w| w.overlay.take()).collect();
            let prompts = std::mem::take(&mut s.prompts);
            let downloads = std::mem::take(&mut s.downloads);
            (views, s.env.take(), overlays, prompts, downloads)
        };
        drop((prompts, downloads));
        if !views.is_empty() {
            log_info!("closing {} WebView(s)", views.len());
        }
        drop(overlays);
        drop(views);
        drop(env);
    }

    // ------------------------------------------------- diagnostics (tests)

    pub fn environment(&self) -> Option<ICoreWebView2Environment> {
        self.state.borrow().env.clone()
    }

    pub fn recovery_count(&self) -> u32 {
        self.state.borrow().total_recoveries
    }

    pub fn view_count(&self) -> usize {
        self.state.borrow().views.len()
    }
}
