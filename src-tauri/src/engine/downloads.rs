//! Downloads: XIRO picks the file name, tracks progress and keeps the list.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use serde_json::{json, Value};
use std::result::Result;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::HSTRING;
use xiro_core::{
    downloads::{is_dangerous, unique_path},
    protocol::DownloadAction,
    store::{DownloadRecord, DownloadState},
    tabs::{TabId, TabStatus},
};

use super::{dispatcher, events::string_from, native, now_ms, tabs::OpenTab, DownloadSummary, Engine, WindowId, NEW_TAB};
use crate::log_error;

const PROGRESS_EVERY: Duration = Duration::from_millis(250);
const SAVE_EVERY: Duration = Duration::from_secs(1);
const LIST_LIMIT: usize = 500;

pub(super) struct Download {
    /// Database id; negative for private downloads, which are never stored.
    pub record: DownloadRecord,
    pub tab: TabId,
    pub profile: String,
    pub private: bool,
    pub operation: Option<ICoreWebView2DownloadOperation>,
    published: Instant,
    saved: Instant,
}

impl Download {
    pub(super) fn is_active(&self) -> bool {
        self.operation.is_some() && !self.record.state.is_finished()
    }

    /// The browser process running the download is gone.
    pub(super) fn process_lost(&mut self) {
        if self.is_active() {
            self.record.state = DownloadState::Failed;
            self.record.reason = Some("the browser engine crashed".into());
        }
        self.operation = None;
    }
}

fn read_i64(f: impl FnOnce(*mut i64) -> windows::core::Result<()>) -> i64 {
    let mut value = 0;
    if f(&mut value).is_ok() {
        value
    } else {
        0
    }
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

impl Engine {
    pub(super) fn on_download_starting(
        self: &Rc<Self>,
        tab: TabId,
        args: ICoreWebView2DownloadStartingEventArgs,
    ) -> windows::core::Result<()> {
        let Some((profile, private)) = self.profile_of_tab(tab) else { return Ok(()) };
        // SAFETY: UI thread.
        unsafe { args.SetHandled(true)? };
        let operation = unsafe { args.DownloadOperation()? };
        let suggested = PathBuf::from(string_from(|p| unsafe { args.ResultFilePath(p) })?);
        let settings = self.stores.get(&profile).settings.borrow().clone();
        let dir = if settings.download_dir.is_empty() {
            // WebView2 suggests the folder used last, even after the setting
            // went back to the default.
            native::downloads_folder().or_else(|| suggested.parent().map(Path::to_path_buf)).unwrap_or_default()
        } else {
            PathBuf::from(&settings.download_dir)
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log_error!("cannot create the download folder: {e}");
        }
        let name = suggested.file_name().map_or_else(|| "download".into(), |n| n.to_string_lossy().into_owned());
        let path = {
            let s = self.state.borrow();
            unique_path(&dir, &name, |p| s.downloads.iter().any(|d| d.is_active() && Path::new(&d.record.path) == p))
        };
        unsafe { args.SetResultFilePath(&HSTRING::from(path.as_os_str()))? };

        let record = DownloadRecord {
            id: 0,
            url: string_from(|p| unsafe { operation.Uri(p) })?,
            path: path.to_string_lossy().into_owned(),
            mime: string_from(|p| unsafe { operation.MimeType(p) })?,
            total: read_i64(|p| unsafe { operation.TotalBytesToReceive(p) }),
            received: 0,
            state: DownloadState::InProgress,
            reason: None,
            started: now_ms(),
            finished: None,
        };
        let id = self.add_download(tab, profile, private, record, operation.clone());
        self.subscribe_download(id, &operation)?;
        // The navigation that turned into this download ends as "aborted";
        // that is not a failed load.
        if let Some(view) = self.state.borrow_mut().views.get_mut(&tab) {
            view.stopped_navigation = Some(view.navigation_id);
        }

        if settings.ask_download_location {
            // A dialog cannot run inside this event.
            let deferral = unsafe { args.GetDeferral()? };
            let weak = Rc::downgrade(self);
            let owner = self.window_of(tab).and_then(|w| self.hwnd_of(w));
            dispatcher::defer(move || {
                let chosen = native::pick_save_file(owner, &name, Some(&dir.to_string_lossy()));
                // SAFETY: UI thread.
                unsafe {
                    match &chosen {
                        Some(path) => {
                            let _ = args.SetResultFilePath(&HSTRING::from(path.as_os_str()));
                        }
                        None => {
                            let _ = args.SetCancel(true);
                        }
                    }
                    let _ = deferral.Complete();
                }
                if let Some(engine) = weak.upgrade() {
                    engine.download_location_chosen(id, chosen);
                }
            });
        }
        self.after_download_start(tab, id);
        Ok(())
    }

    fn add_download(
        self: &Rc<Self>,
        tab: TabId,
        profile: String,
        private: bool,
        mut record: DownloadRecord,
        operation: ICoreWebView2DownloadOperation,
    ) -> i64 {
        record.id = if private {
            -(self.state.borrow_mut().request_id() as i64)
        } else {
            self.stores.get(&profile).store.add_download(&record).unwrap_or_else(|e| {
                log_error!("cannot record the download: {e}");
                -(self.state.borrow_mut().request_id() as i64)
            })
        };
        let id = record.id;
        let now = Instant::now();
        let download = Download {
            record,
            tab,
            profile,
            private,
            operation: Some(operation),
            published: now,
            saved: now,
        };
        self.state.borrow_mut().downloads.push(download);
        id
    }

    fn subscribe_download(self: &Rc<Self>, id: i64, operation: &ICoreWebView2DownloadOperation) -> windows::core::Result<()> {
        let mut token = 0;
        let weak = Rc::downgrade(self);
        let progress = BytesReceivedChangedEventHandler::create(Box::new(move |_, _| {
            if let Some(engine) = weak.upgrade() {
                engine.on_download_progress(id);
            }
            Ok(())
        }));
        let weak = Rc::downgrade(self);
        let state = StateChangedEventHandler::create(Box::new(move |_, _| {
            if let Some(engine) = weak.upgrade() {
                engine.on_download_state(id);
            }
            Ok(())
        }));
        // SAFETY: UI thread.
        unsafe {
            operation.add_BytesReceivedChanged(&progress, &mut token)?;
            operation.add_StateChanged(&state, &mut token)
        }
    }

    /// Restores the tab that started a download and tells the UI.
    fn after_download_start(self: &Rc<Self>, tab: TabId, id: i64) {
        let (committed, close) = {
            let s = self.state.borrow();
            let committed = s.views.get(&tab).is_some_and(|v| v.committed);
            (committed, !committed && s.close_if_download.contains(&tab))
        };
        if close {
            let weak = Rc::downgrade(self);
            dispatcher::defer(move || {
                if let Some(engine) = weak.upgrade() {
                    engine.close_tab(tab);
                }
            });
        } else if committed {
            if let Some(webview) = self.webview_of(tab) {
                if let (Ok(url), Ok(title)) = (
                    string_from(|p| unsafe { webview.Source(p) }),
                    string_from(|p| unsafe { webview.DocumentTitle(p) }),
                ) {
                    if self.showing(tab) == super::Showing::Web {
                        self.update_tab(tab, |t| {
                            t.url = url;
                            t.title = title;
                            t.loading = false;
                        });
                        self.restore_document_status(tab);
                    }
                }
            }
        } else {
            // A typed download address in an empty tab.
            if let Some(extra) = self.state.borrow_mut().extras.get_mut(&tab) {
                *extra = Default::default();
            }
            self.update_tab(tab, |t| {
                t.url = NEW_TAB.into();
                t.title = "New Tab".into();
                t.loading = false;
                t.status = TabStatus::Ok;
            });
            self.update_history_buttons(tab);
            if let Some(window) = self.window_of(tab) {
                self.show_active(window);
            }
        }
        self.bump(|v| v.downloads += 1);
        if let Some(window) = self.window_of(tab).or_else(|| self.primary_window()) {
            self.ui_event(window, json!({ "type": "downloadStarted", "id": id }));
        }
    }

    fn download_location_chosen(self: &Rc<Self>, id: i64, path: Option<PathBuf>) {
        self.change_download(id, |d| match &path {
            Some(path) => d.record.path = path.to_string_lossy().into_owned(),
            None => {
                d.record.state = DownloadState::Cancelled;
                d.record.finished = Some(now_ms());
                d.operation = None;
            }
        });
        self.save_download(id);
        self.bump(|v| v.downloads += 1);
    }

    fn change_download(&self, id: i64, f: impl FnOnce(&mut Download)) {
        if let Some(d) = self.state.borrow_mut().downloads.iter_mut().find(|d| d.record.id == id) {
            f(d);
        }
    }

    fn save_download(&self, id: i64) {
        let found = {
            let s = self.state.borrow();
            s.downloads.iter().find(|d| d.record.id == id && !d.private).map(|d| (d.profile.clone(), d.record.clone()))
        };
        if let Some((profile, record)) = found {
            if record.id > 0 {
                if let Err(e) = self.stores.get(&profile).store.update_download(&record) {
                    log_error!("cannot save the download: {e}");
                }
            }
        }
    }

    fn on_download_progress(self: &Rc<Self>, id: i64) {
        let Some(operation) = self.download_operation(id) else { return };
        // SAFETY: UI thread.
        let received = read_i64(|p| unsafe { operation.BytesReceived(p) });
        let total = read_i64(|p| unsafe { operation.TotalBytesToReceive(p) });
        let (mut publish, mut save) = (false, false);
        self.change_download(id, |d| {
            d.record.received = received;
            if total > 0 {
                d.record.total = total;
            }
            if d.published.elapsed() >= PROGRESS_EVERY {
                d.published = Instant::now();
                publish = true;
            }
            if d.saved.elapsed() >= SAVE_EVERY {
                d.saved = Instant::now();
                save = true;
            }
        });
        if save {
            self.save_download(id);
        }
        if publish {
            self.bump(|v| v.downloads += 1);
        }
    }

    fn download_operation(&self, id: i64) -> Option<ICoreWebView2DownloadOperation> {
        self.state.borrow().downloads.iter().find(|d| d.record.id == id).and_then(|d| d.operation.clone())
    }

    fn on_download_state(self: &Rc<Self>, id: i64) {
        let Some(operation) = self.download_operation(id) else { return };
        let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
        let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
        let mut can_resume = Default::default();
        // SAFETY: UI thread.
        unsafe {
            let _ = operation.State(&mut state);
            let _ = operation.InterruptReason(&mut reason);
            let _ = operation.CanResume(&mut can_resume);
        }
        let received = read_i64(|p| unsafe { operation.BytesReceived(p) });
        let mapped = match state {
            COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => DownloadState::Completed,
            COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS => DownloadState::InProgress,
            _ if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED => DownloadState::Paused,
            _ if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED => DownloadState::Cancelled,
            _ => DownloadState::Failed,
        };
        let mut tab = None;
        self.change_download(id, |d| {
            tab = Some(d.tab);
            d.record.received = received;
            d.record.state = mapped;
            d.record.reason = (mapped == DownloadState::Failed).then(|| interrupt_reason(reason.0).to_string());
            if mapped == DownloadState::Completed && d.record.total <= 0 {
                d.record.total = received;
            }
            if mapped.is_finished() {
                d.record.finished = Some(now_ms());
                if !(mapped == DownloadState::Failed && can_resume.as_bool()) {
                    d.operation = None;
                }
            }
        });
        self.save_download(id);
        if mapped == DownloadState::Completed {
            self.state.borrow_mut().downloads_attention = true;
        }
        self.bump(|v| v.downloads += 1);
        if mapped.is_finished() {
            if let Some(tab) = tab {
                self.release_detached(tab);
            }
        }
    }

    /// Closes the WebView of a closed tab once its downloads are over.
    fn release_detached(self: &Rc<Self>, tab: TabId) {
        let done = {
            let s = self.state.borrow();
            s.detached.contains(&tab) && !s.downloads.iter().any(|d| d.tab == tab && d.is_active())
        };
        if done {
            let weak = Rc::downgrade(self);
            dispatcher::defer(move || {
                if let Some(engine) = weak.upgrade() {
                    let view = {
                        let mut s = engine.state.borrow_mut();
                        s.detached.remove(&tab);
                        s.views.remove(&tab)
                    };
                    drop(view);
                }
            });
        }
    }

    pub fn download_action(self: &Rc<Self>, window: WindowId, id: i64, action: DownloadAction) -> Result<(), String> {
        let (profile, private) = self.profile_of_window(window).ok_or("no such window")?;
        let operation = self.download_operation(id);
        let record = self.download_record(&profile, private, id).ok_or("no such download")?;
        let failed = |e: windows::core::Error| format!("the download could not be changed: {e}");
        match action {
            DownloadAction::Pause => {
                let op = operation.ok_or("the download is not running")?;
                // SAFETY: UI thread.
                unsafe { op.Pause() }.map_err(failed)?;
            }
            DownloadAction::Resume => {
                let op = operation.ok_or("the download cannot be resumed")?;
                unsafe { op.Resume() }.map_err(failed)?;
            }
            DownloadAction::Cancel => {
                let op = operation.ok_or("the download is not running")?;
                unsafe { op.Cancel() }.map_err(failed)?;
            }
            DownloadAction::Open | DownloadAction::OpenAnyway => {
                if record.state != DownloadState::Completed {
                    return Err("the download is not finished".into());
                }
                if action == DownloadAction::Open && is_dangerous(&record.path) {
                    return Err("confirm".into());
                }
                if !Path::new(&record.path).exists() {
                    return Err("The file was moved or deleted".into());
                }
                native::shell_open(&record.path)?;
            }
            DownloadAction::ShowInFolder => {
                if Path::new(&record.path).exists() {
                    native::show_in_folder(&record.path)?;
                } else if let Some(dir) = Path::new(&record.path).parent() {
                    native::shell_open(&dir.to_string_lossy())?;
                }
            }
            DownloadAction::Remove => {
                if operation.is_some() && !record.state.is_finished() {
                    return Err("cancel the download first".into());
                }
                self.state.borrow_mut().downloads.retain(|d| d.record.id != id);
                if !private && id > 0 {
                    self.stores.get(&profile).store.remove_download(id).map_err(|e| e.to_string())?;
                }
            }
            DownloadAction::Retry => {
                self.open_tab(OpenTab {
                    url: Some(record.url),
                    window: Some(window),
                    background: true,
                    close_if_download: true,
                    ..Default::default()
                });
            }
        }
        self.bump(|v| v.downloads += 1);
        Ok(())
    }

    fn download_record(&self, profile: &str, private: bool, id: i64) -> Option<DownloadRecord> {
        let live = self.state.borrow().downloads.iter().find(|d| d.record.id == id).map(|d| d.record.clone());
        live.or_else(|| {
            if private {
                return None;
            }
            self.stores.get(profile).store.downloads(LIST_LIMIT).ok()?.into_iter().find(|r| r.id == id)
        })
    }

    /// Records shown in a window, newest first.
    fn download_records(&self, window: WindowId) -> Vec<(DownloadRecord, bool)> {
        let Some((profile, private)) = self.profile_of_window(window) else { return Vec::new() };
        let live: Vec<DownloadRecord> = {
            let s = self.state.borrow();
            s.downloads
                .iter()
                .filter(|d| d.profile == profile && d.private == private)
                .map(|d| d.record.clone())
                .collect()
        };
        let mut records: Vec<(DownloadRecord, bool)> = if private {
            Vec::new()
        } else {
            let data = self.stores.get(&profile);
            data.store
                .downloads(LIST_LIMIT)
                .unwrap_or_default()
                .into_iter()
                // Unfinished entries of an earlier run can never continue.
                .map(|mut r| {
                    if !r.state.is_finished() && !live.iter().any(|l| l.id == r.id) {
                        r.state = DownloadState::Failed;
                        r.reason = Some("XIRO was closed".into());
                    }
                    (r, false)
                })
                .collect()
        };
        for record in live {
            let can_change = self.download_operation(record.id).is_some();
            match records.iter_mut().find(|(r, _)| r.id == record.id) {
                Some(entry) => *entry = (record, can_change),
                None => records.push((record, can_change)),
            }
        }
        records.sort_by_key(|a| std::cmp::Reverse(a.0.started));
        records
    }

    pub(super) fn download_list(&self, window: WindowId) -> Value {
        self.state.borrow_mut().downloads_attention = false;
        let list: Vec<Value> = self
            .download_records(window)
            .into_iter()
            .map(|(r, controllable)| {
                json!({
                    "id": r.id,
                    "url": r.url,
                    "path": r.path,
                    "name": file_name(&r.path),
                    "total": r.total,
                    "received": r.received,
                    "state": r.state,
                    "reason": r.reason,
                    "started": r.started,
                    "finished": r.finished,
                    "dangerous": is_dangerous(&r.path),
                    "exists": Path::new(&r.path).exists(),
                    "controllable": controllable,
                })
            })
            .collect();
        Value::Array(list)
    }

    pub(super) fn download_summary(&self, window: WindowId) -> DownloadSummary {
        let Some((profile, private)) = self.profile_of_window(window) else { return DownloadSummary::default() };
        let s = self.state.borrow();
        let active: Vec<&Download> =
            s.downloads.iter().filter(|d| d.profile == profile && d.private == private && d.is_active()).collect();
        let total: i64 = active.iter().map(|d| d.record.total.max(0)).sum();
        let received: i64 = active.iter().filter(|d| d.record.total > 0).map(|d| d.record.received).sum();
        DownloadSummary {
            active: active.len(),
            progress: (total > 0).then(|| (received as f64 / total as f64).clamp(0.0, 1.0)),
            attention: s.downloads_attention,
        }
    }

    /// Removes finished entries from the list (not the files).
    pub fn clear_downloads(self: &Rc<Self>, window: WindowId, since: i64) {
        let Some((profile, private)) = self.profile_of_window(window) else { return };
        self.state.borrow_mut().downloads.retain(|d| {
            d.is_active() || d.profile != profile || d.private != private || d.record.started < since
        });
        if !private {
            if let Err(e) = self.stores.get(&profile).store.clear_downloads(since) {
                log_error!("cannot clear downloads: {e}");
            }
        }
        self.bump(|v| v.downloads += 1);
    }

    pub fn open_downloads_folder(&self, window: WindowId) -> Result<(), String> {
        let (profile, _) = self.profile_of_window(window).ok_or("no such window")?;
        let configured = self.stores.get(&profile).settings.borrow().download_dir.clone();
        let dir = if configured.is_empty() {
            native::downloads_folder().ok_or("Windows did not report a Downloads folder")?
        } else {
            PathBuf::from(configured)
        };
        native::shell_open(&dir.to_string_lossy())
    }
}

/// `COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON` in words.
fn interrupt_reason(code: i32) -> &'static str {
    match code {
        1 => "file error",
        2 => "access denied",
        3 => "disk full",
        4 => "file name too long",
        5 => "file too large",
        6 => "blocked: it looked malicious",
        7 => "temporary file error",
        8 => "blocked by policy",
        9 => "security check failed",
        10 | 24 => "incomplete file",
        11 => "file check failed",
        12 => "network failed",
        13 => "network timed out",
        14 => "network disconnected",
        15 => "server unavailable",
        17 => "server error",
        18 => "server does not allow resuming",
        19 => "bad server content",
        20 => "sign-in required",
        21 => "certificate problem",
        22 => "forbidden by the server",
        16 | 23 => "unexpected server response",
        25 => "cross-origin redirect",
        27 => "XIRO was closed",
        29 => "the download process crashed",
        _ => "failed",
    }
}
