//! Read-only views of the engine's native state, used by the self-test.

use std::{cell::RefCell, rc::Rc, result::Result, time::Instant};

use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{Interface, HSTRING},
    Win32::Foundation::HWND,
};
use xiro_core::tabs::TabId;

use super::{host, Engine, WindowId};

/// Calls a DevTools Protocol method on a WebView.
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
    let started =
        unsafe { webview.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params), &handler) };
    if let Err(e) = started {
        if let Some(done) = done.borrow_mut().take() {
            done(Err(e.to_string()));
        }
    }
}

impl Engine {
    pub fn call_cdp(
        &self,
        id: TabId,
        method: &str,
        params: &str,
        done: impl FnOnce(Result<String, String>) + 'static,
    ) {
        match self.webview_of(id) {
            Some(webview) => cdp(&webview, method, params, done),
            None => done(Err("tab has no WebView".into())),
        }
    }

    pub fn window_hwnd(&self, window: WindowId) -> Option<isize> {
        self.state.borrow().windows.get(&window).and_then(|w| w.hwnd).map(|h| h.0 as isize)
    }

    /// Child windows of a XIRO window, top first: `(handle, class, style)`.
    pub fn child_windows(&self, window: WindowId) -> Vec<(isize, String, u32)> {
        self.hwnd_of(window).map(host::stacking).unwrap_or_default()
    }

    /// Live tab host windows under a XIRO window.
    pub fn tab_hosts(&self, window: WindowId) -> usize {
        self.hwnd_of(window).map_or(0, host::count_children)
    }

    pub fn host_window(&self, id: TabId) -> Option<isize> {
        self.state.borrow().views.get(&id).map(|v| v.host.hwnd().0 as isize)
    }

    /// A tab's host window in its XIRO window's client coordinates.
    pub fn host_rect(&self, id: TabId) -> Option<(i32, i32, i32, i32)> {
        let hwnd = self.state.borrow().views.get(&id).map(|v| v.host.hwnd())?;
        let parent = self.window_of(id).and_then(|w| self.hwnd_of(w))?;
        host::rect_in_parent(hwnd, parent)
    }

    /// `(tab, controller.IsVisible, host window visible)` for a window's tabs.
    pub fn visibility_report(&self, window: WindowId) -> Vec<(TabId, Option<bool>, bool)> {
        let views: Vec<(TabId, HWND, Option<ICoreWebView2Controller>)> = self
            .state
            .borrow()
            .views
            .iter()
            .filter(|(_, v)| v.window == window)
            .map(|(id, v)| (*id, v.host.hwnd(), v.controller.clone()))
            .collect();
        views
            .into_iter()
            .map(|(id, hwnd, controller)| {
                let controller_visible = controller.and_then(|c| {
                    let mut visible = Default::default();
                    // SAFETY: UI thread.
                    unsafe { c.IsVisible(&mut visible) }.ok()?;
                    Some(visible.as_bool())
                });
                (id, controller_visible, host::is_shown(hwnd))
            })
            .collect()
    }

    pub fn browser_process_id(&self, id: TabId) -> Option<u32> {
        let webview = self.webview_of(id)?;
        let mut pid = 0u32;
        // SAFETY: UI thread.
        unsafe { webview.BrowserProcessId(&mut pid) }.ok()?;
        Some(pid)
    }

    pub fn is_muted(&self, id: TabId) -> Option<bool> {
        let webview = self.webview_of(id)?;
        // SAFETY: UI thread.
        unsafe {
            let mut muted = Default::default();
            webview.cast::<ICoreWebView2_8>().ok()?.IsMuted(&mut muted).ok()?;
            Some(muted.as_bool())
        }
    }

    /// The WebView2 profile name and whether it is InPrivate.
    pub fn web_profile(&self, id: TabId) -> Option<(String, bool)> {
        let webview = self.webview_of(id)?;
        // SAFETY: UI thread.
        unsafe {
            let profile = webview.cast::<ICoreWebView2_13>().ok()?.Profile().ok()?;
            let mut name = windows::core::PWSTR::null();
            profile.ProfileName(&mut name).ok()?;
            let mut private = Default::default();
            profile.IsInPrivateModeEnabled(&mut private).ok()?;
            Some((take_pwstr(name), private.as_bool()))
        }
    }

    /// `(IsWebMessageEnabled, AreHostObjectsAllowed)` of a tab.
    pub fn content_channel_settings(&self, id: TabId) -> Option<(bool, bool)> {
        let webview = self.webview_of(id)?;
        // SAFETY: UI thread.
        unsafe {
            let settings = webview.Settings().ok()?;
            let mut web_messages = Default::default();
            settings.IsWebMessageEnabled(&mut web_messages).ok()?;
            let mut host_objects = Default::default();
            settings.AreHostObjectsAllowed(&mut host_objects).ok()?;
            Some((web_messages.as_bool(), host_objects.as_bool()))
        }
    }

    /// Runs the memory saver as if `later` had passed.
    pub fn run_memory_saver_at(self: &Rc<Self>, later: std::time::Duration) {
        self.run_memory_saver(Instant::now() + later);
    }
}
