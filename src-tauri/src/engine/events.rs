//! Event handlers for one tab's WebView.

use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    rc::{Rc, Weak},
};

use base64::Engine as _;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{Interface, BOOL, PWSTR},
    Win32::{
        System::Com::IStream,
        UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyState, VK_CONTROL, VK_MBUTTON, VK_MENU, VK_SHIFT},
    },
};
use xiro_core::{
    permissions::host_of,
    policy::{self, Decision},
    shortcuts::{self, Shortcut},
    tabs::{NewTab, TabId, TabStatus},
};

use super::{dispatcher, Engine, Showing};
use crate::{log_error, log_info};

/// Largest icon kept (PNG bytes).
const MAX_ICON_BYTES: usize = 48 * 1024;

/// A `window.open` / `target=_blank` request waiting for its new WebView.
/// Dropping it without completing tells the page the popup was not opened.
pub(super) struct PendingPopup {
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
    done: bool,
}

impl PendingPopup {
    pub(super) fn complete(mut self, webview: Option<&ICoreWebView2>) {
        self.finish(webview);
    }

    fn finish(&mut self, webview: Option<&ICoreWebView2>) {
        if std::mem::replace(&mut self.done, true) {
            return;
        }
        // SAFETY: UI thread; `webview` belongs to the same environment.
        unsafe {
            if let Some(webview) = webview {
                if let Err(e) = self.args.SetNewWindow(webview) {
                    log_error!("could not hand popup to new tab: {e}");
                }
            }
            let _ = self.args.SetHandled(true);
            let _ = self.deferral.Complete();
        }
    }
}

impl Drop for PendingPopup {
    fn drop(&mut self) {
        self.finish(None);
    }
}

/// Runs a handler body without letting a panic unwind into COM (which would
/// abort the process).
pub(super) fn guard(event: &str, body: impl FnOnce() -> windows::core::Result<()>) -> windows::core::Result<()> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => {
            log_error!("{event} handler failed: {e}");
            Ok(())
        }
        Err(_) => {
            log_error!("{event} handler panicked");
            Ok(())
        }
    }
}

pub(super) fn string_from(f: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> windows::core::Result<String> {
    let mut value = PWSTR::null();
    f(&mut value)?;
    Ok(take_pwstr(value))
}

pub(super) fn flag(f: impl FnOnce(*mut BOOL) -> windows::core::Result<()>) -> windows::core::Result<bool> {
    let mut value = BOOL::default();
    f(&mut value)?;
    Ok(value.as_bool())
}

fn read_stream(stream: &IStream, limit: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let mut read = 0u32;
        // SAFETY: the buffer is `chunk.len()` bytes long.
        let result = unsafe { stream.Read(chunk.as_mut_ptr().cast(), chunk.len() as u32, Some(&mut read)) };
        if result.is_err() {
            return None;
        }
        out.extend_from_slice(&chunk[..read as usize]);
        if out.len() > limit {
            return None;
        }
        if read == 0 {
            return Some(out);
        }
    }
}

impl Engine {
    pub(super) fn attach_events(
        self: &Rc<Self>,
        id: TabId,
        generation: u32,
        controller: &ICoreWebView2Controller,
        webview: &ICoreWebView2,
    ) -> windows::core::Result<()> {
        let weak = Rc::downgrade(self);
        let mut token = 0i64;

        // SAFETY (all registrations): UI thread; WebView2 keeps the handlers
        // alive until the controller is closed, which also unregisters them.
        unsafe {
            let w = weak.clone();
            webview.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |webview, args| {
                    guard("NavigationStarting", || on_navigation_starting(&w, id, webview, args))
                })),
                &mut token,
            )?;

            let w = weak.clone();
            webview.add_SourceChanged(
                &SourceChangedEventHandler::create(Box::new(move |webview, args| {
                    guard("SourceChanged", || on_source_changed(&w, id, webview, args))
                })),
                &mut token,
            )?;

            let w = weak.clone();
            webview.add_ContentLoading(
                &ContentLoadingEventHandler::create(Box::new(move |_, args| {
                    guard("ContentLoading", || {
                        if let Some(engine) = w.upgrade() {
                            let mut navigation_id = 0u64;
                            if let Some(args) = &args {
                                args.NavigationId(&mut navigation_id)?;
                            }
                            if let Some(view) = engine.state.borrow_mut().views.get_mut(&id) {
                                view.committed = true;
                                view.content_id = navigation_id;
                                view.document_status = TabStatus::Ok;
                            }
                            engine.state.borrow_mut().close_if_download.remove(&id);
                        }
                        Ok(())
                    })
                })),
                &mut token,
            )?;

            let w = weak.clone();
            webview.add_HistoryChanged(
                &HistoryChangedEventHandler::create(Box::new(move |_, _| {
                    guard("HistoryChanged", || {
                        if let Some(engine) = w.upgrade() {
                            engine.update_history_buttons(id);
                        }
                        Ok(())
                    })
                })),
                &mut token,
            )?;

            let w = weak.clone();
            webview.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |webview, args| {
                    guard("NavigationCompleted", || on_navigation_completed(&w, id, webview, args))
                })),
                &mut token,
            )?;

            let w = weak.clone();
            webview.add_DocumentTitleChanged(
                &DocumentTitleChangedEventHandler::create(Box::new(move |webview, _| {
                    guard("DocumentTitleChanged", || {
                        let (Some(engine), Some(webview)) = (w.upgrade(), webview) else { return Ok(()) };
                        if engine.showing(id) != Showing::Web {
                            return Ok(());
                        }
                        let title = string_from(|p| webview.DocumentTitle(p))?;
                        engine.update_tab(id, |t| t.title = title);
                        engine.record_title(id);
                        Ok(())
                    })
                })),
                &mut token,
            )?;

            let w = weak.clone();
            webview.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                    guard("NewWindowRequested", || on_new_window(&w, id, args))
                })),
                &mut token,
            )?;

            let w = weak.clone();
            webview.add_WindowCloseRequested(
                &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                    guard("WindowCloseRequested", || {
                        let w = w.clone();
                        // Closing a WebView inside its own event is not allowed.
                        dispatcher::defer(move || {
                            if let Some(engine) = w.upgrade() {
                                engine.close_tab(id);
                            }
                        });
                        Ok(())
                    })
                })),
                &mut token,
            )?;

            let w = weak.clone();
            webview.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    guard("ProcessFailed", || on_process_failed(&w, id, generation, args))
                })),
                &mut token,
            )?;

            // The default action, Edge's warning page, is left in place.
            if let Ok(w14) = webview.cast::<ICoreWebView2_14>() {
                let w = weak.clone();
                w14.add_ServerCertificateErrorDetected(
                    &ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, args| {
                        guard("ServerCertificateErrorDetected", || {
                            let (Some(engine), Some(args)) = (w.upgrade(), args) else { return Ok(()) };
                            let url = string_from(|p| args.RequestUri(p))?;
                            if let Some(host) = host_of(&url) {
                                engine.state.borrow_mut().certificate_errors.insert(host);
                            }
                            Ok(())
                        })
                    })),
                    &mut token,
                )?;
            }

            let w = weak.clone();
            webview.add_PermissionRequested(
                &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                    guard("PermissionRequested", || {
                        if let (Some(engine), Some(args)) = (w.upgrade(), args) {
                            engine.on_permission(id, args)?;
                        }
                        Ok(())
                    })
                })),
                &mut token,
            )?;

            let w = weak.clone();
            webview.add_ContainsFullScreenElementChanged(
                &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |webview, _| {
                    guard("ContainsFullScreenElementChanged", || {
                        let (Some(engine), Some(webview)) = (w.upgrade(), webview) else { return Ok(()) };
                        let full = flag(|p| webview.ContainsFullScreenElement(p))?;
                        let w = w.clone();
                        dispatcher::defer(move || {
                            if let Some(engine) = w.upgrade() {
                                engine.element_fullscreen(id, full);
                            }
                        });
                        drop(engine);
                        Ok(())
                    })
                })),
                &mut token,
            )?;

            let w = weak.clone();
            controller.add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                    guard("AcceleratorKeyPressed", || on_accelerator(&w, id, args))
                })),
                &mut token,
            )?;

            let w = weak.clone();
            controller.add_ZoomFactorChanged(
                &ZoomFactorChangedEventHandler::create(Box::new(move |controller, _| {
                    guard("ZoomFactorChanged", || {
                        let (Some(engine), Some(controller)) = (w.upgrade(), controller) else { return Ok(()) };
                        let mut factor = 1.0;
                        controller.ZoomFactor(&mut factor)?;
                        if engine.showing(id) == Showing::Web {
                            engine.remember_zoom(id, factor);
                        }
                        Ok(())
                    })
                })),
                &mut token,
            )?;

            let w = weak.clone();
            controller.add_GotFocus(
                &FocusChangedEventHandler::create(Box::new(move |_, _| {
                    guard("GotFocus", || {
                        if let Some(engine) = w.upgrade() {
                            if let Some(window) = engine.window_of(id) {
                                engine.hide_overlay(window, true);
                            }
                        }
                        Ok(())
                    })
                })),
                &mut token,
            )?;

            // Newer interfaces; each feature is skipped where unavailable.
            if let Ok(webview4) = webview.cast::<ICoreWebView2_4>() {
                let w = weak.clone();
                webview4.add_DownloadStarting(
                    &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                        guard("DownloadStarting", || {
                            if let (Some(engine), Some(args)) = (w.upgrade(), args) {
                                engine.on_download_starting(id, args)?;
                            }
                            Ok(())
                        })
                    })),
                    &mut token,
                )?;
            } else {
                log_error!("downloads cannot be managed by this runtime");
            }

            if let Ok(webview8) = webview.cast::<ICoreWebView2_8>() {
                let w = weak.clone();
                webview8.add_IsDocumentPlayingAudioChanged(
                    &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |webview, _| {
                        guard("IsDocumentPlayingAudioChanged", || {
                            let (Some(engine), Some(webview)) = (w.upgrade(), webview) else { return Ok(()) };
                            let audible = flag(|p| webview.cast::<ICoreWebView2_8>()?.IsDocumentPlayingAudio(p))?;
                            engine.update_tab(id, |t| t.audible = audible);
                            Ok(())
                        })
                    })),
                    &mut token,
                )?;
                let w = weak.clone();
                webview8.add_IsMutedChanged(
                    &IsMutedChangedEventHandler::create(Box::new(move |webview, _| {
                        guard("IsMutedChanged", || {
                            let (Some(engine), Some(webview)) = (w.upgrade(), webview) else { return Ok(()) };
                            let muted = flag(|p| webview.cast::<ICoreWebView2_8>()?.IsMuted(p))?;
                            engine.update_tab(id, |t| t.muted = muted);
                            Ok(())
                        })
                    })),
                    &mut token,
                )?;
            }

            if let Ok(webview11) = webview.cast::<ICoreWebView2_11>() {
                let w = weak.clone();
                webview11.add_ContextMenuRequested(
                    &ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
                        guard("ContextMenuRequested", || {
                            if let (Some(engine), Some(args)) = (w.upgrade(), args) {
                                engine.extend_context_menu(id, &args)?;
                            }
                            Ok(())
                        })
                    })),
                    &mut token,
                )?;
            }

            if let Ok(webview15) = webview.cast::<ICoreWebView2_15>() {
                let w = weak.clone();
                webview15.add_FaviconChanged(
                    &FaviconChangedEventHandler::create(Box::new(move |webview, _| {
                        guard("FaviconChanged", || {
                            let (Some(engine), Some(webview)) = (w.upgrade(), webview) else { return Ok(()) };
                            engine.fetch_favicon(id, &webview)
                        })
                    })),
                    &mut token,
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn showing(&self, id: TabId) -> Showing {
        self.state.borrow().extras.get(&id).map_or(Showing::Web, |e| e.showing)
    }

    fn fetch_favicon(self: &Rc<Self>, id: TabId, webview: &ICoreWebView2) -> windows::core::Result<()> {
        let webview15: ICoreWebView2_15 = webview.cast()?;
        // SAFETY: UI thread.
        let uri = string_from(|p| unsafe { webview15.FaviconUri(p) })?;
        if uri.is_empty() {
            self.update_tab(id, |t| t.favicon = None);
            return Ok(());
        }
        let page = string_from(|p| unsafe { webview.Source(p) })?;
        let weak = Rc::downgrade(self);
        let done = GetFaviconCompletedHandler::create(Box::new(move |result, stream: Option<IStream>| {
            guard("GetFavicon", || {
                result?;
                let (Some(engine), Some(stream)) = (weak.upgrade(), stream) else { return Ok(()) };
                let Some(bytes) = read_stream(&stream, MAX_ICON_BYTES).filter(|b| !b.is_empty()) else {
                    return Ok(());
                };
                let icon =
                    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
                engine.set_favicon(id, &page, icon);
                Ok(())
            })
        }));
        // SAFETY: UI thread.
        unsafe { webview15.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &done) }
    }

    fn set_favicon(self: &Rc<Self>, id: TabId, page: &str, icon: String) {
        // The page may have changed since the icon was requested.
        let current = self.state.borrow().tab(id).map(|t| t.url.clone());
        let Some(host) = host_of(page) else { return };
        if current.as_deref().and_then(host_of).as_deref() != Some(host.as_str()) {
            return;
        }
        if let Some((profile, false)) = self.profile_of_tab(id) {
            if let Err(e) = self.stores.get(&profile).store.set_favicon(&host, &icon, super::now_ms()) {
                log_error!("cannot cache the icon: {e}");
            }
        }
        self.update_tab(id, |t| t.favicon = Some(icon));
    }

    /// Opens the tab a page asked for, keeping `window.opener`.
    fn open_popup(self: &Rc<Self>, opener: TabId, popup: PendingPopup, background: bool) {
        // Dropping `popup` reports failure to the page.
        let Some(window) = self.window_of(opener) else { return };
        let id = self.state.borrow_mut().new_tab_id();
        {
            let mut s = self.state.borrow_mut();
            let Some(private) = s.tab(opener).map(|t| t.private) else { return };
            let Some(w) = s.windows.get_mut(&window) else { return };
            let spec = NewTab { url: "about:blank".into(), private, opener: Some(opener), ..Default::default() };
            w.strip.open_with_id(id, spec, !background);
            s.close_if_download.insert(id);
        }
        if !background {
            self.hide_overlay(window, true);
            self.show_active(window);
        }
        self.ensure_view(id, Some(popup));
        self.show_active(window);
        self.publish();
    }

    fn set_document_status(&self, id: TabId, status: TabStatus) {
        if let Some(view) = self.state.borrow_mut().views.get_mut(&id) {
            view.document_status = status;
        }
    }

    /// Shows the status of the document in the tab's WebView again, after a
    /// navigation that brought no new one or after an internal page.
    pub(super) fn restore_document_status(self: &Rc<Self>, id: TabId) {
        if self.showing(id) != Showing::Web {
            return;
        }
        let Some(status) = self.state.borrow().views.get(&id).map(|v| v.document_status.clone()) else {
            return;
        };
        self.update_tab(id, |t| {
            if let TabStatus::Insecure { url } = &status {
                t.url = url.clone();
                t.title = "Connection is not secure".into();
            }
            t.status = status;
        });
        if let Some(window) = self.window_of(id) {
            self.show_active(window);
        }
    }

    /// Replaces a failed HTTPS-only upgrade by a warning.
    fn show_insecure(self: &Rc<Self>, id: TabId, url: String) {
        self.log_navigation(id, "the secure connection failed");
        self.set_document_status(id, TabStatus::Insecure { url });
        self.update_tab(id, |t| t.loading = false);
        self.restore_document_status(id);
    }

    /// Marks a page whose certificate was rejected, so that it never gets a
    /// padlock, even after the user chose to continue.
    fn refresh_trust(self: &Rc<Self>, id: TabId) {
        let untrusted = {
            let s = self.state.borrow();
            let Some(tab) = s.tab(id) else { return };
            matches!(&tab.status, TabStatus::Error { code } if is_certificate_error(code))
                || (tab.url.starts_with("https:")
                    && host_of(&tab.url).is_some_and(|h| s.certificate_errors.contains(&h)))
        };
        self.update_tab(id, |t| t.untrusted = untrusted);
    }

    fn log_navigation(&self, id: TabId, what: &str) {
        // Never log URLs; they can contain private data.
        log_info!("tab {}: {what}", id.0);
    }

    /// Whether HTTPS-only mode applies to `url` in this tab.
    fn https_only_target(&self, id: TabId, url: &str) -> Option<String> {
        let (profile, _) = self.profile_of_tab(id)?;
        if !self.stores.get(&profile).settings.borrow().https_only {
            return None;
        }
        let secure = policy::https_upgrade(url)?;
        let allowed = host_of(url).is_some_and(|h| self.state.borrow().insecure_allowed.contains(&h));
        (!allowed).then_some(secure)
    }
}

/// The address bar is deliberately *not* updated here: until a page-initiated
/// navigation commits, the old document is still on screen, and showing the new
/// URL over it would allow address spoofing. `SourceChanged` updates it.
fn on_navigation_starting(
    weak: &Weak<Engine>,
    id: TabId,
    webview: Option<ICoreWebView2>,
    args: Option<ICoreWebView2NavigationStartingEventArgs>,
) -> windows::core::Result<()> {
    let (Some(engine), Some(webview), Some(args)) = (weak.upgrade(), webview, args) else {
        return Ok(());
    };
    // SAFETY: UI thread, args valid for the duration of the event.
    let url = string_from(|p| unsafe { args.Uri(p) })?;
    if let Decision::Block { reason } = policy::content_navigation(&url) {
        engine.log_navigation(id, &format!("blocked navigation ({reason})"));
        // SAFETY: UI thread.
        unsafe { args.SetCancel(true)? };
        if engine.showing(id) == Showing::Web {
            let committed = string_from(|p| unsafe { webview.Source(p) })?;
            engine.update_tab(id, |t| t.url = committed);
        }
        return Ok(());
    }
    let mut navigation_id = 0u64;
    // SAFETY: UI thread.
    unsafe { args.NavigationId(&mut navigation_id)? };
    let redirected = flag(|p| unsafe { args.IsRedirected(p) })?;

    if let Some(secure) = engine.https_only_target(id, &url) {
        // SAFETY: UI thread.
        unsafe { args.SetCancel(true)? };
        // A redirect from the secure page back to the same insecure one would
        // loop: treat it as a failed upgrade.
        let looped = redirected
            && engine.state.borrow().views.get(&id).and_then(|v| v.upgraded_from.clone()).as_deref() == Some(&url);
        if looped {
            let weak = weak.clone();
            dispatcher::defer(move || {
                if let Some(engine) = weak.upgrade() {
                    engine.show_insecure(id, url);
                }
            });
            return Ok(());
        }
        if let Some(view) = engine.state.borrow_mut().views.get_mut(&id) {
            view.upgraded_from = Some(url);
        }
        let weak = weak.clone();
        dispatcher::defer(move || {
            let Some(engine) = weak.upgrade() else { return };
            if let Some(webview) = engine.webview_of(id) {
                // SAFETY: UI thread.
                if let Err(e) = unsafe { webview.Navigate(&windows::core::HSTRING::from(secure)) } {
                    log_error!("tab {}: cannot upgrade to HTTPS: {e}", id.0);
                }
            }
        });
        return Ok(());
    }

    if let Some(view) = engine.state.borrow_mut().views.get_mut(&id) {
        view.navigation_id = navigation_id;
        let ours = view.upgraded_from.as_deref().and_then(policy::https_upgrade).as_deref() == Some(url.as_str());
        if !redirected && !ours {
            view.upgraded_from = None;
        }
    }
    engine.cancel_prompts_for(id);
    let had_error = engine.state.borrow().tab(id).is_some_and(|t| t.status != TabStatus::Ok);
    engine.update_tab(id, |t| {
        t.loading = true;
        t.status = TabStatus::Ok;
    });
    if had_error {
        if let Some(window) = engine.window_of(id) {
            engine.show_active(window);
        }
    }
    Ok(())
}

fn on_source_changed(
    weak: &Weak<Engine>,
    id: TabId,
    webview: Option<ICoreWebView2>,
    args: Option<ICoreWebView2SourceChangedEventArgs>,
) -> windows::core::Result<()> {
    let (Some(engine), Some(webview)) = (weak.upgrade(), webview) else { return Ok(()) };
    if engine.showing(id) != Showing::Web {
        return Ok(());
    }
    let url = string_from(|p| unsafe { webview.Source(p) })?;
    let new_document = match &args {
        Some(args) => flag(|p| unsafe { args.IsNewDocument(p) })?,
        None => true,
    };
    engine.update_tab(id, |t| t.url = url.clone());
    engine.refresh_trust(id);
    if new_document {
        engine.apply_site_data(id, &url);
    } else {
        engine.record_visit(id);
    }
    Ok(())
}

fn on_navigation_completed(
    weak: &Weak<Engine>,
    id: TabId,
    webview: Option<ICoreWebView2>,
    args: Option<ICoreWebView2NavigationCompletedEventArgs>,
) -> windows::core::Result<()> {
    let (Some(engine), Some(webview), Some(args)) = (weak.upgrade(), webview, args) else {
        return Ok(());
    };
    let mut navigation_id = 0u64;
    // SAFETY: UI thread.
    unsafe { args.NavigationId(&mut navigation_id)? };
    let (current, stopped, upgraded_from, loaded) = {
        let mut state = engine.state.borrow_mut();
        match state.views.get_mut(&id) {
            Some(v) if v.navigation_id == navigation_id => (
                true,
                v.stopped_navigation == Some(navigation_id),
                v.upgraded_from.take(),
                v.content_id == navigation_id,
            ),
            _ => (false, false, None, false),
        }
    };
    if !current {
        return Ok(()); // superseded or blocked navigation
    }
    let success = flag(|p| unsafe { args.IsSuccess(p) })?;
    let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
    unsafe { args.WebErrorStatus(&mut status)? };
    // A server response (even 404/500) renders its own page; that is not a
    // browser-level failure.
    let mut http_status = 0i32;
    if let Ok(args2) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
        let _ = unsafe { args2.HttpStatusCode(&mut http_status) };
    }
    let failed = !success && http_status == 0 && status != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED && !stopped;
    // An error page is a document; a download or Stop leaves the old one.
    if failed && loaded {
        engine.set_document_status(id, TabStatus::Error { code: error_name(status).to_string() });
    }
    // An unknown name or being offline would fail the same way over HTTP, so
    // those show the browser's error instead of the insecure-site warning.
    let http_would_help = !matches!(
        status,
        COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED | COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED
    );
    if failed && http_would_help {
        if let Some(original) = upgraded_from {
            engine.show_insecure(id, original);
            return Ok(());
        }
    }
    if engine.showing(id) != Showing::Web {
        engine.update_tab(id, |t| t.loading = false);
        return Ok(());
    }
    let url = string_from(|p| unsafe { webview.Source(p) })?;
    engine.update_tab(id, |t| {
        t.loading = false;
        if !url.is_empty() {
            t.url = url;
        }
        if failed {
            t.status = TabStatus::Error { code: error_name(status).to_string() };
        }
    });
    if stopped {
        engine.restore_document_status(id);
    }
    engine.refresh_trust(id);
    engine.update_history_buttons(id);
    if success {
        engine.record_visit(id);
    }
    Ok(())
}

fn on_new_window(
    weak: &Weak<Engine>,
    opener: TabId,
    args: Option<ICoreWebView2NewWindowRequestedEventArgs>,
) -> windows::core::Result<()> {
    let (Some(engine), Some(args)) = (weak.upgrade(), args) else { return Ok(()) };
    let url = string_from(|p| unsafe { args.Uri(p) })?;
    let user_initiated = flag(|p| unsafe { args.IsUserInitiated(p) })?;
    let blocking = engine
        .profile_of_tab(opener)
        .is_some_and(|(profile, _)| engine.stores.get(&profile).settings.borrow().block_popups);
    if !user_initiated && blocking {
        // Popup blocker: only clicks and key presses may open tabs.
        unsafe { args.SetHandled(true)? };
        engine.update_tab(opener, |t| t.blocked_popups += 1);
        return Ok(());
    }
    if !url.is_empty() {
        if let Decision::Block { reason } = policy::content_navigation(&url) {
            engine.log_navigation(opener, &format!("blocked popup ({reason})"));
            return unsafe { args.SetHandled(true) };
        }
    }
    // Ctrl+click and middle click open in the background.
    // SAFETY: reading key state.
    let background = unsafe {
        let ctrl = GetAsyncKeyState(i32::from(VK_CONTROL.0)) < 0;
        let shift = GetAsyncKeyState(i32::from(VK_SHIFT.0)) < 0;
        let middle = GetAsyncKeyState(i32::from(VK_MBUTTON.0)) < 0;
        user_initiated && (ctrl || middle) && !shift
    };
    let deferral = unsafe { args.GetDeferral()? };
    let popup = PendingPopup { args, deferral, done: false };
    let weak = weak.clone();
    // The new WebView is created on a later turn of the message loop.
    dispatcher::defer(move || {
        if let Some(engine) = weak.upgrade() {
            engine.open_popup(opener, popup, background);
        }
    });
    Ok(())
}

fn on_process_failed(
    weak: &Weak<Engine>,
    id: TabId,
    generation: u32,
    args: Option<ICoreWebView2ProcessFailedEventArgs>,
) -> windows::core::Result<()> {
    let (Some(engine), Some(args)) = (weak.upgrade(), args) else { return Ok(()) };
    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
    // SAFETY: UI thread.
    unsafe { args.ProcessFailedKind(&mut kind)? };
    let mut reason = COREWEBVIEW2_PROCESS_FAILED_REASON::default();
    let mut exit_code = 0i32;
    if let Ok(args2) = args.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
        unsafe {
            let _ = args2.Reason(&mut reason);
            let _ = args2.ExitCode(&mut exit_code);
        }
    }
    log_error!("tab {}: process failed (kind {}, reason {}, exit code {exit_code})", id.0, kind.0, reason.0);
    match kind {
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
            let weak = weak.clone();
            dispatcher::defer(move || {
                if let Some(engine) = weak.upgrade() {
                    engine.recover_browser_process(generation);
                }
            });
        }
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
            let reason = format!("renderer exited (code {exit_code})");
            engine.set_document_status(id, TabStatus::Crashed { reason });
            engine.update_tab(id, |t| t.loading = false);
            engine.restore_document_status(id);
        }
        // GPU and utility processes are restarted by WebView2 itself; a hung
        // renderer may recover, and the user can reload or close the tab.
        _ => {}
    }
    Ok(())
}

/// Modifier keys held while a key event is processed.
pub(super) fn modifiers() -> (bool, bool, bool) {
    // SAFETY: reading key state.
    let down = |vk: u16| unsafe { GetKeyState(i32::from(vk)) } < 0;
    (down(VK_CONTROL.0), down(VK_SHIFT.0), down(VK_MENU.0))
}

/// The shortcut of a key-down event, if it is one.
pub(super) fn accelerator(
    args: &ICoreWebView2AcceleratorKeyPressedEventArgs,
) -> windows::core::Result<Option<Shortcut>> {
    let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
    // SAFETY: UI thread.
    unsafe { args.KeyEventKind(&mut kind)? };
    if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
        return Ok(None);
    }
    let mut key = 0u32;
    unsafe { args.VirtualKey(&mut key)? };
    let (ctrl, shift, alt) = modifiers();
    Ok(shortcuts::lookup(ctrl, shift, alt, key))
}

fn on_accelerator(
    weak: &Weak<Engine>,
    id: TabId,
    args: Option<ICoreWebView2AcceleratorKeyPressedEventArgs>,
) -> windows::core::Result<()> {
    let (Some(engine), Some(args)) = (weak.upgrade(), args) else { return Ok(()) };
    let Some(shortcut) = accelerator(&args)? else { return Ok(()) };
    // Escape belongs to the page unless it is still loading.
    let loading = engine.state.borrow().tab(id).is_some_and(|t| t.loading);
    if shortcut == Shortcut::Stop && !loading {
        return Ok(());
    }
    let Some(window) = engine.window_of(id) else { return Ok(()) };
    unsafe { args.SetHandled(true)? };
    let weak = weak.clone();
    dispatcher::defer(move || {
        if let Some(engine) = weak.upgrade() {
            engine.run_shortcut(window, shortcut);
        }
    });
    Ok(())
}

/// Whether an `error_name` is about the server's certificate.
pub(super) fn is_certificate_error(code: &str) -> bool {
    code.contains("certificate") && !code.starts_with("client")
}

fn error_name(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> &'static str {
    const NAMES: [&str; 19] = [
        "unknown",
        "certificate name mismatch",
        "certificate expired",
        "client certificate error",
        "certificate revoked",
        "invalid certificate",
        "server unreachable",
        "timed out",
        "invalid server response",
        "connection aborted",
        "connection reset",
        "disconnected",
        "cannot connect",
        "host not found",
        "cancelled",
        "redirect failed",
        "unexpected error",
        "authentication required",
        "proxy authentication required",
    ];
    usize::try_from(status.0).ok().and_then(|i| NAMES.get(i)).copied().unwrap_or("unknown")
}
