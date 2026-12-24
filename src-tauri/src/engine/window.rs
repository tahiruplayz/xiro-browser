//! XIRO windows: creating and closing them, what is visible, sizes and
//! fullscreen, and the saved session.
//!
//! Each window is a frameless Tauri window whose own WebView draws the UI.
//! Tab host windows are stacked above it, below the chrome height; the popup
//! WebView (see `overlay`) is stacked above the tab hosts.

use std::{
    collections::BTreeMap,
    panic::{catch_unwind, AssertUnwindSafe},
    path::PathBuf,
    rc::Rc,
};

use tauri::{
    webview::{NewWindowResponse, PlatformWebview},
    window::Color,
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Theme, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{Interface, HSTRING},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{MonitorFromRect, MONITOR_DEFAULTTONULL},
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            Input::KeyboardAndMouse::ReleaseCapture,
            WindowsAndMessaging::{
                GetWindowRect, IsIconic, IsZoomed, SendMessageW, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION,
                HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, WA_ACTIVE, WA_INACTIVE, WM_ACTIVATE, WM_NCDESTROY,
                WM_NCLBUTTONDOWN,
            },
        },
    },
};
use xiro_core::{
    internal::InternalPage,
    profiles::DEFAULT_ID,
    session::{Bounds, ClosedEntry, SavedWindow, Session},
    protocol::WindowDragMode,
    settings::{ColorScheme, Startup},
    shortcuts::Shortcut,
    tabs::{NewTab, TabId, TabStatus},
};

use super::{
    current, dispatcher, events, host, host::HostWindow, BrowserWindow, Engine, Fullscreen, OpenTab, State, WindowId,
    NEW_TAB,
};
use crate::{log_error, log_info};

/// Windows and popups are created one at a time: WebView2 creation pumps the
/// message loop, which would otherwise start the next one in the middle.
#[derive(Debug, Clone, Copy)]
pub(super) enum BuildTask {
    Window(WindowId),
    Overlay(WindowId),
}

/// Which tabs a new window starts with.
#[derive(Debug, Default)]
pub enum WindowTabs {
    #[default]
    NewTab,
    /// Addresses or searches, as typed.
    Urls(Vec<String>),
    Restore(SavedWindow),
    /// Moves a tab (and its WebView) from another window.
    Adopt(TabId),
}

#[derive(Debug)]
pub struct WindowSpec {
    pub profile: String,
    pub private: bool,
    /// Position and size in physical pixels.
    pub bounds: Option<Bounds>,
    pub maximized: bool,
    pub tabs: WindowTabs,
}

impl Default for WindowSpec {
    fn default() -> Self {
        WindowSpec {
            profile: DEFAULT_ID.to_string(),
            private: false,
            bounds: None,
            maximized: false,
            tabs: WindowTabs::NewTab,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UiKind {
    Chrome,
    Overlay,
}

/// The UI WebViews have IPC access, so they must never leave the app.
pub(super) fn is_app_url(url: &Url) -> bool {
    url.scheme() == "tauri"
        || url.host_str() == Some("tauri.localhost")
        || (tauri::is_dev() && url.host_str() == Some("localhost") && url.port() == Some(1420))
}

pub(super) fn background(dark: bool) -> Color {
    if dark {
        Color(30, 30, 32, 255)
    } else {
        Color(246, 246, 246, 255)
    }
}

/// Creates the frameless window and its UI WebView, hidden.
fn build_chrome_window(
    app: &AppHandle,
    data_dir: PathBuf,
    id: WindowId,
    private: bool,
    scheme: ColorScheme,
) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, id.label(), WebviewUrl::default())
        .title(if private { "XIRO (Private)" } else { "XIRO" })
        .inner_size(1200.0, 800.0)
        .min_inner_size(520.0, 360.0)
        .center()
        .decorations(false)
        .visible(false)
        // No native theme: WebView2 keeps it per browser profile, which all UI
        // WebViews share. The UI draws each window's colours itself.
        .background_color(background(private || scheme != ColorScheme::Light))
        .on_navigation(is_app_url)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        // Tauri's handler would replace WebView2's own drop targets and break
        // HTML5 drag and drop (used to reorder tabs).
        .disable_drag_drop_handler()
        // The UI has its own user data folder and browser process, so it keeps
        // working when the process showing web pages crashes.
        .data_directory(data_dir)
        .build()
}

/// Whether a saved rectangle is still visible on some monitor.
fn on_a_monitor(b: &Bounds) -> bool {
    let rect = RECT { left: b.x, top: b.y, right: b.x + b.width as i32, bottom: b.y + b.height as i32 };
    // SAFETY: a read-only query.
    !unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) }.is_invalid()
}

/// Position and size as saved and restored: outer position, inner size.
fn read_bounds(hwnd: HWND) -> Option<Bounds> {
    let mut outer = RECT::default();
    // SAFETY: reading window geometry.
    unsafe { GetWindowRect(hwnd, &mut outer) }.ok()?;
    let client = host::client_rect(hwnd);
    (client.right > 0 && client.bottom > 0).then_some(Bounds {
        x: outer.left,
        y: outer.top,
        width: client.right as u32,
        height: client.bottom as u32,
    })
}

// ------------------------------------------------------------ UI WebViews

/// Settings and handlers of the trusted UI WebViews.
pub(super) fn configure_ui(platform: PlatformWebview, window: WindowId, kind: UiKind) {
    let controller = platform.controller();
    let configure = || -> windows::core::Result<()> {
        // SAFETY: `with_webview` runs on the UI thread.
        unsafe {
            if kind == UiKind::Chrome {
                let mut container = HWND::default();
                controller.ParentWindow(&mut container)?;
                // Keeps the UI from painting over the tabs stacked above it.
                host::clip_siblings(container);
            }
            let webview = controller.CoreWebView2()?;
            let settings = webview.Settings()?;
            settings.SetIsStatusBarEnabled(false)?;
            settings.SetIsZoomControlEnabled(false)?;
            settings.SetAreHostObjectsAllowed(false)?;
            if !cfg!(debug_assertions) {
                settings.SetAreDevToolsEnabled(false)?;
            }
            if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
                // Ctrl+R and friends must act on the page, not reload the UI.
                s3.SetAreBrowserAcceleratorKeysEnabled(false)?;
            }
            if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
                s4.SetIsPasswordAutosaveEnabled(false)?;
                s4.SetIsGeneralAutofillEnabled(false)?;
            }
            if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
                s5.SetIsPinchZoomEnabled(false)?;
            }
            if let Ok(s6) = settings.cast::<ICoreWebView2Settings6>() {
                s6.SetIsSwipeNavigationEnabled(false)?;
            }
            let mut token = 0i64;
            controller.add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                    events::guard("UI accelerator", || {
                        let Some(args) = args else { return Ok(()) };
                        // Escape belongs to the UI (address bar, menus).
                        match events::accelerator(&args)? {
                            Some(shortcut) if shortcut != Shortcut::Stop => {
                                args.SetHandled(true)?;
                                dispatcher::defer(move || {
                                    if let Some(engine) = current() {
                                        engine.run_shortcut(window, shortcut);
                                    }
                                });
                                Ok(())
                            }
                            _ => Ok(()),
                        }
                    })
                })),
                &mut token,
            )?;
            if kind == UiKind::Chrome {
                controller.add_GotFocus(
                    &FocusChangedEventHandler::create(Box::new(move |_, _| {
                        events::guard("UI focus", || {
                            if let Some(engine) = current() {
                                engine.note_focus(window, false);
                            }
                            Ok(())
                        })
                    })),
                    &mut token,
                )?;
            }
            let generation = current().map_or(0, |e| e.generation());
            webview.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |webview, args| {
                    events::guard("UI ProcessFailed", || {
                        let Some(args) = args else { return Ok(()) };
                        let mut failure = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                        args.ProcessFailedKind(&mut failure)?;
                        log_error!("UI process failed (kind {})", failure.0);
                        if failure == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                            dispatcher::defer(move || {
                                if let Some(engine) = current() {
                                    engine.recover_browser_process(generation);
                                }
                            });
                        } else if failure == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                            if let Some(webview) = webview {
                                webview.Reload()?;
                            }
                        }
                        Ok(())
                    })
                })),
                &mut token,
            )?;
        }
        Ok(())
    };
    if let Err(e) = configure() {
        log_error!("cannot set up the UI WebView: {e}");
    }
}

// ----------------------------------------------------- window activation

const ACTIVATION_SUBCLASS: usize = 0x5849;

unsafe extern "system" fn activation_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass: usize,
    window: usize,
) -> LRESULT {
    if msg == WM_ACTIVATE {
        let state = (wparam.0 & 0xffff) as u32;
        if let Some(engine) = current() {
            let _ = catch_unwind(AssertUnwindSafe(|| engine.on_activate(WindowId(window as u32), state)));
        }
    } else if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(activation_proc), ACTIVATION_SUBCLASS);
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

fn watch_activation(hwnd: HWND, id: WindowId) {
    // SAFETY: subclassing our own window on its thread.
    let ok = unsafe { SetWindowSubclass(hwnd, Some(activation_proc), ACTIVATION_SUBCLASS, id.0 as usize) };
    if !ok.as_bool() {
        log_error!("cannot watch window activation");
    }
}

impl Engine {
    /// Hands the move or resize to Windows' own window loop.
    ///
    /// The UI covers the whole window, so a native hit test never reaches the
    /// frame. `WM_NCLBUTTONDOWN` with the matching `HT*` code puts Windows in
    /// charge instead, which is what gives proper dragging, Aero snap,
    /// double-click to maximise and real edge resizing. The mouse capture must be
    /// released first or the loop ends immediately.
    pub fn start_window_drag(&self, window: WindowId, mode: WindowDragMode) {
        let hwnd = {
            let s = self.state.borrow();
            let Some(w) = s.windows.get(&window) else { return };
            // A maximised window must not be dragged by its edges.
            if w.maximized && !matches!(mode, WindowDragMode::Move) {
                return;
            }
            match w.hwnd {
                Some(hwnd) => hwnd,
                None => return,
            }
        };
        let hit = match mode {
            WindowDragMode::Move => HTCAPTION,
            WindowDragMode::Left => HTLEFT,
            WindowDragMode::Right => HTRIGHT,
            WindowDragMode::Top => HTTOP,
            WindowDragMode::Bottom => HTBOTTOM,
            WindowDragMode::TopLeft => HTTOPLEFT,
            WindowDragMode::TopRight => HTTOPRIGHT,
            WindowDragMode::BottomLeft => HTBOTTOMLEFT,
            WindowDragMode::BottomRight => HTBOTTOMRIGHT,
        };
        // SAFETY: the window belongs to this thread, and Windows returns from
        // `SendMessageW` after the user finishes moving or resizing.
        unsafe {
            let _ = ReleaseCapture();
            SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(hit as usize)), Some(LPARAM(0)));
        }
    }
}

impl State {
    /// Whether a tab's WebView (rather than a UI page) is on screen when the
    /// tab is selected.
    pub(super) fn shows_web(&self, id: TabId) -> bool {
        self.tab(id).is_some_and(|t| {
            InternalPage::parse(&t.url).is_none()
                && !matches!(t.status, TabStatus::Insecure { .. } | TabStatus::Crashed { .. })
        })
    }
}

impl Engine {
    // ------------------------------------------------------------ creation

    /// Adds a window. Its Tauri window is created on a later turn of the
    /// message loop, so this is safe to call from any handler.
    pub fn new_window(self: &Rc<Self>, spec: WindowSpec) -> WindowId {
        let id = {
            let mut s = self.state.borrow_mut();
            s.next_window += 1;
            let id = WindowId(s.next_window);
            let mut window = BrowserWindow::new(id, spec.profile.clone(), spec.private);
            window.bounds = spec.bounds.or_else(|| {
                // Cascade from the current window.
                let current = s.primary().and_then(|w| s.windows.get(&w))?;
                current.bounds.filter(|_| !current.maximized).map(|b| Bounds { x: b.x + 32, y: b.y + 32, ..b })
            });
            window.maximized = spec.maximized;
            s.windows.insert(id, window);
            id
        };
        match spec.tabs {
            WindowTabs::NewTab => {}
            WindowTabs::Urls(urls) => {
                for (i, input) in urls.iter().enumerate() {
                    self.open_input_in(id, input, i > 0);
                }
            }
            WindowTabs::Restore(saved) => self.restore_tabs(id, &saved),
            WindowTabs::Adopt(tab) => self.adopt_tab(id, tab),
        }
        if self.state.borrow().windows.get(&id).is_some_and(|w| w.strip.is_empty()) {
            self.open_tab(OpenTab { window: Some(id), ..Default::default() });
        }
        self.schedule_build(BuildTask::Window(id));
        // A window showing the new tab page is ready for typing an address.
        let at_new_tab = self.state.borrow().windows.get(&id).is_some_and(|w| {
            w.strip.active().and_then(|a| w.strip.get(a)).is_some_and(|t| t.url == NEW_TAB)
        });
        if at_new_tab {
            self.focus_address_bar(id, false);
        }
        id
    }

    pub(super) fn schedule_build(self: &Rc<Self>, task: BuildTask) {
        let weak = Rc::downgrade(self);
        dispatcher::defer(move || {
            if let Some(engine) = weak.upgrade() {
                engine.run_build(task);
            }
        });
    }

    fn run_build(self: &Rc<Self>, task: BuildTask) {
        {
            let mut s = self.state.borrow_mut();
            if s.shutting_down {
                return;
            }
            if s.building {
                s.build_queue.push_back(task);
                return;
            }
            s.building = true;
        }
        match task {
            BuildTask::Window(id) => self.build_window(id),
            BuildTask::Overlay(id) => self.create_overlay(id),
        }
        let next = {
            let mut s = self.state.borrow_mut();
            s.building = false;
            s.build_queue.pop_front()
        };
        if let Some(next) = next {
            self.schedule_build(next);
        }
    }

    /// Restored tabs load when they are first selected.
    fn restore_tabs(self: &Rc<Self>, window: WindowId, saved: &SavedWindow) {
        let mut s = self.state.borrow_mut();
        let mut next = s.next_tab;
        let Some(w) = s.windows.get_mut(&window) else { return };
        let ids = saved.restore(&mut w.strip, || {
            next += 1;
            TabId(next)
        });
        let active = w.strip.active();
        for id in ids {
            if let Some(tab) = w.strip.get_mut(id) {
                match InternalPage::parse(&tab.url) {
                    Some(page) => tab.title = page.title().to_string(),
                    None => tab.asleep = Some(id) != active,
                }
            }
        }
        s.next_tab = next;
    }

    fn adopt_tab(self: &Rc<Self>, target: WindowId, id: TabId) {
        let Some(source) = self.window_of(id) else { return };
        let (activated, empty) = {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&source) else { return };
            let Some(tab) = w.strip.get(id).cloned() else { return };
            let Some(closed) = w.strip.close(id) else { return };
            let empty = w.strip.is_empty();
            let Some(t) = s.windows.get_mut(&target) else { return };
            let spec = NewTab { url: tab.url.clone(), pinned: tab.pinned, ..Default::default() };
            t.strip.open_with_id(id, spec, true);
            if let Some(moved) = t.strip.get_mut(id) {
                let pinned = moved.pinned;
                *moved = tab;
                moved.pinned = pinned;
                moved.group = None;
                moved.opener = None;
            }
            if let Some(view) = s.views.get_mut(&id) {
                view.window = target;
            }
            s.session_dirty = true;
            (closed.activated, empty)
        };
        // Hidden until it has a place in the new window.
        self.hide_view(id);
        self.hide_overlay(source, true);
        if empty {
            self.close_window(source);
        } else {
            if let Some(next) = activated {
                self.wake(next);
            }
            self.show_active(source);
        }
    }

    /// Whether a window is drawn dark: private windows always, otherwise the
    /// profile's colour scheme, or Windows' own for "system".
    pub(super) fn is_dark(&self, window: WindowId) -> bool {
        let found = self.state.borrow().windows.get(&window).map(|w| (w.private, w.profile.clone()));
        let Some((private, profile)) = found else { return false };
        if private {
            return true;
        }
        let scheme = self.stores.get(&profile).settings.borrow().color_scheme;
        match scheme {
            ColorScheme::Dark => true,
            ColorScheme::Light => false,
            ColorScheme::System => {
                self.app.get_window(&window.label()).and_then(|w| w.theme().ok()) == Some(Theme::Dark)
            }
        }
    }

    /// Repaints what is behind a window's pages in its colours.
    pub(super) fn recolor(&self, window: WindowId) {
        let dark = self.is_dark(window);
        // The window behind the WebViews, seen while resizing and before they
        // paint. Changing the WebView's colour does not change it.
        if let Some(native) = self.app.get_window(&window.label()) {
            if let Err(e) = native.set_background_color(Some(background(dark))) {
                log_error!("cannot set the window colour: {e}");
            }
        }
        // Not `get_webview_window`: it finds nothing once the popup is added.
        if let Some(chrome) = self.chrome_webview(window) {
            if let Err(e) = chrome.set_background_color(Some(background(dark))) {
                log_error!("cannot set the window colour: {e}");
            }
        }
        let hosts: Vec<HWND> = {
            let s = self.state.borrow();
            s.views.values().filter(|v| v.window == window).map(|v| v.host.hwnd()).collect()
        };
        for hwnd in hosts {
            host::set_dark(hwnd, dark);
        }
    }

    /// Creates the Tauri window of a window added by `new_window`.
    fn build_window(self: &Rc<Self>, id: WindowId) {
        let found = self
            .state
            .borrow()
            .windows
            .get(&id)
            .filter(|w| w.hwnd.is_none())
            .map(|w| (w.profile.clone(), w.private, w.bounds, w.maximized));
        let Some((profile, private, bounds, maximized)) = found else { return };
        let scheme = self.stores.get(&profile).settings.borrow().color_scheme;
        let window = match build_chrome_window(&self.app, self.config.ui_data_dir(), id, private, scheme) {
            Ok(window) => window,
            Err(e) => {
                log_error!("cannot create a window: {e}");
                self.state.borrow_mut().windows.remove(&id);
                if self.state.borrow().windows.is_empty() {
                    self.app.exit(1);
                }
                return;
            }
        };
        if let Some(b) = bounds.filter(on_a_monitor) {
            let _ = window.set_position(PhysicalPosition::new(b.x, b.y));
            let _ = window.set_size(PhysicalSize::new(b.width, b.height));
        }
        let hwnd = match window.hwnd() {
            Ok(hwnd) => hwnd,
            Err(e) => {
                log_error!("the new window has no handle: {e}");
                return;
            }
        };
        {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&id) else {
                drop(s);
                let _ = window.destroy();
                return;
            };
            w.hwnd = Some(hwnd);
            w.visible = true;
            s.focused = Some(id);
        }
        watch_activation(hwnd, id);
        self.recolor(id);
        if let Err(e) = window.with_webview(move |platform| configure_ui(platform, id, UiKind::Chrome)) {
            log_error!("cannot access the UI WebView: {e}");
        }
        // Attaches the resize borders of the frameless window.
        let _ = window.set_resizable(true);
        self.rehome_views(id);
        if let Some(active) = self.active_tab(id) {
            self.wake(active);
        }
        self.show_active(id);
        if let Err(e) = window.show() {
            log_error!("cannot show the window: {e}");
        }
        if maximized {
            let _ = window.maximize();
        }
        let _ = window.set_focus();
        self.layout_window(id);
        self.update_window_title(id);
        self.publish();
        self.schedule_build(BuildTask::Overlay(id));
    }

    /// Moves WebViews that still live in another window's host.
    fn rehome_views(self: &Rc<Self>, window: WindowId) {
        let Some(hwnd) = self.hwnd_of(window) else { return };
        let moved: Vec<(TabId, Option<ICoreWebView2Controller>)> = self
            .state
            .borrow()
            .views
            .iter()
            .filter(|(_, v)| v.window == window && host::parent(v.host.hwnd()) != Some(hwnd))
            .map(|(id, v)| (*id, v.controller.clone()))
            .collect();
        for (id, controller) in moved {
            let host = HostWindow::create_tab(hwnd, self.is_dark(window));
            let (Some(controller), Ok(host)) = (controller, host) else {
                // Still being created (or no window): start over.
                let view = self.state.borrow_mut().views.remove(&id);
                drop(view);
                continue;
            };
            // SAFETY: UI thread; the new host is a live window.
            if let Err(e) = unsafe { controller.SetParentWindow(host.hwnd()) } {
                log_error!("cannot move a tab to another window: {e}");
                let view = self.state.borrow_mut().views.remove(&id);
                drop(view);
                continue;
            }
            let old = self.state.borrow_mut().views.get_mut(&id).map(|v| std::mem::replace(&mut v.host, host));
            drop(old);
        }
    }

    // ------------------------------------------------------------- closing

    pub fn close_window(self: &Rc<Self>, window: WindowId) {
        let found = self.state.borrow().windows.get(&window).map(|w| {
            (w.profile.clone(), w.private, w.strip.tabs().iter().map(|t| t.id).collect::<Vec<_>>())
        });
        let Some((profile, private, tabs)) = found else { return };
        if !private {
            let last_of_profile =
                !self.state.borrow().windows.values().any(|w| w.id != window && w.profile == profile && !w.private);
            if last_of_profile {
                // This window is what the next start restores.
                self.save_session_now();
            } else if let Some(saved) = self.capture_window(window) {
                let mut list = self.closed_list(&profile);
                list.push(ClosedEntry::Window { window: saved });
                self.save_closed_list(&profile, &list);
                self.state.borrow_mut().session_dirty = true;
            }
        }
        for tab in &tabs {
            self.cancel_prompts_for(*tab);
        }
        self.hide_overlay(window, false);
        let (views, removed, moved_to) = {
            let mut s = self.state.borrow_mut();
            // Downloads keep their WebView, which needs another window.
            let other = s.windows.values().find(|w| w.id != window && w.hwnd.is_some()).map(|w| w.id);
            let mut views = Vec::new();
            for tab in &tabs {
                s.extras.remove(tab);
                s.typed.remove(tab);
                s.close_if_download.remove(tab);
                if other.is_some() && s.downloads.iter().any(|d| d.tab == *tab && d.is_active()) {
                    s.detached.insert(*tab);
                } else if let Some(view) = s.views.remove(tab) {
                    views.push(view);
                }
            }
            let detached: Vec<TabId> =
                s.views.iter().filter(|(_, v)| v.window == window).map(|(id, _)| *id).collect();
            for id in detached {
                match other {
                    Some(other) => {
                        if let Some(view) = s.views.get_mut(&id) {
                            view.window = other;
                        }
                    }
                    None => views.extend(s.views.remove(&id)),
                }
            }
            let removed = s.windows.remove(&window);
            if s.focused == Some(window) {
                s.focused = None;
            }
            if private && !s.windows.values().any(|w| w.private && w.profile == profile) {
                s.downloads.retain(|d| d.is_active() || !d.private || d.profile != profile);
            }
            (views, removed, other)
        };
        if let Some(other) = moved_to {
            self.rehome_views(other);
            self.apply_visibility(other);
        }
        drop(views);
        drop(removed);
        log_info!("window {} closed", window.0);
        let app = self.app.clone();
        dispatcher::defer(move || {
            if let Some(w) = app.get_window(&window.label()) {
                if let Err(e) = w.destroy() {
                    log_error!("cannot close the window: {e}");
                }
            }
        });
        self.publish();
    }

    // -------------------------------------------------------------- events

    /// Tauri window events of a XIRO window.
    pub fn window_event(self: &Rc<Self>, label: &str, event: &WindowEvent) {
        let Some(id) = WindowId::from_label(label) else { return };
        match event {
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.window_resized(id),
            WindowEvent::Moved(_) => self.window_moved(id),
            WindowEvent::ThemeChanged(_) => self.recolor(id),
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let weak = Rc::downgrade(self);
                dispatcher::defer(move || {
                    if let Some(engine) = weak.upgrade() {
                        engine.close_window(id);
                    }
                });
            }
            _ => {}
        }
    }

    fn window_resized(self: &Rc<Self>, window: WindowId) {
        let Some(hwnd) = self.hwnd_of(window) else { return };
        // SAFETY: reading window state.
        let minimized = unsafe { IsIconic(hwnd) }.as_bool();
        let maximized = !minimized && unsafe { IsZoomed(hwnd) }.as_bool();
        let (maximized_changed, visibility_changed) = {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return };
            let visibility_changed = w.visible == minimized;
            w.visible = !minimized;
            let mut maximized_changed = false;
            if !minimized {
                maximized_changed = w.maximized != maximized;
                w.maximized = maximized;
                if !maximized && w.fullscreen == Fullscreen::No {
                    w.bounds = read_bounds(hwnd).or(w.bounds);
                }
                s.session_dirty = true;
            }
            (maximized_changed, visibility_changed)
        };
        if visibility_changed {
            self.apply_visibility(window);
        }
        if !minimized {
            self.layout_window(window);
        }
        self.hide_overlay(window, true);
        if maximized_changed {
            self.publish();
        }
    }

    fn window_moved(self: &Rc<Self>, window: WindowId) {
        let Some(hwnd) = self.hwnd_of(window) else { return };
        let controllers: Vec<ICoreWebView2Controller> = {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return };
            // SAFETY: reading window state.
            let normal = !unsafe { IsIconic(hwnd) }.as_bool() && !unsafe { IsZoomed(hwnd) }.as_bool();
            if normal && w.fullscreen == Fullscreen::No {
                w.bounds = read_bounds(hwnd).or(w.bounds);
                s.session_dirty = true;
            }
            s.views.values().filter(|v| v.window == window).filter_map(|v| v.controller.clone()).collect()
        };
        for controller in controllers {
            // SAFETY: UI thread.
            let _ = unsafe { controller.NotifyParentWindowPositionChanged() };
        }
        self.hide_overlay(window, true);
    }

    fn on_activate(self: &Rc<Self>, window: WindowId, state: u32) {
        if state == WA_INACTIVE {
            let weak = Rc::downgrade(self);
            dispatcher::defer(move || {
                if let Some(engine) = weak.upgrade() {
                    engine.hide_overlay(window, true);
                }
            });
            return;
        }
        let restore = {
            let Ok(mut s) = self.state.try_borrow_mut() else { return };
            s.focused = Some(window);
            s.windows.get(&window).map(|w| (w.content_focus, w.profile.clone(), w.private))
        };
        let Some((content_focus, profile, private)) = restore else { return };
        let weak = Rc::downgrade(self);
        dispatcher::defer(move || {
            let Some(engine) = weak.upgrade() else { return };
            if !private && engine.stores.registry().last_used != profile {
                if let Err(e) = engine.stores.change_registry(|r| {
                    r.last_used = profile.clone();
                    Ok(())
                }) {
                    log_error!("cannot save the profile list: {e}");
                }
            }
            // After Alt+Tab or a closed dialog the window itself has the
            // focus: pass it back to the page or the toolbar. (wry does not
            // do this for child WebViews.) A click decides the focus itself.
            if state == WA_ACTIVE {
                if content_focus {
                    engine.focus_window_content(window);
                } else {
                    engine.focus_chrome(window);
                }
            }
        });
    }

    pub(super) fn note_focus(&self, window: WindowId, content: bool) {
        if let Ok(mut s) = self.state.try_borrow_mut() {
            if let Some(w) = s.windows.get_mut(&window) {
                w.content_focus = content;
                s.focused = Some(window);
            }
        }
    }

    // ---------------------------------------------------------- visibility

    pub(super) fn active_tab(&self, window: WindowId) -> Option<TabId> {
        self.state.borrow().windows.get(&window).and_then(|w| w.strip.active())
    }

    pub(super) fn hwnd_of(&self, window: WindowId) -> Option<HWND> {
        self.state.borrow().windows.get(&window).and_then(|w| w.hwnd)
    }

    /// Lays out and shows the selected tab, and hides the others.
    pub(super) fn show_active(self: &Rc<Self>, window: WindowId) {
        let (active, stale_fullscreen, stale_find) = {
            let s = self.state.borrow();
            let Some(w) = s.windows.get(&window) else { return };
            let active = w.strip.active();
            let fullscreen = match w.fullscreen {
                Fullscreen::Element { tab, .. } if Some(tab) != active => Some(tab),
                _ => None,
            };
            let find = w.find.as_ref().map(|f| f.tab).filter(|&t| Some(t) != active);
            (active, fullscreen, find)
        };
        if let Some(tab) = stale_find {
            self.find_close(tab);
        }
        if let Some(tab) = stale_fullscreen {
            self.exit_element_fullscreen(tab);
        }
        if let Some(active) = active {
            self.layout_tab(active);
        }
        self.apply_visibility(window);
    }

    pub(super) fn apply_visibility(self: &Rc<Self>, window: WindowId) {
        type Item = (TabId, HWND, Option<ICoreWebView2Controller>);
        let (shown, hidden, popup): (Option<Item>, Vec<Item>, Option<HWND>) = {
            let s = self.state.borrow();
            let Some(w) = s.windows.get(&window) else { return };
            let active = w.strip.active().filter(|&a| w.visible && s.shows_web(a));
            let mut shown = None;
            let mut hidden = Vec::new();
            for (&id, view) in s.views.iter().filter(|(_, v)| v.window == window) {
                let item = (id, view.host.hwnd(), view.controller.clone());
                if Some(id) == active {
                    shown = Some(item);
                } else {
                    hidden.push(item);
                }
            }
            (shown, hidden, w.overlay.as_ref().and_then(|o| o.visible_window()))
        };
        // The new page is shown before the old one is hidden, so the UI
        // underneath is never exposed.
        if let Some((id, hwnd, controller)) = shown {
            self.layout_tab(id);
            host::show(hwnd, true);
            if let Some(c) = controller {
                // SAFETY: UI thread.
                let _ = unsafe { c.SetIsVisible(true) };
            }
            self.on_view_shown(id, true);
        }
        for (id, hwnd, controller) in hidden {
            if let Some(c) = controller {
                // SAFETY: UI thread.
                let _ = unsafe { c.SetIsVisible(false) };
            }
            host::show(hwnd, false);
            self.on_view_shown(id, false);
        }
        if let Some(popup) = popup {
            host::raise(popup);
        }
    }

    pub(super) fn layout_tab(&self, id: TabId) {
        let target = {
            let s = self.state.borrow();
            let Some(view) = s.views.get(&id) else { return };
            let Some(w) = s.windows.get(&view.window) else { return };
            let Some(parent) = w.hwnd else { return };
            let fullscreen = w.fullscreen == Fullscreen::No;
            let top = if fullscreen { w.chrome_height } else { 0.0 };
            let inset = if fullscreen { w.chrome_width } else { 0.0 };
            (view.host.hwnd(), view.controller.clone(), parent, top, inset)
        };
        let (hwnd, controller, parent, top, inset) = target;
        let client = host::client_rect(parent);
        let scale = host::scale(parent);
        let top = ((top * scale).round() as i32).clamp(0, client.bottom);
        // A vertical tab strip takes a slice off the left of the page area.
        let left = ((inset * scale).round() as i32).clamp(0, client.right);
        let (width, height) = (client.right - left, client.bottom - top);
        host::set_bounds(hwnd, RECT { left, top, right: client.right, bottom: client.bottom });
        if let Some(c) = controller {
            // SAFETY: UI thread.
            if let Err(e) = unsafe { c.SetBounds(RECT { left: 0, top: 0, right: width, bottom: height }) } {
                log_error!("cannot size a tab: {e}");
            }
        }
    }

    pub(super) fn layout_window(&self, window: WindowId) {
        if let Some(active) = self.active_tab(window) {
            self.layout_tab(active);
        }
        self.watch_frame(window);
    }

    /// Every child window (UI WebView, tab hosts, popups) lets the outer few
    /// pixels fall through to the frame, so the window can be resized by its edge.
    pub(super) fn watch_frame(&self, window: WindowId) {
        let Some(hwnd) = self.state.borrow().windows.get(&window).and_then(|w| w.hwnd) else {
            return;
        };
        super::frame::install_all(hwnd);
    }

    /// The UI reports how much room it needs to the left of the page (CSS pixels).
    pub fn set_chrome_width(&self, window: WindowId, width: f64) {
        if !width.is_finite() {
            return;
        }
        let width = width.clamp(0.0, 600.0);
        let changed = {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return };
            let changed = (w.chrome_width - width).abs() > 0.5;
            w.chrome_width = width;
            changed
        };
        if changed {
            self.layout_window(window);
        }
    }

    /// The UI reports how much room it needs above the page (CSS pixels).
    pub fn set_chrome_height(&self, window: WindowId, height: f64) {
        if !height.is_finite() {
            return;
        }
        let height = height.clamp(0.0, 600.0);
        let changed = {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return };
            let changed = (w.chrome_height - height).abs() > 0.5;
            w.chrome_height = height;
            changed
        };
        if changed {
            self.layout_window(window);
        }
    }

    // ---------------------------------------------------------- fullscreen

    pub fn toggle_fullscreen(self: &Rc<Self>, window: WindowId) {
        let element = {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return };
            match w.fullscreen {
                Fullscreen::No => {
                    w.fullscreen = Fullscreen::User;
                    None
                }
                Fullscreen::User => {
                    w.fullscreen = Fullscreen::No;
                    None
                }
                Fullscreen::Element { tab, .. } => {
                    w.fullscreen = Fullscreen::No;
                    Some(tab)
                }
            }
        };
        if let Some(tab) = element {
            self.exit_element_fullscreen(tab);
        }
        self.apply_fullscreen(window);
    }

    /// A page element (such as a video) entered or left fullscreen.
    pub(super) fn element_fullscreen(self: &Rc<Self>, tab: TabId, full: bool) {
        let Some(window) = self.window_of(tab) else { return };
        {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return };
            w.fullscreen = match (w.fullscreen, full) {
                (Fullscreen::Element { tab: t, user }, true) if t == tab => Fullscreen::Element { tab, user },
                (state, true) => Fullscreen::Element { tab, user: state == Fullscreen::User },
                (Fullscreen::Element { tab: t, user }, false) if t == tab => {
                    if user {
                        Fullscreen::User
                    } else {
                        Fullscreen::No
                    }
                }
                (state, false) => state,
            };
        }
        self.apply_fullscreen(window);
    }

    fn exit_element_fullscreen(&self, tab: TabId) {
        if let Some(webview) = self.webview_of(tab) {
            let done = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
            let script = HSTRING::from("document.fullscreenElement && document.exitFullscreen()");
            // SAFETY: UI thread.
            let _ = unsafe { webview.ExecuteScript(&script, &done) };
        }
    }

    fn apply_fullscreen(self: &Rc<Self>, window: WindowId) {
        let full = self.state.borrow().windows.get(&window).is_some_and(|w| w.fullscreen != Fullscreen::No);
        if let Some(w) = self.app.get_window(&window.label()) {
            // Not resizable while full screen: that removes Tauri's strip
            // along the top, which would cover the page.
            let result = if full {
                w.set_resizable(false).and_then(|()| w.set_fullscreen(true))
            } else {
                w.set_fullscreen(false).and_then(|()| w.set_resizable(true))
            };
            if let Err(e) = result {
                log_error!("cannot change fullscreen: {e}");
            }
        }
        self.hide_overlay(window, true);
        self.layout_window(window);
        self.publish();
    }

    pub fn minimize(&self, window: WindowId) {
        if let Some(w) = self.app.get_window(&window.label()) {
            let _ = w.minimize();
        }
    }

    pub fn toggle_maximize(&self, window: WindowId) {
        if let Some(w) = self.app.get_window(&window.label()) {
            let _ = if w.is_maximized().unwrap_or(false) { w.unmaximize() } else { w.maximize() };
        }
    }

    /// Brings a window to the front.
    pub fn focus_window(&self, window: WindowId) {
        if let Some(w) = self.app.get_window(&window.label()) {
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    }

    /// The taskbar title follows the selected tab.
    pub(super) fn update_window_title(&self, window: WindowId) {
        let hwnd = self.state.borrow().windows.get(&window).and_then(|w| w.hwnd);
        let title = {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return };
            let tab = w.strip.active().and_then(|a| w.strip.get(a));
            let page = tab.map(|t| if t.title.is_empty() { t.url.as_str() } else { t.title.as_str() });
            let suffix = if w.private { "XIRO (Private)" } else { "XIRO" };
            let title = match page {
                Some(page) if !page.is_empty() => format!("{page} — {suffix}"),
                _ => suffix.to_string(),
            };
            if w.title == title {
                return;
            }
            w.title.clone_from(&title);
            title
        };
        if let Some(w) = self.app.get_window(&window.label()) {
            let _ = w.set_title(&title);
            // Under Wine, a new title while a tab was loading left the toolbar
            // blank except for the parts that changed afterwards.
            if let Some(hwnd) = hwnd {
                host::repaint(hwnd);
            }
        }
    }

    // ------------------------------------------------------------- session

    fn capture_window(&self, window: WindowId) -> Option<SavedWindow> {
        let s = self.state.borrow();
        let w = s.windows.get(&window)?;
        let mut saved = SavedWindow::capture(&w.strip);
        saved.profile.clone_from(&w.profile);
        saved.bounds = w.bounds;
        saved.maximized = w.maximized;
        Some(saved)
    }

    pub(super) fn save_session_if_dirty(&self) {
        if std::mem::take(&mut self.state.borrow_mut().session_dirty) {
            self.save_session_now();
        }
    }

    /// Writes the open windows of every profile that has one. A profile whose
    /// windows are all closed keeps the session saved when the last one closed.
    pub(super) fn save_session_now(&self) {
        let ids: Vec<WindowId> = self.state.borrow().windows.values().filter(|w| !w.private).map(|w| w.id).collect();
        let mut sessions: BTreeMap<String, Session> = BTreeMap::new();
        for id in ids {
            if let Some(saved) = self.capture_window(id) {
                sessions.entry(saved.profile.clone()).or_default().windows.push(saved);
            }
        }
        for (profile, session) in sessions {
            let data = self.stores.get(&profile);
            let written = serde_json::to_string(&session)
                .map_err(|e| e.to_string())
                .and_then(|text| data.store.set_meta("session", &text).map_err(|e| e.to_string()));
            if let Err(e) = written {
                log_error!("cannot save the session: {e}");
            }
        }
    }

    /// Opens the windows of the last used profile.
    pub fn open_startup(self: &Rc<Self>, urls: Vec<String>) {
        let profile = self.stores.registry().last_used.clone();
        self.start_profile(&profile, urls);
    }

    /// Opens a profile's windows the way its startup setting asks.
    pub(super) fn start_profile(self: &Rc<Self>, profile: &str, urls: Vec<String>) {
        let data = self.stores.get(profile);
        let settings = data.settings.borrow().clone();
        let first_start = self.state.borrow_mut().started.insert(profile.to_string());
        let crashed = first_start && data.store.meta("running").ok().flatten().is_some();
        if let Err(e) = data.store.set_meta("running", "1") {
            log_error!("cannot record the start: {e}");
        }
        let session: Session = data
            .store
            .meta("session")
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let restore = settings.startup == Startup::RestoreSession;
        let mut offer_restore = false;
        if crashed && !restore && !session.windows.is_empty() {
            let mut list = self.closed_list(profile);
            for window in &session.windows {
                list.push(ClosedEntry::Window { window: window.clone() });
            }
            self.save_closed_list(profile, &list);
            offer_restore = true;
        }
        let mut first = None;
        if restore {
            for saved in session.windows.into_iter().filter(|w| !w.tabs.is_empty()) {
                let id = self.new_window(WindowSpec {
                    profile: profile.to_string(),
                    bounds: saved.bounds,
                    maximized: saved.maximized,
                    tabs: WindowTabs::Restore(saved),
                    ..Default::default()
                });
                first.get_or_insert(id);
            }
        }
        match first {
            Some(window) => {
                for url in &urls {
                    self.open_input_in(window, url, false);
                }
            }
            None => {
                let pages = if !urls.is_empty() {
                    urls
                } else if settings.startup == Startup::Pages {
                    settings.startup_pages
                } else {
                    Vec::new()
                };
                let tabs = if pages.is_empty() { WindowTabs::NewTab } else { WindowTabs::Urls(pages) };
                first = Some(self.new_window(WindowSpec {
                    profile: profile.to_string(),
                    tabs,
                    ..Default::default()
                }));
            }
        }
        if offer_restore {
            if let Some(window) = first {
                self.toast(window, "XIRO didn't close properly. Press Ctrl+Shift+T to reopen your tabs.");
            }
        }
    }
}
