//! Settings and event handlers for one tab's WebView.

use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    rc::{Rc, Weak},
};

use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{Interface, BOOL, PWSTR},
    Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT, VK_TAB},
};
use xiro_core::{
    policy::{self, Decision},
    tabs::{NewTab, TabId, TabStatus},
};

use super::{dispatcher, Engine, Shortcut, BLANK};
use crate::{log_error, log_info};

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

pub(super) fn configure(webview: &ICoreWebView2) -> windows::core::Result<()> {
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

/// Runs a handler body without letting a panic unwind into COM (which would
/// abort the process).
fn guard(event: &str, body: impl FnOnce() -> windows::core::Result<()>) -> windows::core::Result<()> {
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

fn string_from(f: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> windows::core::Result<String> {
    let mut value = PWSTR::null();
    f(&mut value)?;
    Ok(take_pwstr(value))
}

fn flag(f: impl FnOnce(*mut BOOL) -> windows::core::Result<()>) -> windows::core::Result<bool> {
    let mut value = BOOL::default();
    f(&mut value)?;
    Ok(value.as_bool())
}

pub(super) fn attach(
    engine: &Rc<Engine>,
    id: TabId,
    generation: u32,
    controller: &ICoreWebView2Controller,
    webview: &ICoreWebView2,
) -> windows::core::Result<()> {
    let weak = Rc::downgrade(engine);
    let mut token = 0i64;

    // SAFETY (all registrations): UI thread; WebView2 keeps the handlers alive
    // until the controller is closed, which also unregisters them.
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
            &SourceChangedEventHandler::create(Box::new(move |webview, _| {
                guard("SourceChanged", || {
                    let (Some(engine), Some(webview)) = (w.upgrade(), webview) else { return Ok(()) };
                    let url = string_from(|p| webview.Source(p))?;
                    engine.update_tab(id, |t| t.url = url);
                    Ok(())
                })
            })),
            &mut token,
        )?;

        let w = weak.clone();
        webview.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |webview, _| {
                guard("HistoryChanged", || {
                    let (Some(engine), Some(webview)) = (w.upgrade(), webview) else { return Ok(()) };
                    let back = flag(|p| webview.CanGoBack(p))?;
                    let forward = flag(|p| webview.CanGoForward(p))?;
                    engine.update_tab(id, |t| {
                        t.can_go_back = back;
                        t.can_go_forward = forward;
                    });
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
                    let title = string_from(|p| webview.DocumentTitle(p))?;
                    engine.update_tab(id, |t| t.title = title);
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

        let w = weak.clone();
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                guard("AcceleratorKeyPressed", || on_accelerator(&w, args))
            })),
            &mut token,
        )?;
    }
    Ok(())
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
        // Do not log the URL itself; it can contain private data.
        log_info!("tab {}: blocked navigation ({reason})", id.0);
        unsafe { args.SetCancel(true)? };
        let committed = string_from(|p| unsafe { webview.Source(p) })?;
        engine.update_tab(id, |t| t.url = committed);
        return Ok(());
    }
    let mut navigation_id = 0u64;
    unsafe { args.NavigationId(&mut navigation_id)? };
    if let Some(view) = engine.state.borrow_mut().views.get_mut(&id) {
        view.navigation_id = navigation_id;
    }
    engine.update_tab(id, |t| {
        t.loading = true;
        t.status = TabStatus::Ok;
    });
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
    let (current, stopped) = {
        let state = engine.state.borrow();
        let view = state.views.get(&id);
        (view.map(|v| v.navigation_id), view.and_then(|v| v.stopped_navigation))
    };
    if current != Some(navigation_id) {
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
    let failed = !success
        && http_status == 0
        && status != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED
        && stopped != Some(navigation_id);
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
    if !user_initiated {
        // Popup blocker: only clicks and key presses may open tabs.
        unsafe { args.SetHandled(true)? };
        engine.update_tab(opener, |t| t.blocked_popups += 1);
        return Ok(());
    }
    if !url.is_empty() {
        if let Decision::Block { reason } = policy::content_navigation(&url) {
            log_info!("tab {}: blocked popup ({reason})", opener.0);
            return unsafe { args.SetHandled(true) };
        }
    }
    let deferral = unsafe { args.GetDeferral()? };
    let popup = PendingPopup { args, deferral, done: false };
    let weak = weak.clone();
    // The new WebView is created on a later turn of the message loop.
    dispatcher::defer(move || {
        if let Some(engine) = weak.upgrade() {
            engine.open_popup(opener, popup);
        }
    });
    Ok(())
}

impl Engine {
    fn open_popup(self: &Rc<Self>, opener: TabId, popup: PendingPopup) {
        let id = {
            let mut s = self.state.borrow_mut();
            // Dropping `popup` reports failure to the page.
            let Some(parent) = s.strip.get(opener) else { return };
            let private = parent.private;
            s.strip.open(NewTab { url: BLANK.into(), private, opener: Some(opener) }, true)
        };
        self.create_view(id, None, Some(popup));
        self.show_active();
        self.publish();
    }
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
    log_error!(
        "tab {}: process failed (kind {}, reason {}, exit code {exit_code})",
        id.0,
        kind.0,
        reason.0
    );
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
            engine.update_tab(id, |t| {
                t.loading = false;
                t.status = TabStatus::Crashed { reason };
            });
        }
        // GPU and utility processes are restarted by WebView2 itself; a hung
        // renderer may recover, and the user can reload or close the tab.
        _ => {}
    }
    Ok(())
}

fn on_accelerator(
    weak: &Weak<Engine>,
    args: Option<ICoreWebView2AcceleratorKeyPressedEventArgs>,
) -> windows::core::Result<()> {
    let Some(args) = args else { return Ok(()) };
    let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
    // SAFETY: UI thread.
    unsafe { args.KeyEventKind(&mut kind)? };
    if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
        return Ok(());
    }
    let mut key = 0u32;
    unsafe { args.VirtualKey(&mut key)? };
    let down = |vk: u16| unsafe { GetKeyState(i32::from(vk)) } < 0;
    let ctrl = down(VK_CONTROL.0);
    let shift = down(VK_SHIFT.0);
    let alt = down(VK_MENU.0);
    let shortcut = match (ctrl, shift, alt, key) {
        (true, false, false, k) if k == u32::from(b'T') => Shortcut::NewTab,
        (true, false, false, k) if k == u32::from(b'W') => Shortcut::CloseTab,
        (true, false, false, k) if k == u32::from(b'L') => Shortcut::FocusAddress,
        (true, false, false, k) if k == u32::from(VK_TAB.0) => Shortcut::NextTab,
        (true, true, false, k) if k == u32::from(VK_TAB.0) => Shortcut::PreviousTab,
        _ => return Ok(()),
    };
    unsafe { args.SetHandled(true)? };
    let weak = weak.clone();
    dispatcher::defer(move || {
        if let Some(engine) = weak.upgrade() {
            engine.run_shortcut(shortcut);
        }
    });
    Ok(())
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
