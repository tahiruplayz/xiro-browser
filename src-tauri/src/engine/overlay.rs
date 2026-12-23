//! The popup WebView of a window: menus, address suggestions, the bookmark
//! editor, downloads and site information. It is stacked above the page, so
//! popups are never hidden behind web content. The window's UI says what to
//! show; the popup reports its size once it has drawn it.

use std::rc::Rc;

use serde_json::{json, Value};
use tauri::{
    webview::{NewWindowResponse, WebviewBuilder},
    Emitter, LogicalPosition, LogicalSize, Manager, Rect, Webview, WebviewUrl,
};
use webview2_com::{Microsoft::Web::WebView2::Win32::ICoreWebView2Controller, FocusChangedEventHandler};
use windows::Win32::Foundation::HWND;
use xiro_core::protocol::{place_popup, Align, Anchor};

use super::{
    current, dispatcher, events, host,
    window::{background, configure_ui, is_app_url, UiKind},
    Engine, WindowId,
};
use crate::log_error;

/// Corner radius in CSS pixels; the UI draws its border to match.
const RADIUS: f64 = 10.0;
/// Size the popup has while it lays out its first content.
const INITIAL_SIZE: (f64, f64) = (360.0, 480.0);

#[derive(Default)]
pub(super) struct Overlay {
    webview: Option<Webview>,
    /// Container window of the popup WebView.
    hwnd: Option<HWND>,
    /// The popup has loaded and asked for its content.
    ready: bool,
    content: Option<Value>,
    place: Option<(Anchor, Align)>,
    /// The popup takes the keyboard and closes when it loses it.
    grabs_focus: bool,
    has_focus: bool,
    visible: bool,
    seq: u64,
}

impl Overlay {
    pub(super) fn visible_window(&self) -> Option<HWND> {
        self.hwnd.filter(|_| self.visible)
    }
}

fn label(window: WindowId) -> String {
    format!("{}-overlay", window.label())
}

fn watch_focus(controller: &ICoreWebView2Controller, window: WindowId) {
    let mut token = 0i64;
    for focused in [true, false] {
        let handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
            events::guard("popup focus", || {
                if let Some(engine) = current() {
                    engine.overlay_focus(window, focused);
                }
                Ok(())
            })
        }));
        // SAFETY: registered on the UI thread.
        let added = unsafe {
            if focused {
                controller.add_GotFocus(&handler, &mut token)
            } else {
                controller.add_LostFocus(&handler, &mut token)
            }
        };
        if let Err(e) = added {
            log_error!("cannot watch the popup focus: {e}");
        }
    }
}

impl Engine {
    /// Creates the popup WebView of a window. Must run from a deferred task.
    pub(super) fn create_overlay(self: &Rc<Self>, window: WindowId) {
        let wanted = self
            .state
            .borrow()
            .windows
            .get(&window)
            .is_some_and(|w| w.overlay.as_ref().is_none_or(|o| o.webview.is_none()));
        let Some(parent) = self.app.get_window(&window.label()).filter(|_| wanted) else { return };
        let builder = WebviewBuilder::new(label(window), WebviewUrl::default())
            .on_navigation(is_app_url)
            .on_new_window(|_, _| NewWindowResponse::Deny)
            .disable_drag_drop_handler()
            .focused(false)
            .background_color(background(true))
            .data_directory(self.config.ui_data_dir());
        let (width, height) = INITIAL_SIZE;
        let webview = match parent.add_child(builder, LogicalPosition::new(0.0, 0.0), LogicalSize::new(width, height)) {
            Ok(webview) => webview,
            Err(e) => {
                log_error!("cannot create the popup: {e}");
                return;
            }
        };
        if let Err(e) = webview.hide() {
            log_error!("cannot hide the popup: {e}");
        }
        {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return };
            w.overlay.get_or_insert_default().webview = Some(webview.clone());
        }
        let result = webview.with_webview(move |platform| {
            let controller = platform.controller();
            let mut hwnd = HWND::default();
            // SAFETY: `with_webview` runs on the UI thread.
            if unsafe { controller.ParentWindow(&mut hwnd) }.is_ok() {
                if let Some(engine) = current() {
                    if let Some(o) = engine.state.borrow_mut().windows.get_mut(&window).and_then(|w| w.overlay.as_mut()) {
                        o.hwnd = Some(hwnd);
                    }
                }
            }
            watch_focus(&controller, window);
            configure_ui(platform, window, UiKind::Overlay);
        });
        if let Err(e) = result {
            log_error!("cannot access the popup WebView: {e}");
        }
    }

    /// Opens the popup, or replaces its content.
    pub fn show_overlay(self: &Rc<Self>, window: WindowId, anchor: Anchor, content: Value, focus: bool, align: Align) {
        let (ready, webview, moved, payload) = {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return };
            let o = w.overlay.get_or_insert_default();
            o.seq += 1;
            let moved = o.visible && o.place != Some((anchor, align));
            o.content = Some(content.clone());
            o.place = Some((anchor, align));
            o.grabs_focus = focus;
            if moved {
                o.visible = false;
            }
            (o.ready, o.webview.clone(), moved, json!({ "seq": o.seq, "content": content }))
        };
        // Do not show the new content where the old popup was.
        if let Some(webview) = webview.filter(|_| moved) {
            let _ = webview.hide();
        }
        if ready {
            if let Err(e) = self.app.emit_to(label(window), "browser://overlay", payload) {
                log_error!("cannot update the popup: {e}");
            }
        }
    }

    /// The popup has measured its content (CSS pixels); place and show it.
    pub fn overlay_size(self: &Rc<Self>, window: WindowId, width: f64, height: f64) {
        if !(width.is_finite() && height.is_finite() && width >= 1.0 && height >= 1.0) {
            return;
        }
        let target = {
            let s = self.state.borrow();
            let Some(w) = s.windows.get(&window) else { return };
            let (Some(o), Some(parent)) = (w.overlay.as_ref(), w.hwnd) else { return };
            let (Some(_), Some(webview), Some((anchor, align))) = (&o.content, o.webview.clone(), o.place) else {
                return;
            };
            (parent, webview, anchor, align, o.hwnd, o.grabs_focus && !o.has_focus)
        };
        let (parent, webview, anchor, align, hwnd, take_focus) = target;
        let scale = host::scale(parent);
        let client = host::client_rect(parent);
        let space = (f64::from(client.right) / scale, f64::from(client.bottom) / scale);
        let (x, y, width, height) = place_popup(anchor, align, width, height, space);
        let bounds = Rect {
            position: LogicalPosition::new(x, y).into(),
            size: LogicalSize::new(width, height).into(),
        };
        if let Err(e) = webview.set_bounds(bounds) {
            log_error!("cannot place the popup: {e}");
        }
        if let Some(o) = self.state.borrow_mut().windows.get_mut(&window).and_then(|w| w.overlay.as_mut()) {
            o.visible = true;
        }
        if let Err(e) = webview.show() {
            log_error!("cannot show the popup: {e}");
        }
        if let Some(hwnd) = hwnd {
            let px = |v: f64| (v * scale).round() as i32;
            host::round_corners(hwnd, px(width), px(height), px(RADIUS * 2.0));
            host::raise(hwnd);
        }
        if take_focus {
            let _ = webview.set_focus();
        }
    }

    pub(super) fn hide_overlay(self: &Rc<Self>, window: WindowId, notify: bool) {
        self.close_overlay(window, notify.then_some("dismiss"));
    }

    fn close_overlay(&self, window: WindowId, reason: Option<&str>) {
        let (webview, had_focus, ready, seq) = {
            let mut s = self.state.borrow_mut();
            let Some(o) = s.windows.get_mut(&window).and_then(|w| w.overlay.as_mut()) else { return };
            if o.content.is_none() && !o.visible {
                return;
            }
            o.content = None;
            o.visible = false;
            o.seq += 1;
            (o.webview.clone(), std::mem::take(&mut o.has_focus), o.ready, o.seq)
        };
        if let Some(webview) = webview {
            if let Err(e) = webview.hide() {
                log_error!("cannot hide the popup: {e}");
            }
            if ready {
                let _ = self.app.emit_to(label(window), "browser://overlay", json!({ "seq": seq, "content": null }));
            }
        }
        if had_focus {
            self.focus_chrome(window);
        }
        if let Some(reason) = reason {
            self.ui_event(window, json!({ "type": "overlayClosed", "reason": reason }));
        }
    }

    fn overlay_focus(self: &Rc<Self>, window: WindowId, focused: bool) {
        let closes = {
            let Ok(mut s) = self.state.try_borrow_mut() else { return };
            let Some(o) = s.windows.get_mut(&window).and_then(|w| w.overlay.as_mut()) else { return };
            o.has_focus = focused;
            !focused && o.grabs_focus && o.visible
        };
        if !closes {
            return;
        }
        let weak = Rc::downgrade(self);
        dispatcher::defer(move || {
            let Some(engine) = weak.upgrade() else { return };
            let still = engine
                .state
                .borrow()
                .windows
                .get(&window)
                .and_then(|w| w.overlay.as_ref())
                .is_some_and(|o| o.visible && !o.has_focus);
            if still {
                engine.close_overlay(window, Some("blur"));
            }
        });
    }

    /// The popup asks for its content when it loads.
    pub(super) fn overlay_content(&self, window: WindowId) -> Value {
        let mut s = self.state.borrow_mut();
        let Some(w) = s.windows.get_mut(&window) else { return Value::Null };
        let o = w.overlay.get_or_insert_default();
        o.ready = true;
        json!({ "seq": o.seq, "content": o.content })
    }

    /// The popup's webview, for diagnostics.
    pub fn overlay_webview(&self, window: WindowId) -> Option<Webview> {
        self.state.borrow().windows.get(&window).and_then(|w| w.overlay.as_ref()).and_then(|o| o.webview.clone())
    }

    pub(super) fn chrome_webview(&self, window: WindowId) -> Option<Webview> {
        self.app.get_webview(&window.label())
    }
}
