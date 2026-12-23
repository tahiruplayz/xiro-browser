//! The only IPC the app has: XIRO's own UI (windows `w*` and their popups)
//! sends commands and queries to the engine. Web pages have no IPC at all.

use serde_json::Value;
use xiro_core::protocol::{Command, Query};

use crate::engine::{self, WindowId};

/// The window a UI WebView belongs to, and whether it is the popup.
fn sender(label: &str) -> Result<(WindowId, bool), String> {
    let (name, popup) = match label.strip_suffix("-overlay") {
        Some(name) => (name, true),
        None => (label, false),
    };
    WindowId::from_label(name).map(|w| (w, popup)).ok_or_else(|| "unknown sender".into())
}

#[tauri::command]
pub fn browser_command(webview: tauri::Webview, command: Command) -> Result<Value, String> {
    let (window, popup) = sender(webview.label())?;
    let engine = engine::current().ok_or("the engine is not running")?;
    engine.handle_command(window, popup, command)
}

#[tauri::command]
pub fn browser_query(webview: tauri::Webview, query: Query) -> Result<Value, String> {
    let (window, _) = sender(webview.label())?;
    let engine = engine::current().ok_or("the engine is not running")?;
    engine.handle_query(window, query)
}
