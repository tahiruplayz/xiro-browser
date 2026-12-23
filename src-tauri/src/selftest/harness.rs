//! Drives the live engine from a test thread: every action runs on the UI
//! thread, and page state is read with the DevTools Protocol.

use std::{
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use xiro_core::tabs::{Tab, TabId, TabStatus};

use super::server::PORT;
use crate::engine::{self, process::WebViewProcess, Engine, OpenTab, Snapshot};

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

    // ------------------------------------------------------------ tabs

    pub fn snapshot(&self) -> Result<Snapshot, String> {
        self.ui(|e| e.snapshot())
    }

    pub fn tab(&self, id: TabId) -> Result<Tab, String> {
        self.snapshot()?.tab(id).cloned().ok_or_else(|| format!("tab {} does not exist", id.0))
    }

    pub fn open(&self, url: String, background: bool, private: bool) -> Result<TabId, String> {
        self.ui(move |e| e.open_tab(OpenTab { url: Some(url), background, private }))
    }

    pub fn close(&self, id: TabId) -> Result<(), String> {
        self.ui(move |e| e.close_tab(id))
    }

    pub fn activate(&self, id: TabId) -> Result<(), String> {
        self.ui(move |e| e.activate_tab(id))?.then_some(()).ok_or_else(|| format!("tab {} does not exist", id.0))
    }

    pub fn navigate(&self, id: TabId, url: &str) -> Result<(), String> {
        let url = url.to_string();
        self.ui(move |e| e.navigate(id, &url))?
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
        let id = self.open(url.clone(), false, false)?;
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
        let params = evaluate_params(expression, user_gesture);
        value_of(self.cdp(id, "Runtime.evaluate", params)?)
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

    /// Runs JavaScript in the trusted chrome WebView (the React UI).
    pub fn eval_chrome(&self, expression: &str) -> Result<Value, String> {
        let window = self.app.get_webview_window("main").ok_or("no main window")?;
        let params = evaluate_params(expression, false).to_string();
        let (tx, rx) = mpsc::channel();
        window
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
        let raw = rx.recv_timeout(UI_TIMEOUT).map_err(|_| "chrome WebView did not respond".to_string())??;
        value_of(serde_json::from_str(&raw).map_err(|e| e.to_string())?)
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
