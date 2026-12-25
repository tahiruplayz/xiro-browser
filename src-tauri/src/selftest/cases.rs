//! Core cases: independent WebViews, isolation, navigation, input, the
//! toolbar, resource release and crash recovery. Later cases reuse tabs A and B.

use std::{
    collections::BTreeMap,
    net::TcpListener,
    time::{Duration, Instant},
};

use serde::Serialize;
use serde_json::{json, Value};
use tauri::Manager;
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::{
        Input::KeyboardAndMouse::{
            MapVirtualKeyW, SendInput, SetFocus, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
            KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY, VK_CONTROL, VK_OEM_PLUS, VK_SHIFT, VK_TAB,
        },
        WindowsAndMessaging::{GetForegroundWindow, IsWindow, SendMessageW, WA_ACTIVE, WM_ACTIVATE, WS_CLIPSIBLINGS},
    },
};
use xiro_core::tabs::{Tab, TabId, TabStatus};

use super::{
    harness::{as_text, sleep_ms, Harness, LOAD, MAIN, SHORT},
    report::Case,
    server::PORT,
    Abort, CaseResult, Ctx,
};
use crate::engine::{self, process::HostStats, EngineStatus};

// ------------------------------------------------------------------ helpers

/// Waits for a tab that is not in `before` and was opened by `opener`.
fn new_child(h: &Harness, before: &[TabId], opener: TabId) -> Result<TabId, String> {
    h.wait("a new tab", LOAD, || {
        let snapshot = h.snapshot()?;
        Ok(snapshot.tabs.iter().find(|t| !before.contains(&t.id) && t.opener == Some(opener)).map(|t| t.id))
    })
}

pub(super) fn history_flags(h: &Harness, c: &mut Case, what: &str, id: TabId, back: bool, forward: bool) {
    let result = h.wait("history state", SHORT, || {
        let t = h.tab(id)?;
        Ok((t.can_go_back == back && t.can_go_forward == forward).then_some(()))
    });
    let detail = h.tab(id).map(|t| format!("canGoBack={} canGoForward={}", t.can_go_back, t.can_go_forward));
    c.check(what, result.is_ok(), detail.unwrap_or_else(|e| e));
}

pub(super) fn outcome<T>(result: &Result<T, String>, ok: impl std::fmt::Display) -> String {
    match result {
        Ok(_) => ok.to_string(),
        Err(e) => e.clone(),
    }
}

/// What the tab strip shows for a tab.
fn label(tab: &Tab) -> String {
    if tab.title.is_empty() {
        tab.url.clone()
    } else {
        tab.title.clone()
    }
}

pub(super) fn text_content(h: &Harness, id: TabId) -> Result<String, String> {
    h.eval_str(id, "document.getElementById('c').textContent")
}

fn chrome_focus(h: &Harness) -> Result<String, String> {
    Ok(as_text(h.chrome(MAIN, "document.activeElement?.getAttribute('aria-label') ?? null")?))
}

pub(super) fn wait_address_focus(h: &Harness) -> Result<(), String> {
    h.wait("address bar focus", SHORT, || Ok((chrome_focus(h)? == "Address").then_some(())))
}

// -------------------------------------------------------------------- cases

pub(super) fn engine_ready(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let status = h.wait("the engine to start", LOAD, || {
        Ok(Some(h.snapshot()?.engine).filter(|s| *s != EngineStatus::Starting))
    })?;
    match status {
        EngineStatus::Ready { runtime_version } => {
            c.check("WebView2 environment created", true, format!("runtime {runtime_version}"));
            ctx.runtime_version = Some(runtime_version);
        }
        other => return Err(Abort::Fail(format!("{other:?}"))),
    }
    h.wait_ui(MAIN)?;
    c.check("the window's toolbar UI loaded", true, "tab strip rendered");
    let urls: Vec<String> = h.snapshot()?.tabs.iter().map(|t| t.url.clone()).collect();
    c.equals("starts with the new tab page", urls, vec![engine::NEW_TAB.to_string()]);
    c.equals("a XIRO page needs no web WebView", h.ui(|e| e.view_count())?, 0);
    h.wait_chrome(MAIN, "the new tab page", "document.querySelector('main.page h1')?.textContent === 'XIRO'")?;
    c.check("the new tab page is drawn by the UI", true, "XIRO");
    Ok(())
}

pub(super) fn independent_webviews(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let initial = h.ids()?;
    let url_a = h.url("/page?name=alpha");
    let url_b = h.url_on("localhost", "/page?name=bravo");
    let a = h.open(url_a.clone(), false)?;
    let b = h.open(url_b.clone(), true)?;
    ctx.a = Some(a);
    ctx.b = Some(b);
    h.wait_page(a, &url_a)?;
    h.wait_page(b, &url_b)?;
    for id in initial {
        h.close(id)?;
    }

    let (views, windows, hwnd_a, hwnd_b, pid_a, pid_b) = h.ui(move |e| {
        (
            e.view_count(),
            e.tab_hosts(MAIN),
            e.host_window(a),
            e.host_window(b),
            e.browser_process_id(a),
            e.browser_process_id(b),
        )
    })?;
    c.equals("WebView2 controllers", views, 2);
    c.equals("tab windows inside the one XIRO window", windows, 2);
    let stack = h.ui(|e| e.child_windows(MAIN))?;
    let toolbar = h.toolbar_hwnd(MAIN)?;
    let tab = stack.iter().position(|w| Some(w.0) == hwnd_a);
    let chrome = stack.iter().position(|w| w.0 == toolbar);
    c.check(
        "the active tab is stacked above the toolbar WebView",
        tab.is_some() && chrome.is_some() && tab < chrome,
        format!("positions from the top: tab {tab:?}, toolbar {chrome:?}"),
    );
    c.check(
        "the toolbar WebView cannot paint over tabs (WS_CLIPSIBLINGS)",
        chrome.is_some_and(|i| stack[i].2 & WS_CLIPSIBLINGS.0 != 0),
        format!("toolbar style {:?}", chrome.map(|i| format!("{:#010x}", stack[i].2))),
    );
    c.check("each tab has its own native window", hwnd_a.is_some() && hwnd_a != hwnd_b, format!("{hwnd_a:?} and {hwnd_b:?}"));
    c.equals("document in tab A", h.eval_str(a, "document.title + ' @ ' + location.host")?, format!("alpha @ 127.0.0.1:{PORT}"));
    c.equals("document in tab B", h.eval_str(b, "document.title + ' @ ' + location.host")?, format!("bravo @ localhost:{PORT}"));
    let titles = h.wait("tab titles", SHORT, || {
        let titles: Vec<String> = h.snapshot()?.tabs.iter().map(|t| t.title.clone()).collect();
        Ok((titles == ["alpha", "bravo"]).then_some(titles))
    });
    c.check("tab model tracks each title", titles.is_ok(), outcome(&titles, "alpha, bravo"));
    c.equals("B opened in the background, A stays active", h.snapshot()?.active, Some(a));
    // The taskbar and Alt+Tab show the window title.
    let title = h.wait("the window title", SHORT, || {
        let window = h.app.get_window(&MAIN.label()).ok_or("no main window")?;
        let title = window.title().map_err(|e| e.to_string())?;
        Ok((title == "alpha — XIRO").then_some(title))
    });
    c.check("the window is titled after the selected tab", title.is_ok(), outcome(&title, "alpha — XIRO"));
    c.note(format!("both tabs share one browser process: {}", pid_a.is_some() && pid_a == pid_b));
    Ok(())
}

pub(super) fn renderer_processes(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let (a, b) = (ctx.a()?, ctx.b()?);
    let (url_a, url_b) = (h.tab(a)?.url, h.tab(b)?.url);
    let processes = h.processes()?;
    c.measure("processes", &processes);
    if processes.iter().all(|p| p.frames.is_empty()) {
        return Err(Abort::Skip("this runtime does not report which frames each renderer hosts".into()));
    }
    let (pa, pb) = (h.renderer_of(&url_a)?, h.renderer_of(&url_b)?);
    c.check("tab A has a renderer process", pa.is_some(), format!("{pa:?}"));
    c.check("tab B has a renderer process", pb.is_some(), format!("{pb:?}"));
    c.check("different sites use different renderer processes", pa.is_some() && pa != pb, format!("A={pa:?} B={pb:?}"));
    Ok(())
}

pub(super) fn switching_preserves_state(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let (a, b) = (ctx.a()?, ctx.b()?);
    h.activate(a)?;
    let load_a = h.eval_str(
        a,
        "document.getElementById('field').value = 'typed in alpha'; window.__state = 'alpha-state';\
         sessionStorage.setItem('s', 'alpha-session'); scrollTo(0, 700); window.__loadId",
    )?;
    let load_b = h.eval_str(b, "document.getElementById('field').value = 'typed in bravo'; scrollTo(0, 300); window.__loadId")?;

    let mut good = 0;
    for i in 0..6 {
        let (shown, hidden) = if i % 2 == 0 { (b, a) } else { (a, b) };
        h.activate(shown)?;
        let result = h.wait("visibility to follow the active tab", SHORT, || {
            let native = h
                .ui(|e| e.visibility_report(MAIN))?
                .iter()
                .all(|(id, controller, window)| *controller == Some(*id == shown) && *window == (*id == shown));
            let page = h.eval_str(shown, "document.visibilityState")? == "visible"
                && h.eval_str(hidden, "document.visibilityState")? == "hidden";
            Ok((native && page).then_some(()))
        });
        match result {
            Ok(()) => good += 1,
            Err(e) => c.check(format!("switch {}", i + 1), false, e),
        }
    }
    c.equals("switches where only the active tab was visible (native and page)", good, 6);

    h.activate(b)?;
    let before = h.eval(a, "window.__ticks")?.as_u64().unwrap_or(0);
    sleep_ms(2500);
    let after = h.eval(a, "window.__ticks")?.as_u64().unwrap_or(0);
    c.check("a hidden tab keeps running", after > before, format!("timer ticks {before} → {after} in 2.5 s (background timers are throttled)"));
    h.activate(a)?;

    let state_a = h.eval_str(a, "[window.__loadId, window.__state, document.getElementById('field').value, sessionStorage.getItem('s'), Math.round(scrollY)].join('|')")?;
    c.equals("tab A: same document, JS state, form input, sessionStorage, scroll", state_a, format!("{load_a}|alpha-state|typed in alpha|alpha-session|700"));
    let state_b = h.eval_str(b, "[window.__loadId, document.getElementById('field').value, Math.round(scrollY)].join('|')")?;
    c.equals("tab B: same document, form input, scroll", state_b, format!("{load_b}|typed in bravo|300"));
    Ok(())
}

pub(super) fn navigation_independence(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let (a, b) = (ctx.a()?, ctx.b()?);
    h.activate(a)?;
    let b_before = h.tab(b)?;
    let b_load = h.eval_str(b, "window.__loadId")?;
    let first = h.tab(a)?.url;
    let second = h.url("/page?name=alpha-2");
    let third = h.url("/page?name=alpha-3");
    history_flags(h, c, "a fresh tab has no history", a, false, false);

    h.navigate_and_load(a, &second)?;
    h.navigate_and_load(a, &third)?;
    history_flags(h, c, "after two navigations A can go back", a, true, false);
    h.command(MAIN, json!({ "type": "goBack", "id": a }))?;
    h.wait_page(a, &second)?;
    history_flags(h, c, "back once", a, true, true);
    h.command(MAIN, json!({ "type": "goBack", "id": a }))?;
    h.wait_page(a, &first)?;
    history_flags(h, c, "back twice reaches the first page", a, false, true);
    h.command(MAIN, json!({ "type": "goForward", "id": a }))?;
    h.wait_page(a, &second)?;
    history_flags(h, c, "forward once", a, true, true);
    c.equals("tab A shows page 2", h.eval_str(a, "document.title")?, "alpha-2".to_string());

    let b_after = h.tab(b)?;
    c.equals("tab B URL unchanged", b_after.url.clone(), b_before.url);
    c.equals("tab B title unchanged", b_after.title.clone(), b_before.title);
    c.equals("tab B was not reloaded", h.eval_str(b, "window.__loadId")?, b_load);
    history_flags(h, c, "tab B history unaffected", b, false, false);
    Ok(())
}

pub(super) fn cookies_and_storage(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let (a, b) = (ctx.a()?, ctx.b()?);
    h.activate(a)?;
    h.navigate_and_load(a, &h.url("/login?user=alice"))?;
    h.eval(a, "localStorage.setItem('xiro-k', 'v1')")?;

    let reader = h.open_and_load(h.url("/cookies"))?;
    let cookies = text_content(h, reader)?;
    c.check("a new tab sends tab A's HttpOnly session cookie", cookies.contains("session=alice"), &cookies);
    c.check("persistent cookie is shared too", cookies.contains("pref=dark"), &cookies);
    c.equals("localStorage is shared (same origin)", h.eval_str(reader, "localStorage.getItem('xiro-k')")?, "v1".to_string());
    h.close(reader)?;

    h.navigate_and_load(b, &h.url_on("localhost", "/cookies"))?;
    let other = text_content(h, b)?;
    c.check("cookies are not sent to a different site", !other.contains("session=alice"), format!("localhost received {other:?}"));
    c.equals("localStorage is not visible to a different origin", h.eval_str(b, "String(localStorage.getItem('xiro-k'))")?, "null".to_string());
    Ok(())
}

pub(super) fn redirects_errors_reload_stop(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let b = ctx.b()?;
    h.activate(b)?;
    let target = h.url("/page?name=redirected");
    h.navigate(b, &h.url("/redirect?to=%2Fpage%3Fname%3Dredirected"))?;
    h.wait_page(b, &target)?;
    c.check("a redirect ends on the final URL", true, &target);

    // Bind a free port and close it again, so nothing is listening there.
    let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
    h.navigate(b, &format!("http://127.0.0.1:{port}/"))?;
    let status = h.wait("an error status", LOAD, || {
        let t = h.tab(b)?;
        Ok((!t.loading && t.status != TabStatus::Ok).then_some(t.status))
    })?;
    c.check("an unreachable server is reported as an error", matches!(status, TabStatus::Error { .. }), format!("{status:?}"));

    h.navigate_and_load(b, &h.url("/missing"))?;
    c.equals("HTTP 404 shows the server's page, not a browser error", h.tab(b)?.status, TabStatus::Ok);

    h.navigate_and_load(b, &h.url("/page?name=reload-me"))?;
    let first = h.eval_str(b, "window.__loadId")?;
    h.command(MAIN, json!({ "type": "reload", "id": b }))?;
    let reloaded = h.wait("the reload", LOAD, || {
        let id = h.eval_str(b, "String(window.__loadId)")?;
        Ok((id != first && id != "undefined" && !h.tab(b)?.loading).then_some(()))
    });
    c.check("reload loads a new document", reloaded.is_ok(), outcome(&reloaded, "new document"));

    h.navigate(b, &h.url("/slow"))?;
    h.wait("the slow load to start", SHORT, || Ok(h.tab(b)?.loading.then_some(())))?;
    h.command(MAIN, json!({ "type": "stop", "id": b }))?;
    sleep_ms(700);
    let t = h.tab(b)?;
    c.check("stop ends loading without an error", !t.loading && t.status == TabStatus::Ok, format!("loading={} status={:?} url={}", t.loading, t.status, t.url));
    h.navigate_and_load(b, &h.url_on("localhost", "/page?name=bravo"))?;
    Ok(())
}

pub(super) fn blocked_navigations(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let a = ctx.a()?;
    h.activate(a)?;
    let page = h.url("/page?name=locked");
    h.navigate_and_load(a, &page)?;
    let load = h.eval_str(a, "window.__loadId")?;
    let unchanged = |c: &mut Case, what: &str| -> Result<(), String> {
        let t = h.tab(a)?;
        let same = h.eval_str(a, "window.__loadId")? == load && t.url == page && !t.loading && t.status == TabStatus::Ok;
        c.check(what, same, format!("url={} status={:?}", t.url, t.status));
        Ok(())
    };
    h.eval(a, "setTimeout(() => { location.href = 'http://tauri.localhost/index.html'; }, 0); 1")?;
    sleep_ms(1500);
    unchanged(c, "a page cannot navigate to the app origin")?;
    let refused = h.navigate(a, "file:///C:/Windows/win.ini");
    c.check("the address bar refuses local files", refused.is_err(), format!("{refused:?}"));
    sleep_ms(500);
    unchanged(c, "no local file was opened")?;
    Ok(())
}

pub(super) fn no_host_access(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let a = ctx.a()?;
    h.activate(a)?;
    let globals = h.eval_str(a, "[typeof window.__TAURI_INTERNALS__, typeof window.__TAURI__, typeof window.ipc].join()")?;
    c.equals("no Tauri IPC objects in web content", globals, "undefined,undefined,undefined".to_string());
    let settings = h.ui(move |e| e.content_channel_settings(a))?;
    c.equals("(web messages, host objects) are disabled", settings, Some((false, false)));
    let fetched = h.eval_str(
        a,
        "fetch('http://ipc.localhost/browser_query', { method: 'POST', mode: 'no-cors', body: '{}' }).then(() => 'reached', () => 'unreachable')",
    )?;
    c.equals("the app's IPC protocol is unreachable from web content", fetched, "unreachable".to_string());
    Ok(())
}

pub(super) fn popup_window_open(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let a = ctx.a()?;
    h.activate(a)?;
    h.navigate_and_load(a, &h.url("/page?name=opener"))?;
    h.eval(a, "sessionStorage.setItem('from-opener', 'yes'); window.__msg = undefined; 1")?;
    let before = h.ids()?;
    let handle = h.eval_gesture(a, "window.__popup = window.open('/page?name=popup'); !!window.__popup")?;
    c.equals("window.open returns a window handle", handle, json!(true));

    let popup = new_child(h, &before, a)?;
    h.wait_page(popup, &h.url("/page?name=popup"))?;
    c.equals("the popup tab is active", h.snapshot()?.active, Some(popup));
    c.equals("the popup can script its opener", h.eval_str(popup, "window.opener ? window.opener.document.title : 'null'")?, "opener".to_string());
    c.equals("sessionStorage is copied to the popup", h.eval_str(popup, "String(sessionStorage.getItem('from-opener'))")?, "yes".to_string());
    h.eval(popup, "window.opener.postMessage('hello from popup', '*'); 1")?;
    let message = h.wait("postMessage", SHORT, || {
        Ok((h.eval_str(a, "String(window.__msg)")? == "hello from popup").then_some(()))
    });
    c.check("the popup can postMessage its opener", message.is_ok(), outcome(&message, "received"));
    c.equals("the opener sees the popup as open", h.eval_str(a, "String(window.__popup.closed)")?, "false".to_string());
    c.equals("the popup has no host access either", h.eval_str(popup, "typeof window.__TAURI_INTERNALS__")?, "undefined".to_string());

    // The reply can be lost because the page closes; the tab list is what counts.
    let _ = h.eval(popup, "setTimeout(() => window.close(), 0); 1");
    let closed = h.wait("window.close()", SHORT, || Ok((!h.ids()?.contains(&popup)).then_some(())));
    c.check("window.close() closes the popup tab", closed.is_ok(), outcome(&closed, "closed"));
    c.equals("the opener tab becomes active again", h.snapshot()?.active, Some(a));
    let seen = h.wait("opener to see it closed", SHORT, || {
        Ok((h.eval_str(a, "String(window.__popup.closed)")? == "true").then_some(()))
    });
    c.check("the opener sees the popup as closed", seen.is_ok(), outcome(&seen, "closed"));
    Ok(())
}

pub(super) fn popup_target_blank(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let a = ctx.a()?;
    h.activate(a)?;
    let page = h.url("/page?name=links");
    h.navigate_and_load(a, &page)?;
    h.command(MAIN, json!({ "type": "focusContent" }))?;
    // Chromium ignores input until a new page has painted, so wait for frames.
    h.eval(a, "new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done(1))))")?;
    let point = h.eval(a, "(() => { const r = document.getElementById('blank').getBoundingClientRect(); window.__clicks = 0; addEventListener('click', () => window.__clicks++, true); return [r.x + r.width / 2, r.y + r.height / 2]; })()")?;
    let before = h.ids()?;
    for (kind, buttons) in [("mouseMoved", 0), ("mousePressed", 1), ("mouseReleased", 0)] {
        let button = if kind == "mouseMoved" { "none" } else { "left" };
        h.cdp(a, "Input.dispatchMouseEvent", json!({ "type": kind, "x": point[0], "y": point[1], "button": button, "buttons": buttons, "clickCount": 1 }))?;
    }
    let child = new_child(h, &before, a).map_err(|e| {
        let clicks = h.eval_str(a, "String(window.__clicks)").unwrap_or_else(|e| e);
        let blocked = h.tab(a).map(|t| t.blocked_popups).unwrap_or(0);
        format!("{e}; clicks seen by the page: {clicks}, popups blocked: {blocked}, point: {point}")
    })?;
    let child_url = h.url("/page?name=links-blank");
    h.wait_page(child, &child_url)?;
    c.check("clicking a target=_blank link opens a tab", true, &child_url);
    c.equals("link tabs get no window.opener (Chromium's noopener default)", h.eval_str(child, "String(window.opener)")?, "null".to_string());
    c.equals("the opener tab did not navigate", h.tab(a)?.url, page);
    h.close(child)?;
    Ok(())
}

pub(super) fn popup_blocked(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let b = ctx.b()?;
    h.activate(b)?;
    // A fresh document has no earlier user activation.
    h.navigate_and_load(b, &h.url_on("localhost", "/page?name=no-gesture"))?;
    let before = h.ids()?.len();
    let blocked = h.tab(b)?.blocked_popups;
    let result = h.eval_str(b, "String(window.open('/page?name=ad'))")?;
    c.equals("window.open without a user gesture returns null", result, "null".to_string());
    sleep_ms(1000);
    c.equals("no tab was opened", h.ids()?.len(), before);
    c.equals("the blocked popup is counted on the tab", h.tab(b)?.blocked_popups, blocked + 1);
    Ok(())
}

// ----------------------------------------------------------------- keyboard

fn send_keys(keys: &[u16]) -> Result<(), String> {
    let input = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                // SAFETY: pure lookup.
                wScan: unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) } as u16,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let mut inputs: Vec<INPUT> = keys.iter().map(|&k| input(k, false)).collect();
    inputs.extend(keys.iter().rev().map(|&k| input(k, true)));
    // SAFETY: valid array and structure size.
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    (sent as usize == inputs.len()).then_some(()).ok_or_else(|| "SendInput failed".into())
}

pub(super) fn keyboard_shortcuts(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let a = ctx.a()?;
    ctx.b()?;
    let window = h.app.get_window(&MAIN.label()).ok_or("no main window".to_string())?;
    window.set_focus().map_err(|e| e.to_string())?;
    let focus_page = || -> Result<(), String> {
        h.activate(a)?;
        h.command(MAIN, json!({ "type": "focusContent" }))?;
        sleep_ms(500);
        Ok(())
    };
    focus_page()?;
    let hwnd = h.ui(|e| e.window_hwnd(MAIN))?;
    // SAFETY: no arguments.
    let foreground = unsafe { GetForegroundWindow() }.0 as isize;
    c.note(format!("window in foreground: {}", hwnd == Some(foreground)));
    let start = h.ids()?.len();
    let count = |n: usize| h.wait("the tab count", SHORT, || Ok((h.ids()?.len() == n).then_some(())));
    let active_url = |url: &str| {
        h.wait(url, SHORT, || {
            let s = h.snapshot()?;
            Ok(s.active.and_then(|id| s.tab(id)).is_some_and(|t| t.url == url).then_some(()))
        })
    };

    send_keys(&[VK_CONTROL.0, u16::from(b'T')])?;
    let opened = count(start + 1);
    c.check("Ctrl+T in web content opens a tab", opened.is_ok(), outcome(&opened, "opened"));
    let focused = wait_address_focus(h);
    c.check("Ctrl+T moves focus to the address bar", focused.is_ok(), outcome(&focused, "focused"));
    sleep_ms(300);
    send_keys(&[VK_CONTROL.0, u16::from(b'W')])?;
    let closed = count(start);
    c.check("Ctrl+W in the toolbar closes the tab", closed.is_ok(), outcome(&closed, "closed"));

    focus_page()?;
    send_keys(&[VK_CONTROL.0, VK_TAB.0])?;
    let next = h.wait("Ctrl+Tab", SHORT, || Ok(h.snapshot()?.active.filter(|x| *x != a)));
    c.check("Ctrl+Tab in web content switches tab", next.is_ok(), outcome(&next, "switched"));
    sleep_ms(500);
    send_keys(&[VK_CONTROL.0, VK_SHIFT.0, VK_TAB.0])?;
    let back = h.wait("Ctrl+Shift+Tab", SHORT, || Ok((h.snapshot()?.active == Some(a)).then_some(())));
    c.check("Ctrl+Shift+Tab switches back", back.is_ok(), outcome(&back, "switched back"));

    focus_page()?;
    send_keys(&[VK_CONTROL.0, u16::from(b'L')])?;
    let address = wait_address_focus(h);
    c.check("Ctrl+L in web content focuses the address bar", address.is_ok(), outcome(&address, "focused"));

    // What a closed file dialog or Alt+Tab leaves behind while the toolbar
    // was in use: the window itself has the focus, and no WebView.
    h.ui(|e| {
        if let Some(hwnd) = e.window_hwnd(MAIN).map(|w| HWND(w as *mut _)) {
            // SAFETY: our own window, on its thread.
            unsafe {
                let _ = SetFocus(Some(hwnd));
                SendMessageW(hwnd, WM_ACTIVATE, Some(WPARAM(WA_ACTIVE as usize)), Some(LPARAM(0)));
            }
        }
    })?;
    sleep_ms(500);
    send_keys(&[VK_CONTROL.0, u16::from(b'T')])?;
    let opened = count(start + 1);
    c.check("shortcuts work after the window itself had the focus", opened.is_ok(), outcome(&opened, "opened"));
    if opened.is_ok() {
        sleep_ms(300);
        send_keys(&[VK_CONTROL.0, u16::from(b'W')])?;
        count(start)?;
    }

    focus_page()?;
    send_keys(&[VK_CONTROL.0, VK_OEM_PLUS.0])?;
    let zoomed = h.wait("zoom", SHORT, || Ok(((h.tab(a)?.zoom - 1.1).abs() < 0.001).then_some(())));
    c.check("Ctrl+= zooms the page", zoomed.is_ok(), outcome(&zoomed, "110%"));
    send_keys(&[VK_CONTROL.0, u16::from(b'0')])?;
    let reset = h.wait("zoom reset", SHORT, || Ok(((h.tab(a)?.zoom - 1.0).abs() < 0.001).then_some(())));
    c.check("Ctrl+0 resets the zoom", reset.is_ok(), outcome(&reset, "100%"));

    send_keys(&[VK_CONTROL.0, u16::from(b'H')])?;
    let history = active_url("xiro://history");
    c.check("Ctrl+H opens History", history.is_ok(), outcome(&history, "xiro://history"));
    sleep_ms(300);
    send_keys(&[VK_CONTROL.0, u16::from(b'W')])?;
    let closed = count(start);
    c.check("Ctrl+W closes it", closed.is_ok(), outcome(&closed, "closed"));
    sleep_ms(300);
    send_keys(&[VK_CONTROL.0, VK_SHIFT.0, u16::from(b'T')])?;
    let reopened = active_url("xiro://history");
    c.check("Ctrl+Shift+T reopens the closed tab", reopened.is_ok(), outcome(&reopened, "xiro://history"));
    let extra = h.snapshot()?.active.filter(|&id| id != a);
    if let (Ok(()), Some(id)) = (&reopened, extra) {
        h.close(id)?;
    }
    focus_page()?;
    Ok(())
}

// ------------------------------------------------------------------ toolbar

/// Types into the address bar as a person would, then presses Enter.
fn submit_address(h: &Harness, text: &str) -> Result<(), String> {
    let literal = Value::from(text).to_string();
    h.chrome(MAIN, &format!(
        "(() => {{ const i = document.querySelector('[aria-label=\"Address\"]'); i.focus();\
         const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;\
         set.call(i, {literal}); i.dispatchEvent(new Event('input', {{ bubbles: true }})); return i.value; }})()"
    ))?;
    // Submit on a later turn so React has re-rendered with the new value.
    h.chrome(MAIN, "new Promise((done) => setTimeout(() => { document.querySelector('form.address').requestSubmit(); done(1); }, 100))")?;
    Ok(())
}

/// Waits until the toolbar shows the engine's tabs with `id` selected and `url`
/// in the address bar. A person cannot type before that; a test can.
fn wait_toolbar(h: &Harness, id: TabId, url: &str) -> Result<(), String> {
    h.wait("the toolbar to catch up with the engine", SHORT, || {
        let snapshot = h.snapshot()?;
        let index = snapshot.tabs.iter().position(|t| t.id == id);
        let shown = as_text(h.chrome(MAIN,
            "JSON.stringify([[...document.querySelectorAll('[role=tab]')].findIndex((t) => t.getAttribute('aria-selected') === 'true'), document.querySelectorAll('[role=tab]').length, document.querySelector('[aria-label=\"Address\"]').value])",
        )?);
        let expected = json!([index, snapshot.tabs.len(), url]).to_string();
        Ok((snapshot.active == Some(id) && shown == expected).then_some(()))
    })
}

fn click_toolbar(h: &Harness, name: &str) -> Result<(), String> {
    h.wait_chrome(MAIN, &format!("the {name} button to be enabled"), &format!("!document.querySelector('[aria-label=\"{name}\"]').disabled"))?;
    h.chrome(MAIN, &format!("document.querySelector('[aria-label=\"{name}\"]').click(); 1"))?;
    Ok(())
}

pub(super) fn chrome_ui(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let a = ctx.a()?;
    h.activate(a)?;
    let strip = h.wait("the tab strip to match", SHORT, || {
        let expected: Vec<String> = h.snapshot()?.tabs.iter().map(label).collect();
        let shown = as_text(h.chrome(MAIN, "JSON.stringify([...document.querySelectorAll('[role=tab] .tab-title')].map((e) => e.textContent))")?);
        let shown: Vec<String> = serde_json::from_str(&shown).map_err(|e| e.to_string())?;
        Ok((shown == expected).then_some(shown))
    });
    c.check("the tab strip shows every tab", strip.is_ok(), outcome(&strip, format!("{strip:?}")));

    let before = h.ids()?;
    h.chrome(MAIN, "document.querySelector('[aria-label=\"New tab\"]').click(); 1")?;
    let tab = h.wait("the new tab button", SHORT, || Ok(h.ids()?.into_iter().find(|t| !before.contains(t))))?;
    c.check("the New tab button opens a tab (React → IPC → engine)", true, format!("tab {}", tab.0));
    let focused = wait_address_focus(h);
    c.check("... with the address bar focused", focused.is_ok(), outcome(&focused, "focused"));

    let first = h.url("/page?name=typed");
    wait_toolbar(h, tab, "")?;
    submit_address(h, first.trim_start_matches("http://"))?;
    h.wait_page(tab, &first)?;
    c.check("the address bar loads an address typed without scheme", true, &first);
    let second = h.url("/page?name=typed-2");
    wait_toolbar(h, tab, &first)?;
    submit_address(h, &second)?;
    h.wait_page(tab, &second)?;
    let shown = h.wait("the address bar to update", SHORT, || {
        let value = as_text(h.chrome(MAIN, "document.querySelector('[aria-label=\"Address\"]').value")?);
        Ok((value == second).then_some(()))
    });
    c.check("the address bar shows the current URL", shown.is_ok(), outcome(&shown, &second));

    click_toolbar(h, "Back")?;
    h.wait_page(tab, &first)?;
    c.check("Back button", true, &first);
    click_toolbar(h, "Forward")?;
    h.wait_page(tab, &second)?;
    c.check("Forward button", true, &second);

    let index_of = |id: TabId| -> Result<usize, String> {
        h.snapshot()?.tabs.iter().position(|t| t.id == id).ok_or_else(|| "tab missing".into())
    };
    let i = index_of(a)?;
    h.chrome(MAIN, &format!("document.querySelectorAll('[role=tab]')[{i}].dispatchEvent(new MouseEvent('mousedown', {{ bubbles: true, button: 0 }})); 1"))?;
    let activated = h.wait("tab click", SHORT, || Ok((h.snapshot()?.active == Some(a)).then_some(())));
    c.check("clicking a tab activates it", activated.is_ok(), outcome(&activated, "activated"));
    let i = index_of(tab)?;
    h.chrome(MAIN, &format!("document.querySelectorAll('[role=tab]')[{i}].querySelector('[aria-label=\"Close tab\"]').click(); 1"))?;
    let closed = h.wait("close button", SHORT, || Ok((!h.ids()?.contains(&tab)).then_some(())));
    c.check("the × button closes a tab", closed.is_ok(), outcome(&closed, "closed"));

    let window = h.app.get_window(&MAIN.label()).ok_or("no main window".to_string())?;
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let size = window.inner_size().map_err(|e| e.to_string())?;
    let layout = h.wait("the page to sit below the toolbar", SHORT, || {
        let chrome_css = h.chrome(MAIN, "document.querySelector('.chrome').getBoundingClientRect().height")?.as_f64().unwrap_or(0.0);
        let top = (chrome_css * scale).round() as i32;
        let expected = (0, top, size.width as i32, size.height as i32 - top);
        let rect = h.ui(move |e| e.host_rect(a))?;
        if rect != Some(expected) {
            return Err(format!("got {rect:?}, expected {expected:?}"));
        }
        Ok(Some(expected))
    });
    c.check("web content sits exactly below the toolbar (x, y, w, h)", layout.is_ok(), outcome(&layout, format!("{layout:?}")));

    for command in ["plugin:window|close", "plugin:webview|create_webview_window"] {
        let result = as_text(h.chrome(MAIN, &format!(
            "window.__TAURI_INTERNALS__.invoke('{command}', {{}}).then(() => 'allowed', () => 'denied')"
        ))?);
        c.equals(format!("the toolbar UI may not call {command}"), result, "denied".to_string());
    }
    Ok(())
}

// ---------------------------------------------------------------- resources

#[derive(Debug, Clone, Serialize)]
struct Counts {
    views: usize,
    windows: usize,
    processes: usize,
    processes_by_kind: BTreeMap<&'static str, usize>,
    host: HostStats,
    webview_private_bytes: u64,
}

fn counts(h: &Harness) -> Result<Counts, String> {
    let (views, windows) = h.ui(|e| (e.view_count(), e.tab_hosts(MAIN)))?;
    let processes = h.processes()?;
    let mut processes_by_kind = BTreeMap::new();
    for p in &processes {
        *processes_by_kind.entry(p.kind).or_insert(0) += 1;
    }
    Ok(Counts {
        views,
        windows,
        processes: processes.len(),
        processes_by_kind,
        host: engine::process::host_stats(),
        webview_private_bytes: processes.iter().map(|p| engine::process::private_bytes(p.pid)).sum(),
    })
}

pub(super) fn close_releases_resources(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let url = h.url_on("release.localhost", "/page?name=delta");
    let before = counts(h)?;
    let tab = h.open_and_load(url.clone())?;
    let pid = h.renderer_of(&url)?;
    let hwnd = h.ui(move |e| e.host_window(tab))?;
    c.measure("with the tab open", counts(h)?);
    h.close(tab)?;
    let after = counts(h)?;
    c.equals("WebView2 controllers", after.views, before.views);
    c.equals("tab windows", after.windows, before.windows);
    c.check("tab removed from the strip", !h.ids()?.contains(&tab), "");
    // SAFETY: only queries whether a handle is a window.
    let destroyed = hwnd.is_some_and(|w| !unsafe { IsWindow(Some(HWND(w as *mut _))) }.as_bool());
    c.check("the tab's native window is destroyed", destroyed, format!("{hwnd:?}"));
    match pid {
        Some(pid) => {
            let exited = h.wait("the renderer to exit", Duration::from_secs(30), || Ok((!engine::process::is_running(pid)).then_some(())));
            c.check("the tab's renderer process exits", exited.is_ok(), outcome(&exited, format!("pid {pid} exited")));
        }
        None => c.note("renderer process of the tab could not be identified"),
    }
    c.measure("after closing", counts(h)?);
    Ok(())
}

// -------------------------------------------------------------- performance

/// Shared CPU-time reader, so a run without the Windows counter still passes.
fn own_cpu_share(window: Duration) -> Option<f64> {
    let start = engine::sysinfo::process_cpu_seconds()?;
    let wall = Instant::now();
    sleep_ms(window.as_millis() as u64);
    let used = engine::sysinfo::process_cpu_seconds()? - start;
    let elapsed = wall.elapsed().as_secs_f64();
    (elapsed > 0.0).then(|| (used / elapsed * 100.0 * 100.0).round() / 100.0)
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Measured, not estimated: the numbers this case records are the ones the
/// performance documents quote, and every run of the suite records them again so
/// a change can be compared against the same runner with the same steps.
pub(super) fn performance_probe(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    const EXTRA_TABS: [&str; 4] = ["perf-one", "perf-two", "perf-three", "perf-four"];
    let before_tabs = h.ids()?.len();
    let base = counts(h)?;
    c.measure("tabsBefore", before_tabs);
    c.measure("hostMegabytes", round2(base.host.private_bytes as f64 / 1_048_576.0));
    c.measure("webviewMegabytes", round2(base.webview_private_bytes as f64 / 1_048_576.0));
    c.measure("processes", base.processes);

    let mut opened = Vec::new();
    for name in EXTRA_TABS {
        let url = h.url_on("perf.localhost", &format!("/page?name={name}"));
        opened.push(h.open_and_load(url)?);
    }
    // One visible tab, the rest hidden: the ordinary state of a busy window.
    if let Some(first) = opened.first() {
        h.activate(*first)?;
    }
    sleep_ms(1500);
    let loaded = counts(h)?;
    let grew = loaded.webview_private_bytes.saturating_sub(base.webview_private_bytes);
    let per_tab = grew as f64 / opened.len() as f64 / 1_048_576.0;
    c.measure("webviewMegabytesWithFiveTabs", round2(loaded.webview_private_bytes as f64 / 1_048_576.0));
    c.measure("perHiddenTabMegabytes", round2(per_tab));
    c.measure("processesWithFiveTabs", loaded.processes);
    c.check("a hidden tab costs less than 80 MB", per_tab < 80.0, format!("{per_tab:.1} MB per tab"));

    if let Some(cpu) = own_cpu_share(Duration::from_millis(3000)) {
        c.measure("idleCpuPercentOfOneCore", cpu);
        c.check("the idle browser uses less than 5% of one core", cpu < 5.0, format!("{cpu:.2}%"));
    } else {
        c.note("the process CPU counter is not available on this machine");
    }

    // The real toolbar -> engine path: the same command the UI sends, timed in
    // the UI's own JavaScript so serialisation and the IPC hop are included.
    let ipc_js = r#"(async () => {
        const seen = [];
        for (let i = 0; i < 40; i += 1) {
            const t0 = performance.now();
            await window.__TAURI_INTERNALS__.invoke('browser_query', { query: { type: 'closedTabs' } });
            seen.push(performance.now() - t0);
        }
        seen.sort((a, b) => a - b);
        return JSON.stringify({
            mean: seen.reduce((a, b) => a + b, 0) / seen.length,
            p50: seen[20],
            p95: seen[38],
            max: seen[39],
        });
    })()"#;
    let ipc_text = h.chrome(MAIN, ipc_js)?;
    let ipc_stats: serde_json::Value = serde_json::from_str(&as_text(ipc_text)).unwrap_or(serde_json::Value::Null);
    if let Some(mean) = ipc_stats.get("mean").and_then(|v| v.as_f64()) {
        c.measure("ipcMeanMilliseconds", round2(mean));
        c.measure("ipcP95Milliseconds", round2(ipc_stats.get("p95").and_then(|v| v.as_f64()).unwrap_or(0.0)));
        c.check("a toolbar query answers in under 25 ms", mean < 25.0, format!("{mean:.2} ms mean of 40"));
    } else {
        c.note(format!("the IPC latency probe returned no timing: {ipc_stats}"));
    }

    if opened.len() >= 2 {
        let (first, second) = (opened[0], opened[1]);
        let mut times = Vec::new();
        for i in 0..20 {
            let target = if i % 2 == 0 { second } else { first };
            let t0 = Instant::now();
            h.activate(target)?;
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        c.measure("tabSwitchMeanMilliseconds", round2(mean));
        c.measure("tabSwitchP95Milliseconds", round2(times[times.len() - 1]));
        c.check("switching tabs takes under 40 ms", mean < 40.0, format!("{mean:.2} ms mean of 20"));
    }

    for tab in opened {
        h.close(tab)?;
    }
    sleep_ms(500);
    let after = counts(h)?;
    c.measure("webviewMegabytesAfterClosing", round2(after.webview_private_bytes as f64 / 1_048_576.0));
    c.check("the tabs opened for the measurement are gone", after.views < loaded.views, format!("{} -> {}", loaded.views, after.views));
    Ok(())
}

/// Least-squares slope of `y` over `x`.
fn slope(points: &[(f64, f64)]) -> f64 {
    let n = points.len() as f64;
    let (mx, my) = points.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x / n, b + y / n));
    let (num, den) = points.iter().fold((0.0, 0.0), |(num, den), (x, y)| (num + (x - mx) * (y - my), den + (x - mx) * (x - mx)));
    if den == 0.0 {
        0.0
    } else {
        num / den
    }
}

pub(super) fn repeated_create_close(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let cycles: usize = std::env::var("XIRO_LEAK_CYCLES").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
    let cycle = |i: usize| -> Result<(), String> {
        let tab = h.open_and_load(h.url_on(&format!("c{}.localhost", i % 3), "/page?name=cycle"))?;
        h.close(tab)
    };
    for i in 0..3 {
        cycle(i)?; // warm up caches before measuring
    }
    sleep_ms(6000);
    let start = counts(h)?;
    let mut series = vec![(0, start.clone())];
    for i in 0..cycles {
        cycle(i)?;
        if (i + 1) % 5 == 0 || i + 1 == cycles {
            sleep_ms(3000);
            series.push((i + 1, counts(h)?));
        }
    }
    let end = series.last().map(|(_, e)| e.clone()).unwrap_or_else(|| start.clone());
    c.measure("cycles", cycles);
    c.measure("series (cycle, counts)", &series);
    c.equals("WebView2 controllers", end.views, start.views);
    c.equals("tab windows", end.windows, start.windows);
    c.check("WebView2 process count does not grow", end.processes <= start.processes + 1, format!("{} → {}", start.processes, end.processes));
    let stable = |c: &mut Case, what: &str, from: u32, to: u32, limit: u32| {
        // Zero means the system does not report this counter (Wine does not).
        if from == 0 && to == 0 {
            c.note(format!("{what}: not reported by this system, so NOT checked"));
        } else {
            c.check(what, to <= from + limit, format!("{from} → {to} (limit +{limit})"));
        }
    };
    stable(c, "host process handles", start.host.handles, end.host.handles, 50);
    stable(c, "host GDI objects", start.host.gdi_objects, end.host.gdi_objects, 20);
    stable(c, "host USER objects", start.host.user_objects, end.host.user_objects, 20);

    let host: Vec<(f64, f64)> = series.iter().map(|(i, s)| (*i as f64, s.host.private_bytes as f64 / 1024.0)).collect();
    let total: Vec<(f64, f64)> = series
        .iter()
        .map(|(i, s)| (*i as f64, (s.host.private_bytes + s.webview_private_bytes) as f64 / 1024.0))
        .collect();
    let (host_kb, total_kb) = (slope(&host), slope(&total));
    c.measure("host private memory trend (KB per cycle)", host_kb.round());
    c.measure("total private memory trend (KB per cycle)", total_kb.round());
    if start.host.private_bytes == 0 || start.webview_private_bytes == 0 {
        c.note("process memory could not be read here, so memory growth was not checked");
    } else {
        c.check("host memory trend below 256 KB per cycle", host_kb < 256.0, format!("{host_kb:.0} KB/cycle"));
        c.check("total memory trend below 1 MB per cycle", total_kb < 1024.0, format!("{total_kb:.0} KB/cycle"));
    }
    Ok(())
}

// ----------------------------------------------------------------- recovery

pub(super) fn renderer_crash(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let a = ctx.a()?;
    let url = h.url_on("crash.localhost", "/page?name=crashme");
    let a_load = h.eval_str(a, "window.__loadId")?;
    let victim = h.open_and_load(url.clone())?;
    let first_load = h.eval_str(victim, "window.__loadId")?;
    // Page.crash never replies.
    h.ui(move |e| e.call_cdp(victim, "Page.crash", "{}", |_| {}))?;
    let crashed = h.wait("ProcessFailed", LOAD, || {
        Ok(matches!(h.tab(victim)?.status, TabStatus::Crashed { .. }).then_some(()))
    });
    c.check("the crash is detected and shown on that tab", crashed.is_ok(), format!("{:?}", h.tab(victim)?.status));
    let page = h.wait_chrome(MAIN, "the crash page", "document.querySelector('main.page h1')?.textContent === 'This page stopped working'");
    c.check("XIRO shows its crash page instead of the dead WebView", page.is_ok(), outcome(&page, "shown"));
    c.equals("other tabs keep their document", h.eval_str(a, "window.__loadId")?, a_load);
    h.activate(victim)?;

    h.command(MAIN, json!({ "type": "reload", "id": victim }))?;
    let recovered = h.wait("the reload after the crash", LOAD, || {
        let t = h.tab(victim)?;
        if t.status != TabStatus::Ok || t.loading {
            return Ok(None);
        }
        let load = h.eval_str(victim, "String(window.__loadId)")?;
        let shown = h.ui(|e| e.visibility_report(MAIN))?.contains(&(victim, Some(true), true));
        Ok((load != first_load && load != "undefined" && shown).then_some(()))
    });
    c.check("reload brings the crashed tab back on screen", recovered.is_ok(), outcome(&recovered, "reloaded"));
    h.close(victim)?;
    Ok(())
}

pub(super) fn browser_process_crash(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let a = ctx.a()?;
    h.activate(a)?;
    let before = h.snapshot()?;
    let pid = h.ui(move |e| e.browser_process_id(a))?.ok_or("no browser process".to_string())?;
    let recoveries = h.ui(|e| e.recovery_count())?;
    engine::process::terminate(pid)?;
    let recovered = h.wait("the engine to restart", LOAD, || {
        let ready = matches!(h.snapshot()?.engine, EngineStatus::Ready { .. });
        Ok((ready && h.ui(|e| e.recovery_count())? > recoveries).then_some(()))
    });
    c.check("browser process exit is detected and the engine restarts", recovered.is_ok(), outcome(&recovered, "restarted"));
    recovered?;
    let web: Vec<&Tab> = before.tabs.iter().filter(|t| !t.url.starts_with("xiro://")).collect();
    for tab in web.iter().filter(|t| t.id == a) {
        let loaded = h.wait_page(tab.id, &tab.url);
        c.check("the visible tab reloads by itself", loaded.is_ok(), outcome(&loaded, &tab.url));
    }
    for tab in web.iter().filter(|t| t.id != a) {
        c.check(format!("tab {} waits until it is selected", tab.id.0), h.tab(tab.id)?.asleep, "asleep");
        h.activate(tab.id)?;
        let loaded = h.wait_page(tab.id, &tab.url);
        c.check(format!("tab {} restored", tab.id.0), loaded.is_ok(), outcome(&loaded, &tab.url));
    }
    h.activate(a)?;
    let after = h.snapshot()?;
    let order = |tabs: &[Tab]| tabs.iter().map(|t| t.id.0).collect::<Vec<_>>();
    c.equals("same tabs in the same order", order(&after.tabs), order(&before.tabs));
    let new_pid = h.ui(move |e| e.browser_process_id(a))?;
    c.check("a new browser process is running", new_pid.is_some() && new_pid != Some(pid), format!("{pid} → {new_pid:?}"));
    let shown = h.chrome(MAIN, "document.querySelectorAll('[role=tab]').length")?;
    c.equals("the toolbar UI keeps working", shown.as_u64(), Some(after.tabs.len() as u64));
    let cookies = h.eval_str(a, "fetch('/cookies').then((r) => r.text())")?;
    c.measure("session cookie survived the crash", cookies.contains("session=alice"));
    c.measure("persistent cookie survived the crash", cookies.contains("pref=dark"));
    Ok(())
}

pub(super) fn real_sites(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let mut opened = Vec::new();
    for (i, url) in ["https://example.com/", "https://www.wikipedia.org/"].into_iter().enumerate() {
        opened.push((url, h.open(url.to_string(), i > 0)?));
    }
    for &(url, id) in &opened {
        h.activate(id)?;
        let settled = h.wait(url, Duration::from_secs(60), || {
            let t = h.tab(id)?;
            let done = !t.loading && (!t.title.is_empty() || t.status != TabStatus::Ok);
            Ok(done.then_some(t))
        });
        match settled {
            Ok(t) => c.check(format!("{url} loads"), t.status == TabStatus::Ok, format!("title {:?}, status {:?}", t.title, t.status)),
            Err(e) => c.check(format!("{url} loads"), false, e),
        }
    }
    for (_, id) in opened {
        h.close(id)?;
    }
    Ok(())
}
