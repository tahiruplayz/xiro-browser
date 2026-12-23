//! Drives the live engine from a test thread. Actions run on the UI thread,
//! through the same commands the UI sends where possible; page and UI state is
//! read with the DevTools Protocol.

use std::{
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager, Webview};
use xiro_core::tabs::{Tab, TabId, TabStatus};

use super::server::PORT;
use crate::engine::{self, process::WebViewProcess, Engine, OpenTab, Snapshot, WindowId};

/// The window the app starts with; most tests run in it.
pub const MAIN: WindowId = WindowId(1);

/// Generous because the first load can be slow on weak or emulated machines.
pub const LOAD: Duration = Duration::from_secs(45);
pub const SHORT: Duration = Duration::from_secs(15);
const UI_TIMEOUT: Duration = Duration::from_secs(30);

pub fn sleep_ms(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

pub struct Harness {
    pub app: AppHandle,
}

impl Harness {
    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{PORT}{path}")
    }

    pub fn url_on(&self, host: &str, path: &str) -> String {
        format!("http://{host}:{PORT}{path}")
    }

    // ------------------------------------------------------- UI thread

    pub fn ui<T: Send + 'static>(&self, f: impl FnOnce(Rc<Engine>) -> T + Send + 'static) -> Result<T, String> {
        let (tx, rx) = mpsc::channel();
        self.app
            .run_on_main_thread(move || {
                if let Some(engine) = engine::current() {
                    let _ = tx.send(f(engine));
                }
            })
            .map_err(|e| e.to_string())?;
        rx.recv_timeout(UI_TIMEOUT).map_err(|_| "the UI thread did not respond (deadlock?)".to_string())
    }

    fn ui_async<T: Send + 'static>(
        &self,
        f: impl FnOnce(Rc<Engine>, mpsc::Sender<T>) + Send + 'static,
    ) -> Result<T, String> {
        let (tx, rx) = mpsc::channel();
        self.app
            .run_on_main_thread(move || {
                if let Some(engine) = engine::current() {
                    f(engine, tx);
                }
            })
            .map_err(|e| e.to_string())?;
        rx.recv_timeout(UI_TIMEOUT).map_err(|_| "an asynchronous WebView2 call did not complete".to_string())
    }

    // ------------------------------------------------- commands, state

    /// Sends a UI command as `window`'s toolbar would.
    pub fn command(&self, window: WindowId, command: Value) -> Result<Value, String> {
        let parsed = serde_json::from_value(command.clone()).map_err(|e| format!("{command}: {e}"))?;
        self.ui(move |e| e.handle_command(window, false, parsed))?
    }

    pub fn query(&self, window: WindowId, query: Value) -> Result<Value, String> {
        let parsed = serde_json::from_value(query.clone()).map_err(|e| format!("{query}: {e}"))?;
        self.ui(move |e| e.handle_query(window, parsed))?
    }

    pub fn windows(&self) -> Result<Vec<WindowId>, String> {
        self.ui(|e| e.window_ids())
    }

    /// Runs `command` and waits for the window it opens, with its UI loaded.
    pub fn new_window(&self, from: WindowId, command: Value) -> Result<WindowId, String> {
        let before = self.windows()?;
        self.command(from, command)?;
        let window = self.wait("a new window", SHORT, || {
            Ok(self.windows()?.into_iter().find(|w| !before.contains(w)))
        })?;
        self.wait_ui(window)?;
        Ok(window)
    }

    pub fn snapshot_of(&self, window: WindowId) -> Result<Snapshot, String> {
        self.ui(move |e| e.snapshot_of(window))?.ok_or_else(|| format!("window {} does not exist", window.0))
    }

    /// The main window.
    pub fn snapshot(&self) -> Result<Snapshot, String> {
        self.snapshot_of(MAIN)
    }

    pub fn ids(&self) -> Result<Vec<TabId>, String> {
        Ok(self.snapshot()?.tabs.iter().map(|t| t.id).collect())
    }

    /// A tab of any window.
    pub fn tab(&self, id: TabId) -> Result<Tab, String> {
        self.ui(move |e| e.window_of(id).and_then(|w| e.snapshot_of(w)).and_then(|s| s.tab(id).cloned()))?
            .ok_or_else(|| format!("tab {} does not exist", id.0))
    }

    // ------------------------------------------------------------ tabs

    pub fn open(&self, url: String, background: bool) -> Result<TabId, String> {
        self.ui(move |e| {
            e.open_tab(OpenTab { url: Some(url), background, window: Some(MAIN), ..Default::default() })
        })
    }

    pub fn open_in(&self, window: WindowId, url: String) -> Result<TabId, String> {
        self.ui(move |e| e.open_tab(OpenTab { url: Some(url), window: Some(window), ..Default::default() }))
    }

    pub fn close(&self, id: TabId) -> Result<(), String> {
        self.ui(move |e| e.close_tab(id))
    }

    pub fn activate(&self, id: TabId) -> Result<(), String> {
        self.ui(move |e| e.activate_tab(id))?.then_some(()).ok_or_else(|| format!("tab {} does not exist", id.0))
    }

    pub fn navigate(&self, id: TabId, input: &str) -> Result<(), String> {
        let input = input.to_string();
        self.ui(move |e| e.navigate(id, &input))?
    }

    /// Waits until the tab shows `url`, finished loading, without error.
    pub fn wait_page(&self, id: TabId, url: &str) -> Result<(), String> {
        let wanted = format!("{url}|complete");
        self.wait(&format!("{url} to load"), LOAD, || {
            let tab = self.tab(id)?;
            if let TabStatus::Error { code } = &tab.status {
                return Err(format!("load error: {code}"));
            }
            if tab.url != url || tab.loading {
                return Ok(None);
            }
            Ok((self.eval_str(id, "location.href + '|' + document.readyState")? == wanted).then_some(()))
        })
    }

    pub fn open_and_load(&self, url: String) -> Result<TabId, String> {
        let id = self.open(url.clone(), false)?;
        self.wait_page(id, &url)?;
        Ok(id)
    }

    pub fn navigate_and_load(&self, id: TabId, url: &str) -> Result<(), String> {
        self.navigate(id, url)?;
        self.wait_page(id, url)
    }

    // ------------------------------------------------------------- CDP

    pub fn cdp(&self, id: TabId, method: &str, params: Value) -> Result<Value, String> {
        // A crashed renderer never answers; report that instead of timing out.
        if let TabStatus::Crashed { reason } = self.tab(id)?.status {
            return Err(format!("tab {} has crashed: {reason}", id.0));
        }
        let method = method.to_string();
        let params = params.to_string();
        let raw = self.ui_async(move |engine, tx| {
            engine.call_cdp(id, &method, &params, move |result| {
                let _ = tx.send(result);
            })
        })??;
        serde_json::from_str(&raw).map_err(|e| e.to_string())
    }

    fn evaluate(&self, id: TabId, expression: &str, user_gesture: bool) -> Result<Value, String> {
        value_of(self.cdp(id, "Runtime.evaluate", evaluate_params(expression, user_gesture))?)
    }

    pub fn eval(&self, id: TabId, expression: &str) -> Result<Value, String> {
        self.evaluate(id, expression, false)
    }

    /// Evaluates with a simulated user gesture (needed for `window.open`).
    pub fn eval_gesture(&self, id: TabId, expression: &str) -> Result<Value, String> {
        self.evaluate(id, expression, true)
    }

    pub fn eval_str(&self, id: TabId, expression: &str) -> Result<String, String> {
        Ok(as_text(self.eval(id, expression)?))
    }

    /// Runs JavaScript in one of XIRO's own (trusted UI) WebViews.
    fn eval_ui(&self, webview: Webview, expression: &str) -> Result<Value, String> {
        let params = evaluate_params(expression, false).to_string();
        let (tx, rx) = mpsc::channel();
        webview
            .with_webview(move |platform| {
                // SAFETY: `with_webview` runs on the UI thread.
                match unsafe { platform.controller().CoreWebView2() } {
                    Ok(core) => engine::cdp(&core, "Runtime.evaluate", &params, move |r| {
                        let _ = tx.send(r);
                    }),
                    Err(e) => {
                        let _ = tx.send(Err(e.to_string()));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let raw = rx.recv_timeout(UI_TIMEOUT).map_err(|_| "a UI WebView did not respond".to_string())??;
        value_of(serde_json::from_str(&raw).map_err(|e| e.to_string())?)
    }

    /// The native window holding a window's toolbar WebView.
    pub fn toolbar_hwnd(&self, window: WindowId) -> Result<isize, String> {
        let webview = self.app.get_webview(&window.label()).ok_or("the window has no UI WebView")?;
        let (tx, rx) = mpsc::channel();
        webview
            .with_webview(move |platform| {
                let mut hwnd = windows::Win32::Foundation::HWND::default();
                // SAFETY: `with_webview` runs on the UI thread.
                let result = unsafe { platform.controller().ParentWindow(&mut hwnd) };
                let _ = tx.send(result.map(|()| hwnd.0 as isize).map_err(|e| e.to_string()));
            })
            .map_err(|e| e.to_string())?;
        rx.recv_timeout(UI_TIMEOUT).map_err(|_| "a UI WebView did not respond".to_string())?
    }

    /// The toolbar WebView of a window.
    pub fn chrome(&self, window: WindowId, expression: &str) -> Result<Value, String> {
        let webview = self.app.get_webview(&window.label()).ok_or("the window has no UI WebView")?;
        self.eval_ui(webview, expression)
    }

    /// The popup (menus, suggestions) of a window.
    pub fn popup(&self, window: WindowId, expression: &str) -> Result<Value, String> {
        let webview = self.ui(move |e| e.overlay_webview(window))?.ok_or("the window has no popup WebView")?;
        self.eval_ui(webview, expression)
    }

    /// Waits until a window's toolbar has rendered.
    pub fn wait_ui(&self, window: WindowId) -> Result<(), String> {
        self.wait("the window's UI", LOAD, || {
            let ready = self.chrome(window, "!!document.querySelector('.chrome [role=tab]')")?;
            Ok((ready == json!(true)).then_some(()))
        })
    }

    /// Waits for a JavaScript expression in the toolbar to become true.
    pub fn wait_chrome(&self, window: WindowId, what: &str, expression: &str) -> Result<(), String> {
        self.wait(what, SHORT, || Ok((self.chrome(window, expression)? == json!(true)).then_some(())))
    }

    pub fn processes(&self) -> Result<Vec<WebViewProcess>, String> {
        self.ui_async(|engine, tx| match engine.environment() {
            Some(env) => engine::process::list(&env, move |r| {
                let _ = tx.send(r);
            }),
            None => {
                let _ = tx.send(Err("no environment".into()));
            }
        })?
    }

    /// Process id of the renderer hosting a frame with this URL.
    pub fn renderer_of(&self, url: &str) -> Result<Option<u32>, String> {
        Ok(self
            .processes()?
            .iter()
            .find(|p| p.kind == "renderer" && p.frames.iter().any(|f| f == url))
            .map(|p| p.pid))
    }

    // ---------------------------------------------------------- waiting

    pub fn wait<T>(
        &self,
        what: &str,
        timeout: Duration,
        mut check: impl FnMut() -> Result<Option<T>, String>,
    ) -> Result<T, String> {
        let start = Instant::now();
        let mut last_error = None;
        loop {
            match check() {
                Ok(Some(value)) => return Ok(value),
                Ok(None) => {}
                Err(e) => last_error = Some(e),
            }
            if start.elapsed() > timeout {
                let detail = last_error.map(|e| format!(" (last error: {e})")).unwrap_or_default();
                return Err(format!("timed out after {}s waiting for {what}{detail}", timeout.as_secs()));
            }
            sleep_ms(50);
        }
    }
}

fn evaluate_params(expression: &str, user_gesture: bool) -> Value {
    json!({
        "expression": expression,
        "returnByValue": true,
        "awaitPromise": true,
        "userGesture": user_gesture,
    })
}

fn value_of(response: Value) -> Result<Value, String> {
    if let Some(details) = response.get("exceptionDetails") {
        let text = details["exception"]["description"]
            .as_str()
            .or_else(|| details["text"].as_str())
            .unwrap_or("script error");
        return Err(format!("script exception: {text}"));
    }
    Ok(response["result"]["value"].clone())
}

/// Strings as-is, everything else as JSON (`null` for undefined).
pub fn as_text(value: Value) -> String {
    match value {
        Value::String(s) => s,
        other => other.to_string(),
    }
}
