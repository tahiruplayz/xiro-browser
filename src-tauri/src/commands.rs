//! IPC commands for the chrome UI (and nothing else; see capabilities/).
//!
//! Each command validates its input and hops to the UI thread, where the engine
//! lives.

use std::rc::Rc;

use tauri::AppHandle;
use xiro_core::{
    address::{self, SearchProvider},
    tabs::TabId,
};

use crate::engine::{self, Engine, OpenTab, Snapshot};

async fn on_ui<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce(Rc<Engine>) -> T + Send + 'static,
) -> Result<T, String> {
    let (tx, mut rx) = tauri::async_runtime::channel::<T>(1);
    app.run_on_main_thread(move || {
        if let Some(engine) = engine::current() {
            let _ = tx.try_send(f(engine));
        }
    })
    .map_err(|e| e.to_string())?;
    rx.recv().await.ok_or_else(|| "the browser engine is not running".to_string())
}

fn resolve(input: &str) -> Result<String, String> {
    address::resolve(input, SearchProvider::default())
        .map(|t| t.url().to_string())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_state(app: AppHandle) -> Result<Snapshot, String> {
    on_ui(&app, |e| e.snapshot()).await
}

#[tauri::command]
pub async fn new_tab(app: AppHandle, url: Option<String>) -> Result<u64, String> {
    let url = url.as_deref().map(resolve).transpose()?;
    on_ui(&app, move |e| e.open_tab(OpenTab { url, ..Default::default() }).0).await
}

#[tauri::command]
pub async fn close_tab(app: AppHandle, id: TabId) -> Result<(), String> {
    on_ui(&app, move |e| e.close_tab(id)).await
}

#[tauri::command]
pub async fn activate_tab(app: AppHandle, id: TabId) -> Result<(), String> {
    on_ui(&app, move |e| e.activate_tab(id)).await?.then_some(()).ok_or_else(|| "no such tab".into())
}

#[tauri::command]
pub async fn cycle_tab(app: AppHandle, forward: bool) -> Result<(), String> {
    on_ui(&app, move |e| e.cycle_tab(forward)).await
}

#[tauri::command]
pub async fn navigate(app: AppHandle, id: TabId, input: String) -> Result<(), String> {
    let url = resolve(&input)?;
    on_ui(&app, move |e| e.navigate(id, &url)).await?
}

#[tauri::command]
pub async fn go_back(app: AppHandle, id: TabId) -> Result<(), String> {
    on_ui(&app, move |e| e.go_back(id)).await
}

#[tauri::command]
pub async fn go_forward(app: AppHandle, id: TabId) -> Result<(), String> {
    on_ui(&app, move |e| e.go_forward(id)).await
}

#[tauri::command]
pub async fn reload(app: AppHandle, id: TabId) -> Result<(), String> {
    on_ui(&app, move |e| e.reload(id)).await
}

#[tauri::command]
pub async fn stop(app: AppHandle, id: TabId) -> Result<(), String> {
    on_ui(&app, move |e| e.stop(id)).await
}

#[tauri::command]
pub async fn focus_content(app: AppHandle) -> Result<(), String> {
    on_ui(&app, |e| e.focus_content()).await
}

#[tauri::command]
pub async fn set_chrome_height(app: AppHandle, height: f64) -> Result<(), String> {
    on_ui(&app, move |e| e.set_chrome_height(height)).await
}
