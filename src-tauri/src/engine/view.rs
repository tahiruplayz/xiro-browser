//! One WebView2 (in its own child window) for one web tab.

use std::{rc::Rc, time::Instant};

use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::Win32::System::Com::IStream;
use windows::core::{Interface, HSTRING};
use xiro_core::{
    profiles::Profiles,
    settings::Settings,
    tabs::{TabId, TabStatus},
};

use super::{events::PendingPopup, host::HostWindow, Engine, WindowId};
use crate::{log_error, log_info};

/// Web content must not reach XIRO's own origins.
///
/// Pages and the app share one WebView2 environment, so a site can otherwise post to
/// `http://ipc.localhost` — the channel the trusted interface uses to reach the
/// engine — and read the answer. It is refused twice, on purpose:
///
/// * at the script layer, so `fetch`, `XMLHttpRequest`, `sendBeacon` and `WebSocket`
///   to those origins fail the way a blocked request fails. This is what the
///   self-test measures, and it is the layer a page can actually read from.
/// * at the network layer, where a matching request is answered 403 before it reaches
///   the app. Requests a page makes without script (`<img>`, forms) stop here too.
///
/// Neither is a CORS trick: the app's handler is never asked for a response that a
/// page can use.
const REFUSE_INTERNAL: &str = r#"
(() => {
  try {
    const internal = (value) => {
      try {
        const text = String(value === undefined || value === null ? '' : (value.url || value));
        return text.indexOf('ipc.localhost') >= 0 || text.indexOf('tauri.localhost') >= 0;
      } catch (e) { return false; }
    };
    const fail = () => Promise.reject(new TypeError('Failed to fetch'));
    if (window.fetch) {
      const original = window.fetch;
      window.fetch = function (input, init) {
        if (internal(input)) { return fail(); }
        return original.call(this, input, init);
      };
    }
    if (window.XMLHttpRequest) {
      const open = XMLHttpRequest.prototype.open;
      const send = XMLHttpRequest.prototype.send;
      XMLHttpRequest.prototype.open = function (method, url) {
        this.__xiroInternal = internal(url);
        return open.call(this, method, url);
      };
      XMLHttpRequest.prototype.send = function () {
        if (this.__xiroInternal) {
          const self = this;
          setTimeout(function () {
            try {
              const event = new Event('error');
              self.dispatchEvent(event);
              if (typeof self.onerror === 'function') { self.onerror(event); }
            } catch (e) {}
          }, 0);
          return undefined;
        }
        return send.apply(this, arguments);
      };
    }
    if (navigator.sendBeacon) {
      const beacon = navigator.sendBeacon.bind(navigator);
      navigator.sendBeacon = function (url, data) {
        return internal(url) ? false : beacon(url, data);
      };
    }
    if (window.WebSocket) {
      const Original = window.WebSocket;
      const Guarded = function (url, protocols) {
        if (internal(url)) { throw new DOMException('blocked', 'SecurityError'); }
        return protocols === undefined ? new Original(url) : new Original(url, protocols);
      };
      Guarded.prototype = Original.prototype;
      window.WebSocket = Guarded;
    }
  } catch (e) {}
})();
"#;

fn block_internal_origins(webview: &ICoreWebView2, env: &ICoreWebView2Environment) {
    // Script layer: the page's own requests fail immediately.
    let script = HSTRING::from(REFUSE_INTERNAL);
    let mut token = 0i64;
    let added = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_hr, _id| Ok(())));
    // SAFETY: UI thread, a live webview, and the script outlives the call.
    if let Err(e) = unsafe { webview.AddScriptToExecuteOnDocumentCreated(&script, &added) } {
        log_error!("cannot refuse the app's origins from page scripts: {e}");
    }

    // Network layer: anything else that slips through is answered here.
    const INTERNAL: [&str; 3] = [
        "http://ipc.localhost/*",
        "http://tauri.localhost/*",
        "ipc://*",
    ];
    for filter in INTERNAL {
        let filter = HSTRING::from(filter);
        // SAFETY: UI thread, a live webview, and the filter outlives the call.
        if let Err(e) = unsafe {
            webview.AddWebResourceRequestedFilter(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
        } {
            log_error!("cannot filter an internal origin from web content: {e}");
        }
    }
    let env = env.clone();
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_sender, args| {
        let Some(args) = args else { return Ok(()) };
        // SAFETY: the event arguments are live for the duration of this call.
        let mut raw = windows::core::PWSTR::null();
        if let Err(e) = unsafe { args.Request()?.Uri(&mut raw) } {
            log_error!("cannot read the address of a request: {e}");
            return Ok(());
        }
        let uri = take_pwstr(raw).to_ascii_lowercase();
        if !uri.contains("ipc.localhost") && !uri.contains("tauri.localhost") {
            return Ok(());
        }
        let reason = HSTRING::from("Forbidden");
        let headers = HSTRING::from("Content-Type: text/plain");
        // SAFETY: building the refusal for a request that never reaches the app.
        match unsafe { env.CreateWebResourceResponse(None::<&IStream>, 403, &reason, &headers) } {
            Ok(response) => match unsafe { args.SetResponse(&response) } {
                // The address is not logged: it can carry what a page asked for.
                Ok(()) => log_info!("refused a request to the app's own origin"),
                Err(e) => log_error!("cannot refuse a request to the app's origin: {e}"),
            },
            Err(e) => log_error!("cannot build the refusal for the app's origin: {e}"),
        }
        Ok(())
    }));
    // SAFETY: attaching an event handler to a live webview on its own thread.
    if let Err(e) = unsafe { webview.add_WebResourceRequested(&handler, &mut token) } {
        log_error!("cannot watch requests from web content: {e}");
    }
}

pub(super) struct View {
    pub window: WindowId,
    pub host: HostWindow,
    pub controller: Option<ICoreWebView2Controller>,
    pub webview: Option<ICoreWebView2>,
    pub navigate_when_ready: Option<String>,
    pub popup: Option<PendingPopup>,
    /// Id of the latest allowed top-level navigation.
    pub navigation_id: u64,
    /// Navigation the user stopped. WebView2 reports it as a failed
    /// connection, which must not be shown as an error.
    pub stopped_navigation: Option<u64>,
    /// HTTPS-only: the `http:` address the current navigation was upgraded from.
    pub upgraded_from: Option<String>,
    /// The next recorded visit was typed by the user.
    pub typed: bool,
    pub hidden_since: Option<Instant>,
    pub low_memory: bool,
    pub suspended: bool,
    /// A document has been committed (a popup that only downloads never does).
    pub committed: bool,
    /// The navigation that last brought a document.
    pub content_id: u64,
    /// The tab status of the document the WebView shows. It is put back when
    /// a navigation brings no new document and after an internal page.
    pub document_status: TabStatus,
    /// Find-in-page events are already subscribed.
    pub find_subscribed: bool,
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

impl Engine {
    /// Creates the WebView for a tab that shows a web page and has none yet.
    /// Does nothing for internal pages or before the window exists.
    pub(super) fn ensure_view(self: &Rc<Self>, id: TabId, popup: Option<PendingPopup>) {
        let (parent, window, url) = {
            let s = self.state.borrow();
            if s.views.contains_key(&id) {
                return;
            }
            let Some(window) = s.window_of(id).and_then(|w| s.windows.get(&w)) else { return };
            let Some(tab) = window.strip.get(id) else { return };
            if popup.is_none() && xiro_core::internal::InternalPage::parse(&tab.url).is_some() {
                return;
            }
            let Some(parent) = window.hwnd else { return };
            (parent, window.id, tab.url.clone())
        };
        let host = match HostWindow::create_tab(parent, self.is_dark(window)) {
            Ok(host) => host,
            Err(e) => {
                self.view_failed(id, &format!("could not create window: {e}"));
                return;
            }
        };
        let navigate = (popup.is_none()).then_some(url);
        let view = View {
            window,
            host,
            controller: None,
            webview: None,
            navigate_when_ready: navigate,
            popup,
            navigation_id: 0,
            stopped_navigation: None,
            upgraded_from: None,
            typed: false,
            hidden_since: None,
            low_memory: false,
            suspended: false,
            committed: false,
            content_id: 0,
            document_status: TabStatus::Ok,
            find_subscribed: false,
        };
        self.state.borrow_mut().views.insert(id, view);
        self.update_tab(id, |t| t.asleep = false);
        self.create_controller(id);
    }

    /// Starts controller creation. Before the environment exists this is a
    /// no-op; `on_environment` calls it again.
    pub(super) fn create_controller(self: &Rc<Self>, id: TabId) {
        let (env, host, generation) = {
            let s = self.state.borrow();
            let Some(env) = s.env.clone() else { return };
            let Some(view) = s.views.get(&id) else { return };
            (env, view.host.hwnd(), s.generation)
        };
        let Some((profile, private)) = self.profile_of_tab(id) else { return };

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
                apply_profile(&options, &profile, private)?;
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

        let Some((profile, _)) = self.profile_of_tab(id) else { return };
        let settings = self.stores.get(&profile).settings.borrow().clone();
        let setup = || -> windows::core::Result<ICoreWebView2> {
            // SAFETY: UI thread, controller just created.
            let webview = unsafe { controller.CoreWebView2()? };
            if let Some(env) = self.environment() {
                block_internal_origins(&webview, &env);
            }
            configure(&webview)?;
            apply_settings(&webview, &settings);
            self.attach_events(id, generation, &controller, &webview)?;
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
        if self.state.borrow().tab(id).is_some_and(|t| t.muted) {
            self.set_muted(id, true);
        }
        self.layout_tab(id);
        if let Some(window) = self.window_of(id) {
            self.apply_visibility(window);
        }
        if let Some(popup) = popup {
            popup.complete(Some(&webview));
        }
        if let Some(url) = navigate {
            // SAFETY: UI thread; `url` outlives the call.
            if let Err(e) = unsafe { webview.Navigate(&HSTRING::from(url.as_str())) } {
                self.view_failed(id, &format!("navigation failed: {e}"));
                return;
            }
        }
        if let Some(window) = self.window_of(id) {
            let focused = self.state.borrow().windows.get(&window).and_then(|w| w.strip.active()) == Some(id);
            if focused {
                self.focus_window_content(window);
            }
        }
    }

    pub(super) fn view_failed(self: &Rc<Self>, id: TabId, message: &str) {
        log_error!("tab {}: {message}", id.0);
        let code = message.to_string();
        self.update_tab(id, |t| {
            t.loading = false;
            t.status = TabStatus::Error { code };
        });
    }

    /// Closes a tab's WebView but keeps the tab (memory saver, crash recovery).
    pub(super) fn discard_view(self: &Rc<Self>, id: TabId) {
        let view = self.state.borrow_mut().views.remove(&id);
        let Some(view) = view else { return };
        log_info!("tab {}: put to sleep", id.0);
        drop(view);
        self.update_tab(id, |t| {
            t.asleep = true;
            t.loading = false;
            t.audible = false;
            t.can_go_back = false;
            t.can_go_forward = false;
        });
        self.update_history_buttons(id);
    }

    pub(super) fn webview_of(&self, id: TabId) -> Option<ICoreWebView2> {
        self.state.borrow().views.get(&id).and_then(|v| v.webview.clone())
    }

    pub(super) fn controller_of(&self, id: TabId) -> Option<ICoreWebView2Controller> {
        self.state.borrow().views.get(&id).and_then(|v| v.controller.clone())
    }

    /// Applies changed settings to every live WebView of a profile.
    pub(super) fn reapply_settings(&self, profile: &str) {
        let settings = self.stores.get(profile).settings.borrow().clone();
        let webviews: Vec<ICoreWebView2> = {
            let s = self.state.borrow();
            s.views
                .values()
                .filter(|v| s.windows.get(&v.window).is_some_and(|w| w.profile == profile))
                .filter_map(|v| v.webview.clone())
                .collect()
        };
        for webview in webviews {
            apply_settings(&webview, &settings);
        }
        let windows: Vec<WindowId> =
            self.state.borrow().windows.values().filter(|w| w.profile == profile).map(|w| w.id).collect();
        for window in windows {
            self.recolor(window);
        }
    }
}

/// Which WebView2 profile a controller uses.
pub(super) fn apply_profile(
    options: &ICoreWebView2ControllerOptions,
    profile: &str,
    private: bool,
) -> windows::core::Result<()> {
    let mut name = Profiles::webview_name(profile);
    if private {
        // A separate in-memory profile: nothing is shared with normal tabs and
        // nothing is written to disk.
        name = format!("{name}-private");
        // SAFETY: UI thread, fresh options object.
        unsafe { options.SetIsInPrivateModeEnabled(true)? };
    }
    unsafe { options.SetProfileName(&HSTRING::from(name)) }
}

/// Settings every web WebView gets, whatever the user chose.
fn configure(webview: &ICoreWebView2) -> windows::core::Result<()> {
    // SAFETY: UI thread.
    unsafe {
        let settings = webview.Settings()?;
        settings.SetIsScriptEnabled(true)?;
        // Web content gets no channel into the host application.
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(true)?;
        settings.SetAreDevToolsEnabled(true)?;
        settings.SetAreDefaultContextMenusEnabled(true)?;
        settings.SetIsStatusBarEnabled(true)?;
        settings.SetIsZoomControlEnabled(true)?;
        settings.SetIsBuiltInErrorPageEnabled(true)?;
        if let Ok(settings3) = settings.cast::<ICoreWebView2Settings3>() {
            settings3.SetAreBrowserAcceleratorKeysEnabled(true)?;
        }
    }
    Ok(())
}

/// The user's privacy and appearance choices. Each needs a newer interface and
/// is skipped quietly where the runtime lacks it.
pub(super) fn apply_settings(webview: &ICoreWebView2, settings: &Settings) {
    use xiro_core::settings::{ColorScheme, TrackingPrevention};
    let report = |what: &str, result: windows::core::Result<()>| {
        if let Err(e) = result {
            log_error!("cannot apply {what}: {e}");
        }
    };
    // SAFETY: UI thread.
    unsafe {
        if let Ok(s) = webview.Settings() {
            if let Ok(s4) = s.cast::<ICoreWebView2Settings4>() {
                report("password saving", s4.SetIsPasswordAutosaveEnabled(settings.save_passwords));
                report("autofill", s4.SetIsGeneralAutofillEnabled(settings.autofill));
            }
            if let Ok(s8) = s.cast::<ICoreWebView2Settings8>() {
                report("SmartScreen", s8.SetIsReputationCheckingRequired(settings.smartscreen));
            }
        }
        let Ok(profile) = webview.cast::<ICoreWebView2_13>().and_then(|w| w.Profile()) else { return };
        let scheme = match settings.color_scheme {
            ColorScheme::System => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
            ColorScheme::Light => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
            ColorScheme::Dark => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
        };
        report("colour scheme", profile.SetPreferredColorScheme(scheme));
        if let Ok(p3) = profile.cast::<ICoreWebView2Profile3>() {
            let level = match settings.tracking_prevention {
                TrackingPrevention::Off => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE,
                TrackingPrevention::Basic => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BASIC,
                TrackingPrevention::Balanced => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BALANCED,
                TrackingPrevention::Strict => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT,
            };
            report("tracking prevention", p3.SetPreferredTrackingPreventionLevel(level));
        }
        if !settings.download_dir.is_empty() {
            report("download folder", profile.SetDefaultDownloadFolderPath(&HSTRING::from(settings.download_dir.as_str())));
        }
    }
}

impl Engine {
    /// The live web page engines of one profile, used by the importer to write
    /// cookies into that profile's own jar.
    pub fn live_views(&self, profile: &str) -> Vec<ICoreWebView2> {
        let state = self.state.borrow();
        state
            .views
            .values()
            .filter(|view| {
                state
                    .windows
                    .get(&view.window)
                    .is_some_and(|window| window.profile == profile && !window.private)
            })
            .filter_map(|view| view.webview.clone())
            .collect()
    }
}
