//! Feature cases: XIRO's pages, tabs, private windows, bookmarks, history, find,
//! zoom, downloads, permissions, HTTPS-only, settings, profiles, the memory
//! saver and persistence across restarts.

use std::{
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::{json, Value};
use xiro_core::{
    permissions::PermissionKind,
    profiles::COLORS,
    shortcuts::Shortcut,
    tabs::{TabId, TabStatus},
};

use super::{
    cases::{history_flags, outcome, text_content, wait_address_focus},
    harness::{sleep_ms, Harness, LOAD, MAIN, SHORT},
    report::Case,
    server::{DOWNLOAD_BODY, PORT, SLOW_DOWNLOAD_SIZE},
    CaseResult, Ctx,
};
use crate::engine::{self, WindowId};

// ------------------------------------------------------------------ helpers

fn wait_url(h: &Harness, id: TabId, url: &str) -> Result<(), String> {
    h.wait(url, SHORT, || Ok((h.tab(id)?.url == url).then_some(())))
}

fn active(h: &Harness, window: WindowId) -> Result<TabId, String> {
    h.snapshot_of(window)?.active.ok_or_else(|| "no active tab".into())
}

fn ids_of(h: &Harness, window: WindowId) -> Result<Vec<TabId>, String> {
    Ok(h.snapshot_of(window)?.tabs.iter().map(|t| t.id).collect())
}

fn wait_window_gone(h: &Harness, window: WindowId) -> Result<(), String> {
    h.wait("the window to close", SHORT, || Ok((!h.windows()?.contains(&window)).then_some(())))
}

/// Puts text into a toolbar input the way typing would.
fn type_into(h: &Harness, window: WindowId, label: &str, text: &str) -> Result<(), String> {
    let literal = Value::from(text).to_string();
    h.chrome(window, &format!(
        "(() => {{ const i = document.querySelector('[aria-label=\"{label}\"]'); i.focus();\
         Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, {literal});\
         i.dispatchEvent(new Event('input', {{ bubbles: true }})); return i.value; }})()"
    ))?;
    Ok(())
}

fn reload(h: &Harness, id: TabId) -> Result<(), String> {
    let load = h.eval_str(id, "String(window.__loadId)")?;
    h.command(MAIN, json!({ "type": "reload", "id": id }))?;
    h.wait("the reload", LOAD, || {
        let now = h.eval_str(id, "String(window.__loadId)")?;
        Ok((now != load && now != "undefined" && !h.tab(id)?.loading).then_some(()))
    })
}

fn find_node<'a>(tree: &'a Value, id: &Value) -> Option<&'a Value> {
    tree.as_array()?.iter().find_map(|n| if &n["id"] == id { Some(n) } else { find_node(&n["children"], id) })
}

fn list(h: &Harness, query: Value) -> Result<Vec<Value>, String> {
    Ok(h.query(MAIN, query)?.as_array().cloned().unwrap_or_default())
}

fn update_settings(h: &Harness, patch: Value) -> Result<(), String> {
    h.command(MAIN, json!({ "type": "updateSettings", "patch": patch })).map(|_| ())
}

fn unique_marker() -> String {
    let millis = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    format!("m{millis}")
}

// -------------------------------------------------------------------- cases

pub(super) fn internal_pages(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    h.command(MAIN, json!({ "type": "newTab" }))?;
    let tab = active(h, MAIN)?;
    c.equals("a new tab shows the new tab page", h.tab(tab)?.url, engine::NEW_TAB.to_string());
    let focused = wait_address_focus(h);
    c.check("with the address bar focused", focused.is_ok(), outcome(&focused, "focused"));

    let page = h.url("/page?name=from-newtab");
    h.command(MAIN, json!({ "type": "navigate", "id": tab, "input": page }))?;
    h.wait_page(tab, &page)?;
    history_flags(h, c, "a page opened from the new tab page can go back to it", tab, true, false);
    let load = h.eval_str(tab, "window.__loadId")?;
    h.command(MAIN, json!({ "type": "goBack", "id": tab }))?;
    wait_url(h, tab, engine::NEW_TAB)?;
    history_flags(h, c, "Back returns to the new tab page", tab, false, true);
    let hidden = h.ui(|e| e.visibility_report(MAIN))?.contains(&(tab, Some(false), false));
    c.check("the web page is hidden but kept", hidden, "invisible controller, hidden window");
    h.command(MAIN, json!({ "type": "goForward", "id": tab }))?;
    h.wait_page(tab, &page)?;
    c.equals("Forward returns to the same document", h.eval_str(tab, "window.__loadId")?, load.clone());

    h.command(MAIN, json!({ "type": "navigate", "id": tab, "input": "xiro://history" }))?;
    wait_url(h, tab, "xiro://history")?;
    history_flags(h, c, "History opened over a page can go back", tab, true, false);
    let listed = h.wait_chrome(MAIN, "the history list", "!!document.querySelector('main.page')?.textContent.includes('from-newtab')");
    c.check("the History page lists the visit", listed.is_ok(), outcome(&listed, "listed"));
    h.command(MAIN, json!({ "type": "goBack", "id": tab }))?;
    h.wait_page(tab, &page)?;
    c.equals("Back from History returns to the same document", h.eval_str(tab, "window.__loadId")?, load);
    h.close(tab)?;

    for (url, heading) in [("xiro://bookmarks", "Bookmarks"), ("xiro://downloads", "Downloads"), ("xiro://settings", "Settings")] {
        h.command(MAIN, json!({ "type": "open", "url": url, "disposition": "newTab" }))?;
        let id = active(h, MAIN)?;
        let drawn = h.wait_chrome(MAIN, heading, &format!("[...document.querySelectorAll('main.page h1')].some((e) => e.textContent === '{heading}')"));
        c.check(format!("{url} is drawn by the UI"), drawn.is_ok(), outcome(&drawn, heading));
        h.close(id)?;
    }
    Ok(())
}

pub(super) fn tab_management(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let start = h.ids()?;
    let url_one = h.url("/page?name=one");
    let url_two = h.url("/page?name=two");
    let one = h.open_and_load(url_one.clone())?;
    let two = h.open_and_load(url_two.clone())?;

    h.command(MAIN, json!({ "type": "duplicateTab", "id": one }))?;
    let ids = h.ids()?;
    let copy = ids
        .iter()
        .copied()
        .find(|id| !start.contains(id) && *id != one && *id != two)
        .ok_or_else(|| "no duplicate".to_string())?;
    let position = |id| ids.iter().position(|&t| t == id);
    c.equals("a duplicate sits next to the original", position(copy), position(one).map(|i| i + 1));
    h.wait_page(copy, &url_one)?;
    c.check("and loads the same page", true, &url_one);
    h.close(copy)?;

    h.command(MAIN, json!({ "type": "pinTab", "id": two, "pinned": true }))?;
    let first = h.snapshot()?.tabs.first().map(|t| (t.id, t.pinned));
    c.equals("a pinned tab moves to the front", first, Some((two, true)));
    let slim = h.wait_chrome(MAIN, "the pinned tab", "!document.querySelector('[role=tab]').querySelector('[aria-label=\"Close tab\"]')");
    c.check("pinned tabs have no close button", slim.is_ok(), outcome(&slim, "none"));
    h.command(MAIN, json!({ "type": "pinTab", "id": two, "pinned": false }))?;

    h.command(MAIN, json!({ "type": "muteTab", "id": one, "muted": true }))?;
    c.equals("muting a tab mutes its WebView", h.ui(move |e| e.is_muted(one))?, Some(true));
    c.check("and marks the tab", h.tab(one)?.muted, "");
    h.command(MAIN, json!({ "type": "muteTab", "id": one, "muted": false }))?;

    let group = h.command(MAIN, json!({ "type": "groupTab", "id": one }))?;
    h.command(MAIN, json!({ "type": "groupTab", "id": two, "group": group }))?;
    let group_of = |id| h.tab(id).map(|t| json!(t.group));
    c.equals("two tabs share a new group", (group_of(one)?, group_of(two)?), (group.clone(), group.clone()));
    h.activate(start[0])?;
    h.command(MAIN, json!({ "type": "updateGroup", "group": group, "name": "Work", "collapsed": true }))?;
    let chip = h.wait_chrome(MAIN, "the group chip", "document.querySelector('.group-chip')?.textContent === 'Work'");
    c.check("the group shows its name", chip.is_ok(), outcome(&chip, "Work"));
    let collapsed = h.wait_chrome(MAIN, "collapsed tabs", "document.querySelectorAll('[role=tab].collapsed').length === 2");
    c.check("a collapsed group hides its tabs", collapsed.is_ok(), outcome(&collapsed, "2 hidden"));
    h.command(MAIN, json!({ "type": "updateGroup", "group": group, "collapsed": false }))?;
    h.command(MAIN, json!({ "type": "ungroup", "group": group }))?;
    c.check("ungrouping removes the group", h.snapshot()?.groups.is_empty() && h.tab(one)?.group.is_none(), "");

    h.command(MAIN, json!({ "type": "closeTab", "id": two }))?;
    let closed = h.query(MAIN, json!({ "type": "closedTabs" }))?;
    c.equals("a closed tab is listed first", closed[0]["url"].clone(), json!(url_two));
    let before = h.ids()?;
    h.command(MAIN, json!({ "type": "reopenClosed" }))?;
    let reopened = h.ids()?.into_iter().find(|id| !before.contains(id)).ok_or_else(|| "nothing reopened".to_string())?;
    h.wait_page(reopened, &url_two)?;
    c.check("and can be reopened", true, &url_two);

    // Moving a tab to a new window keeps its page alive.
    h.eval(reopened, "window.__moved = 'kept'; 1")?;
    let load = h.eval_str(reopened, "window.__loadId")?;
    let second = h.new_window(MAIN, json!({ "type": "moveTabToNewWindow", "id": reopened }))?;
    c.equals("the tab moved to a new window", ids_of(h, second)?, vec![reopened]);
    c.check("and left the first", !h.ids()?.contains(&reopened), "");
    c.equals("its page moved without reloading", h.eval_str(reopened, "window.__moved + '|' + window.__loadId")?, format!("kept|{load}"));
    let shown = h.wait("the moved page to show", SHORT, || {
        let report = h.ui(move |e| e.visibility_report(second))?;
        Ok((report == [(reopened, Some(true), true)] && h.ui(move |e| e.tab_hosts(second))? == 1).then_some(()))
    });
    c.check("and is on screen there", shown.is_ok(), outcome(&shown, "visible"));
    h.command(second, json!({ "type": "closeWindow" }))?;
    wait_window_gone(h, second)?;
    c.check("closing a window releases its tabs", h.ui(move |e| e.window_of(reopened))?.is_none(), "");

    let third = h.new_window(MAIN, json!({ "type": "newWindow" }))?;
    let blank = active(h, third)?;
    let x = h.open_in(third, h.url("/page?name=x"))?;
    let y = h.open_in(third, h.url("/page?name=y"))?;
    let z = h.open_in(third, h.url("/page?name=z"))?;
    c.equals("tabs open in the requested window", ids_of(h, third)?, vec![blank, x, y, z]);
    h.command(third, json!({ "type": "closeTabsToRight", "id": x }))?;
    c.equals("close tabs to the right", ids_of(h, third)?, vec![blank, x]);
    h.command(third, json!({ "type": "closeOtherTabs", "id": x }))?;
    c.equals("close other tabs", ids_of(h, third)?, vec![x]);
    h.command(third, json!({ "type": "closeWindow" }))?;
    wait_window_gone(h, third)?;

    h.close(one)?;
    c.equals("the first window kept its own tabs", h.ids()?, start);
    Ok(())
}

pub(super) fn private_window(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let cookies_url = h.url("/cookies");
    let read = |id| {
        h.eval_str(
            id,
            "document.getElementById('c').textContent + ' | storage: ' + localStorage.getItem('xiro-k') + ', ' + localStorage.getItem('xiro-p')",
        )
    };
    let private = json!({ "type": "newWindow", "private": true });
    let window = h.new_window(MAIN, private.clone())?;
    c.check("a private window opens", h.snapshot_of(window)?.window.private, "");
    let dark = h.wait_chrome(window, "private styling", "document.documentElement.classList.contains('private')");
    c.check("and looks different", dark.is_ok(), outcome(&dark, "private style"));
    let tab = active(h, window)?;
    h.navigate(tab, &cookies_url)?;
    h.wait_page(tab, &cookies_url)?;
    c.check("its tabs are private", h.tab(tab)?.private, "");
    let profile = h.ui(move |e| e.web_profile(tab))?;
    c.check("using an InPrivate WebView2 profile", matches!(&profile, Some((name, true)) if name.ends_with("-private")), format!("{profile:?}"));
    let seen = read(tab)?;
    c.check("it sees no normal cookies or storage", !seen.contains("session=alice") && !seen.contains("v1"), &seen);
    h.navigate_and_load(tab, &h.url("/set-cookie?name=priv&value=secret&persist=1"))?;
    h.eval(tab, "localStorage.setItem('xiro-p', 'private-value')")?;

    let normal = h.open_and_load(cookies_url.clone())?;
    let seen = read(normal)?;
    c.check("normal tabs see no private cookies or storage", !seen.contains("priv=secret") && !seen.contains("private-value"), &seen);
    h.close(normal)?;
    c.equals("private pages are not in history", h.query(MAIN, json!({ "type": "history", "search": "priv", "limit": 50 }))?, json!([]));
    h.command(window, json!({ "type": "newTab" }))?;
    h.command(window, json!({ "type": "closeTab", "id": tab }))?;
    let closed = h.query(MAIN, json!({ "type": "closedTabs" }))?.to_string();
    c.check("closed private tabs cannot be reopened", !closed.contains("name=priv"), &closed);
    h.command(window, json!({ "type": "closeWindow" }))?;
    wait_window_gone(h, window)?;
    sleep_ms(1500);

    let window = h.new_window(MAIN, private)?;
    let tab = active(h, window)?;
    h.navigate(tab, &cookies_url)?;
    h.wait_page(tab, &cookies_url)?;
    let seen = read(tab)?;
    c.check("private data is gone after the private window closed", !seen.contains("priv=secret") && !seen.contains("private-value"), &seen);
    h.command(window, json!({ "type": "closeWindow" }))?;
    wait_window_gone(h, window)?;
    Ok(())
}

pub(super) fn bookmarks(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let tab = h.open_and_load(h.url("/page?name=bookmarked"))?;
    let reply = h.command(MAIN, json!({ "type": "bookmarkPage", "id": tab }))?;
    c.equals("bookmarking a page", reply["created"].clone(), json!(true));
    let id = reply["bookmark"]["id"].clone();
    c.check("lights up the star", h.snapshot()?.bookmarked, "");
    let bar = h.wait_chrome(MAIN, "the bookmarks bar", "!!document.querySelector('.bookmarks-bar')?.textContent.includes('bookmarked')");
    c.check("and puts it on the bookmarks bar", bar.is_ok(), outcome(&bar, "shown"));
    let again = h.command(MAIN, json!({ "type": "bookmarkPage", "id": tab }))?;
    c.equals("bookmarking twice keeps one bookmark", (again["created"].clone(), again["bookmark"]["id"].clone()), (json!(false), id.clone()));

    let tree = |h: &Harness| h.query(MAIN, json!({ "type": "bookmarks" }));
    let folder = h.command(MAIN, json!({ "type": "addFolder", "parent": 1, "title": "Folder" }))?;
    let inner = h.command(MAIN, json!({ "type": "addBookmark", "parent": folder, "title": "", "url": "example.com/a" }))?;
    let t = tree(h)?;
    let node = find_node(&t, &inner).cloned().unwrap_or_default();
    c.equals("a typed address is completed", node["url"].clone(), json!("https://example.com/a"));
    h.command(MAIN, json!({ "type": "moveBookmark", "id": inner, "parent": 2, "index": 0 }))?;
    let t = tree(h)?;
    c.equals("bookmarks can be moved", find_node(&t, &inner).map(|n| n["parent"].clone()), Some(json!(2)));
    h.command(MAIN, json!({ "type": "saveBookmark", "id": inner, "title": "Renamed", "url": "https://example.org/", "parent": folder }))?;
    let t = tree(h)?;
    let node = find_node(&t, &inner).cloned().unwrap_or_default();
    c.equals(
        "edited and moved back",
        (node["title"].clone(), node["url"].clone(), node["parent"].clone()),
        (json!("Renamed"), json!("https://example.org/"), folder.clone()),
    );
    h.command(MAIN, json!({ "type": "deleteBookmark", "id": folder }))?;
    let t = tree(h)?;
    c.check("deleting a folder deletes what is in it", find_node(&t, &folder).is_none() && find_node(&t, &inner).is_none(), "");
    h.command(MAIN, json!({ "type": "deleteBookmark", "id": id }))?;
    c.check("removing the page's bookmark clears the star", !h.snapshot()?.bookmarked, "");
    h.close(tab)?;
    Ok(())
}

pub(super) fn history(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let one = h.url("/page?name=history-one");
    let two = h.url("/page?name=history-two");
    let tab = h.open_and_load(one.clone())?;
    h.navigate_and_load(tab, &two)?;
    let search = || list(h, json!({ "type": "history", "search": "history-", "limit": 50 }));
    let entries = h.wait("both visits with their titles", SHORT, || {
        let entries = search()?;
        let titled = entries.iter().all(|e| e["title"].as_str().is_some_and(|t| t.starts_with("history-")));
        Ok(Some(entries).filter(|e| e.len() == 2 && titled))
    })?;
    let urls = |entries: &[Value]| entries.iter().map(|e| e["url"].clone()).collect::<Vec<_>>();
    c.equals("visits are listed newest first", urls(&entries), vec![json!(two), json!(one)]);
    c.equals("with page titles", entries[0]["title"].clone(), json!("history-two"));

    let suggestions = list(h, json!({ "type": "suggest", "input": "history-tw" }))?;
    let found = suggestions.iter().any(|s| s["url"] == json!(two));
    c.check("the address bar suggests visited pages", found, format!("{suggestions:?}"));
    let popup = {
        h.ui(|e| e.run_shortcut(MAIN, Shortcut::FocusAddress))?;
        wait_address_focus(h)?;
        type_into(h, MAIN, "Address", "history-tw")?;
        h.wait("the suggestion popup", SHORT, || {
            let text = h.popup(MAIN, "document.body.textContent")?;
            Ok(text.as_str().is_some_and(|t| t.contains("history-two")).then_some(()))
        })
    };
    c.check("and shows them in a popup over the page", popup.is_ok(), outcome(&popup, "shown"));
    h.chrome(MAIN, "document.querySelector('[aria-label=\"Address\"]').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); 1")?;

    h.command(MAIN, json!({ "type": "deleteVisits", "ids": [entries[1]["id"]] }))?;
    c.equals("single visits can be deleted", urls(&search()?), vec![json!(two)]);
    h.command(MAIN, json!({ "type": "deleteHistoryUrl", "url": two }))?;
    c.equals("so can every visit of a page", search()?.len(), 0);
    h.command(MAIN, json!({ "type": "clearData", "what": { "history": true }, "range": "all" }))?;
    c.equals("clearing browsing data empties history", list(h, json!({ "type": "history", "limit": 50 }))?.len(), 0);
    h.close(tab)?;
    Ok(())
}

pub(super) fn find_in_page(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let tab = h.open_and_load(h.url("/words"))?;
    let wait_find = |matches: i32, active: i32| {
        h.wait(&format!("{active} of {matches}"), SHORT, || {
            let find = h.snapshot()?.find;
            Ok(find.filter(|f| f.matches == matches && f.active == active).map(|_| ()))
        })
    };
    h.ui(|e| e.run_shortcut(MAIN, Shortcut::Find))?;
    h.wait_chrome(MAIN, "the find bar", "!!document.querySelector('[aria-label=\"Find in page\"]')")?;
    type_into(h, MAIN, "Find in page", "apple")?;
    let found = wait_find(3, 1);
    c.check("Ctrl+F finds every match, ignoring case", found.is_ok(), outcome(&found, "1 of 3"));
    let count = h.wait_chrome(MAIN, "the match count", "document.querySelector('.find-count')?.textContent === '1 of 3'");
    c.check("the find bar shows the count", count.is_ok(), outcome(&count, "1 of 3"));
    h.chrome(MAIN, "document.querySelector('[aria-label=\"Next match\"]').click(); 1")?;
    let next = wait_find(3, 2);
    c.check("Next moves to the following match", next.is_ok(), outcome(&next, "2 of 3"));
    h.command(MAIN, json!({ "type": "find", "id": tab, "text": "apple", "matchCase": true }))?;
    let cased = wait_find(2, 1);
    c.check("match case", cased.is_ok(), outcome(&cased, "1 of 2"));
    h.command(MAIN, json!({ "type": "find", "id": tab, "text": "zebra" }))?;
    let none = wait_find(0, 0);
    c.check("no matches", none.is_ok(), outcome(&none, "0"));
    h.chrome(MAIN, "document.querySelector('[aria-label=\"Close find bar\"]').click(); 1")?;
    let closed = h.wait("the find bar to close", SHORT, || {
        let bar = h.chrome(MAIN, "!!document.querySelector('.find-bar')")?;
        Ok((h.snapshot()?.find.is_none() && bar == json!(false)).then_some(()))
    });
    c.check("closing the find bar ends the search", closed.is_ok(), outcome(&closed, "closed"));
    h.close(tab)?;
    Ok(())
}

pub(super) fn zoom(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let page = |name: &str| h.url_on("zoom.localhost", &format!("/page?name={name}"));
    let tab = h.open_and_load(page("zoom-1"))?;
    let ratio = |id| h.eval(id, "devicePixelRatio").map(|v| v.as_f64().unwrap_or(0.0));
    let base = ratio(tab)?;
    let wait_zoom = |id, factor: f64| {
        h.wait(&format!("{factor} zoom"), SHORT, || {
            let ok = (h.tab(id)?.zoom - factor).abs() < 0.001 && (ratio(id)? - base * factor).abs() < 0.01;
            Ok(ok.then_some(()))
        })
    };
    h.command(MAIN, json!({ "type": "zoomIn", "id": tab }))?;
    let r = wait_zoom(tab, 1.1);
    c.check("zoom in draws the page at 110%", r.is_ok(), outcome(&r, "110%"));
    h.navigate_and_load(tab, &page("zoom-2"))?;
    let r = wait_zoom(tab, 1.1);
    c.check("the zoom stays on the same site", r.is_ok(), outcome(&r, "110%"));
    let second = h.open_and_load(page("zoom-3"))?;
    let r = wait_zoom(second, 1.1);
    c.check("a new tab of the site starts at 110%", r.is_ok(), outcome(&r, "110%"));
    h.navigate_and_load(second, &h.url("/page?name=zoom-other"))?;
    let r = wait_zoom(second, 1.0);
    c.check("other sites stay at 100%", r.is_ok(), outcome(&r, "100%"));
    h.activate(tab)?;
    h.command(MAIN, json!({ "type": "zoomReset", "id": tab }))?;
    let r = wait_zoom(tab, 1.0);
    c.check("zoom reset", r.is_ok(), outcome(&r, "100%"));
    h.command(MAIN, json!({ "type": "zoomOut", "id": tab }))?;
    let r = wait_zoom(tab, 0.9);
    c.check("zoom out", r.is_ok(), outcome(&r, "90%"));
    h.command(MAIN, json!({ "type": "zoomReset", "id": tab }))?;
    h.close(second)?;
    h.close(tab)?;
    Ok(())
}

pub(super) fn downloads(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let dir = ctx.report_dir.join("downloads");
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    update_settings(h, json!({ "downloadDir": dir.to_string_lossy() }))?;
    let downloads = || list(h, json!({ "type": "downloads" }));
    let done = |name: &str| {
        h.wait(&format!("{name} to download"), LOAD, || {
            Ok(downloads()?.into_iter().find(|d| d["name"] == name && d["state"] == "completed"))
        })
        .map_err(|e| format!("{e}; downloads: {}", json!(downloads().unwrap_or_default())))
    };
    let path_of = |d: &Value| PathBuf::from(d["path"].as_str().unwrap_or_default());
    let page = h.url("/page?name=downloads");
    let tab = h.open_and_load(page.clone())?;
    h.navigate(tab, &h.url("/download?name=selftest.txt"))?;
    let file = done("selftest.txt")?;
    let path = path_of(&file);
    c.equals("a download is saved in the chosen folder", path.parent(), Some(dir.as_path()));
    c.equals("with the server's content", std::fs::read_to_string(&path).map_err(|e| e.to_string())?, DOWNLOAD_BODY.to_string());
    sleep_ms(1000);
    let t = h.tab(tab)?;
    c.equals("the tab stays on its page", (t.url, t.status, t.loading), (page.clone(), TabStatus::Ok, false));

    h.navigate(tab, &h.url("/download?name=selftest.txt"))?;
    let second = done("selftest (1).txt");
    c.check("an existing file is not overwritten", second.is_ok(), outcome(&second, "selftest (1).txt"));
    // A download that is still running can be paused and resumed.
    h.navigate(tab, &h.url("/slow-download"))?;
    let slow = || Ok::<_, String>(downloads()?.into_iter().find(|d| d["name"] == "slow.bin"));
    let state_is = |state: &str| {
        h.wait(&format!("the slow download to be {state}"), SHORT, || {
            Ok(slow()?.filter(|d| d["state"] == state && d["received"].as_i64() > Some(0)))
        })
    };
    let running = state_is("inProgress")?;
    let control = |action: &str| h.command(MAIN, json!({ "type": "download", "id": running["id"], "action": action }));
    control("pause")?;
    let paused = state_is("paused");
    c.check("a running download can be paused", paused.is_ok(), outcome(&paused, "paused"));
    sleep_ms(500);
    let before = slow()?.map(|d| d["received"].clone());
    sleep_ms(2000);
    let after = slow()?.map(|d| (d["state"].clone(), d["received"].clone()));
    c.equals("nothing more arrives while it is paused", after, before.map(|received| (json!("paused"), received)));
    control("resume")?;
    let resumed = done("slow.bin")?;
    let size = std::fs::metadata(path_of(&resumed)).map(|m| m.len()).map_err(|e| e.to_string())?;
    c.equals("resuming completes the file", size, SLOW_DOWNLOAD_SIZE as u64);

    // SmartScreen judges programs by reputation, which needs Microsoft's
    // service; this checks XIRO's own warning, so it is off for this file.
    update_settings(h, json!({ "smartscreen": false }))?;
    h.navigate(tab, &h.url("/download?name=setup.exe"))?;
    let exe = done("setup.exe");
    update_settings(h, json!({ "smartscreen": true }))?;
    let exe = exe?;
    c.equals("programs are marked as potentially harmful", exe["dangerous"].clone(), json!(true));
    let open = h.command(MAIN, json!({ "type": "download", "id": exe["id"], "action": "open" }));
    c.equals("opening one asks first", open, Err("confirm".to_string()));
    h.command(MAIN, json!({ "type": "download", "id": file["id"], "action": "remove" }))?;
    let removed = downloads()?.iter().all(|d| d["id"] != file["id"]);
    c.check("removing a list entry keeps the file", removed && path.exists(), "");

    // A tab opened only to download a file closes itself.
    h.activate(tab)?;
    let before = h.ids()?.len();
    h.eval_gesture(tab, "window.open('/download?name=popup.txt'); 1")?;
    done("popup.txt")?;
    let closed = h.wait("the download tab to close", SHORT, || Ok((h.ids()?.len() == before).then_some(())));
    c.check("a tab opened only to download closes itself", closed.is_ok(), outcome(&closed, "closed"));

    h.command(MAIN, json!({ "type": "open", "url": "xiro://downloads", "disposition": "newTab" }))?;
    let shown = active(h, MAIN)?;
    let listed = h.wait_chrome(MAIN, "the downloads page", "!!document.querySelector('main.page')?.textContent.includes('popup.txt')");
    c.check("the Downloads page lists them", listed.is_ok(), outcome(&listed, "listed"));
    h.close(shown)?;
    h.command(MAIN, json!({ "type": "clearDownloads" }))?;
    c.equals("the list can be cleared", downloads()?.len(), 0);

    // Back to the default folder.
    update_settings(h, json!({ "downloadDir": "" }))?;
    h.activate(tab)?;
    h.navigate(tab, &h.url("/download?name=xiro-selftest-default.txt"))?;
    let file = h.wait("the default-folder download", LOAD, || {
        Ok(downloads()?.into_iter().find(|d| {
            d["name"].as_str().is_some_and(|n| n.starts_with("xiro-selftest-default")) && d["state"] == "completed"
        }))
    })?;
    let path = path_of(&file);
    let default = h.query(MAIN, json!({ "type": "settings" }))?["defaultDownloadDir"].clone();
    c.equals("the default is the Downloads folder", json!(path.parent().map(|p| p.to_string_lossy())), default);
    if let Err(e) = std::fs::remove_file(&path) {
        c.note(format!("could not remove {}: {e}", path.display()));
    }
    h.command(MAIN, json!({ "type": "clearDownloads" }))?;
    h.close(tab)?;
    Ok(())
}

const ASK_LOCATION: &str = "window.__geo = 'pending'; navigator.geolocation.getCurrentPosition(\
    () => { window.__geo = 'allowed'; }, (e) => { window.__geo = 'error ' + e.code; }, { timeout: 8000 }); 1";

pub(super) fn permissions(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let url = h.url_on("perm.localhost", "/page?name=perm");
    let tab = h.open_and_load(url)?;
    let ask = || -> Result<(), String> { h.eval(tab, ASK_LOCATION).map(|_| ()) };
    let answer = || {
        h.wait("an answer", LOAD, || Ok(Some(h.eval_str(tab, "window.__geo")?).filter(|g| g != "pending")))
    };
    let prompt = || h.wait("the permission prompt", SHORT, || Ok(h.snapshot()?.prompt));
    ask()?;
    let p = prompt()?;
    c.equals(
        "XIRO asks before a site gets the location",
        (p.kind, p.origin.clone()),
        (PermissionKind::Location, format!("http://perm.localhost:{PORT}")),
    );
    let bar = h.wait_chrome(MAIN, "the permission bar", "!!document.querySelector('.permission-bar')");
    c.check("in a bar under the toolbar", bar.is_ok(), outcome(&bar, "shown"));
    h.command(MAIN, json!({ "type": "answerPermission", "request": p.request, "allow": false, "remember": true }))?;
    c.equals("Block denies it", answer()?, "error 1".to_string());
    let sites = h.query(MAIN, json!({ "type": "permissions" }))?["sites"].to_string();
    c.check("and is remembered for the site", sites.contains("perm.localhost"), &sites);
    reload(h, tab)?;
    ask()?;
    c.equals("a remembered Block needs no prompt", (answer()?, h.snapshot()?.prompt.is_none()), ("error 1".into(), true));

    h.command(MAIN, json!({ "type": "setPermission", "origin": p.origin, "kind": "location" }))?;
    update_settings(h, json!({ "permissionDefaults": { "location": "block" } }))?;
    reload(h, tab)?;
    ask()?;
    c.equals("a Block default needs no prompt", (answer()?, h.snapshot()?.prompt.is_none()), ("error 1".into(), true));
    update_settings(h, json!({ "permissionDefaults": {} }))?;
    reload(h, tab)?;
    ask()?;
    let p = prompt()?;
    h.command(MAIN, json!({ "type": "answerPermission", "request": p.request, "allow": true, "remember": false }))?;
    let allowed = answer()?;
    c.check("Allow lets the request through", allowed != "error 1", &allowed);
    h.close(tab)?;
    Ok(())
}

pub(super) fn https_only(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let tab = h.open_and_load(h.url("/page?name=https"))?;
    let status = || {
        h.wait("a failed load", LOAD, || {
            let t = h.tab(tab)?;
            Ok((!t.loading && t.status != TabStatus::Ok).then_some(t))
        })
    };
    // Resolves to the test server (see main.rs), which does not speak TLS.
    let http = format!("http://page.xirotest:{PORT}/page?name=plain");
    h.navigate(tab, &http)?;
    let t = status()?;
    c.equals("an HTTP address is upgraded, and failure warns first", t.status, TabStatus::Insecure { url: http.clone() });
    let warned = h.wait_chrome(MAIN, "the warning", "!!document.querySelector('main.page')?.textContent.includes('Continue to HTTP site')");
    c.check("with a page offering to continue", warned.is_ok(), outcome(&warned, "shown"));
    let hidden = h.ui(|e| e.visibility_report(MAIN))?.contains(&(tab, Some(false), false));
    c.check("the WebView is hidden behind it", hidden, "");
    h.command(MAIN, json!({ "type": "proceedInsecure", "id": tab }))?;
    let loaded = h.wait_page(tab, &http);
    c.check("continuing loads the HTTP page", loaded.is_ok(), outcome(&loaded, &http));

    h.navigate(tab, "http://xiro-selftest.invalid/")?;
    let t = status()?;
    c.check("a name that does not exist shows an error, not the warning", matches!(t.status, TabStatus::Error { .. }), format!("{:?}", t.status));
    let indicator = h.wait_chrome(MAIN, "no padlock", "document.querySelector('[aria-label=\"Site information\"]').dataset.security === 'none'");
    c.check("a page that did not load gets no padlock", indicator.is_ok(), outcome(&indicator, "none"));

    // Neither a download from that page nor a visit to History and back may
    // make it count as loaded.
    let failed = h.tab(tab)?.status;
    update_settings(h, json!({ "downloadDir": ctx.report_dir.join("downloads").to_string_lossy() }))?;
    h.navigate(tab, &h.url("/download?name=from-error.txt"))?;
    h.wait("the download", LOAD, || {
        let downloads = list(h, json!({ "type": "downloads" }))?;
        let done = downloads.iter().any(|d| {
            d["name"].as_str().is_some_and(|n| n.starts_with("from-error")) && d["state"] == "completed"
        });
        Ok(done.then_some(()))
    })?;
    c.equals("a download from it leaves it marked as failed", h.tab(tab)?.status, failed.clone());
    update_settings(h, json!({ "downloadDir": "" }))?;
    h.command(MAIN, json!({ "type": "clearDownloads" }))?;
    h.command(MAIN, json!({ "type": "navigate", "id": tab, "input": "xiro://history" }))?;
    wait_url(h, tab, "xiro://history")?;
    h.command(MAIN, json!({ "type": "goBack", "id": tab }))?;
    h.wait("the page again", SHORT, || Ok((h.tab(tab)?.url != "xiro://history").then_some(())))?;
    c.equals("so does coming back to it from History", h.tab(tab)?.status, failed);
    h.close(tab)?;
    Ok(())
}

/// A video wallpaper is a `<video>` element playing a `data:` URL on the New Tab
/// page. The app's content policy decides whether that is allowed, and when it is
/// not, the failure is silent: the wallpaper simply stays black. So ask the page
/// whether the policy objected, using the browser's own violation event.
/// Widgets are placed in pixels, so they belong anywhere on the page — and that
/// position has to survive a save. This writes a placement the way the New Tab
/// page does, reads it back through the settings query, and checks the values the
/// engine keeps.
pub(super) fn free_widgets(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let stored = h.query(MAIN, json!({ "type": "settings" }))?;
    let before = stored["settings"]["newTab"].clone();
    let mut config = before.clone();
    config["widgetLayout"] = json!("free");
    config["widgets"] = json!([
        { "id": 1, "kind": "clock", "x": 0, "y": 0, "w": 4, "h": 2, "place": { "x": 640, "y": 210, "w": 360, "h": 180 }, "options": {} },
        { "id": 2, "kind": "notes", "x": 0, "y": 0, "w": 4, "h": 3, "place": { "x": -30, "y": 20, "w": 40, "h": 20 }, "options": {} }
    ]);
    let saved = update_settings(h, json!({ "newTab": config }));
    c.check("a widget can be given a pixel position", saved.is_ok(), outcome(&saved, "saved"));
    let after = h.query(MAIN, json!({ "type": "settings" }))?["settings"]["newTab"].clone();
    c.equals("the layout is remembered", after["widgetLayout"].clone(), json!("free"));
    c.equals("the dropped position is kept exactly", after["widgets"][0]["place"].clone(), json!({ "x": 640.0, "y": 210.0, "w": 360.0, "h": 180.0 }));
    let clamped = &after["widgets"][1]["place"];
    c.check(
        "an impossible position is pulled back onto the page",
        clamped["x"].as_f64() == Some(0.0) && clamped["w"].as_f64().is_some_and(|w| w >= 140.0),
        clamped,
    );

    // The New Tab page asks for the same settings object, so what it draws is what
    // was just read back above. Put the profile back the way it was.
    let restored = update_settings(h, json!({ "newTab": before }));
    c.check("the layout is restored afterwards", restored.is_ok(), outcome(&restored, "restored"));
    Ok(())
}

pub(super) fn video_wallpaper(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let tab = h.open_and_load(h.url("/page?name=newtab_video"))?;
    let armed = h.chrome(
        MAIN,
        "(() => { window.__ntViolations = []; window.__ntOnViolation = \
         (e) => window.__ntViolations.push(e.violatedDirective + ' ' + e.blockedURI); \
         document.addEventListener('securitypolicyviolation', window.__ntOnViolation); \
         const v = document.createElement('video'); v.className = 'nt-video'; v.muted = true; \
         v.loop = true; v.src = 'data:video/mp4;base64,AAAAHGZ0eXBtcDQyAAAAAG1wNDI='; \
         document.body.appendChild(v); v.load(); window.__ntVideo = v; return (v.tagName || '') + ':' + v.muted; })()",
    );
    c.check("a muted data: video is accepted by the page", armed.is_ok(), outcome(&armed, "accepted"));
    sleep_ms(400);
    let violations = h
        .chrome(MAIN, "JSON.stringify(window.__ntViolations || [])")
        .map(|v| v.as_str().unwrap_or("[]").to_string())
        .unwrap_or_else(|e| format!("the check could not run: {e}"));
    c.check(
        "the content policy lets a video wallpaper play (media-src)",
        violations == "[]",
        if violations == "[]" { "no violations reported".to_string() } else { violations.clone() },
    );
    let cleaned = h.chrome(
        MAIN,
        "(() => { if (window.__ntVideo) window.__ntVideo.remove(); \
         document.removeEventListener('securitypolicyviolation', window.__ntOnViolation); \
         return (window.__ntViolations || []).length; })()",
    );
    c.check("the check cleans up after itself", cleaned.is_ok(), outcome(&cleaned, "cleaned"));

    // Videos chosen from disk are stored as data URLs in the settings, so make sure
    // a wallpaper the user picked is still there after a reload of the page.
    let saved = update_settings(h, json!({ "newTab": { "wallpaper": { "kind": "video", "path": "data:video/mp4;base64,AAAAHGZ0eXBtcDQyAAAAAG1wNDI=" } } }));
    if saved.is_ok() {
        let stored = h.query(MAIN, json!({ "type": "settings" }))?;
        c.equals(
            "a chosen video wallpaper survives being saved",
            stored["settings"]["newTab"]["wallpaper"]["kind"].clone(),
            json!("video"),
        );
    } else {
        c.check("a chosen video wallpaper survives being saved", false, outcome(&saved, "saved"));
    }
    h.close(tab)?;
    Ok(())
}

pub(super) fn settings(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let tab = h.open_and_load(h.url("/page?name=settings"))?;
    let top = || -> Result<i32, String> {
        h.ui(move |e| e.host_rect(tab))?.map(|r| r.1).ok_or_else(|| "no view".into())
    };
    let before = top()?;
    update_settings(h, json!({ "showBookmarksBar": false }))?;
    let up = h.wait("the page to move up", SHORT, || Ok((top()? < before).then_some(())));
    c.check("hiding the bookmarks bar gives the page its room", up.is_ok(), outcome(&up, "moved up"));
    update_settings(h, json!({ "showBookmarksBar": true }))?;
    let down = h.wait("the page to move back", SHORT, || Ok((top()? == before).then_some(())));
    c.check("showing it again moves the page back", down.is_ok(), outcome(&down, "moved back"));

    for (scheme, dark) in [("dark", true), ("light", false)] {
        update_settings(h, json!({ "colorScheme": scheme }))?;
        let pages = h.wait(scheme, SHORT, || {
            let is_dark = h.eval(tab, "matchMedia('(prefers-color-scheme: dark)').matches")?;
            Ok((is_dark == json!(dark)).then_some(()))
        });
        c.check(format!("{scheme} mode: pages are told"), pages.is_ok(), outcome(&pages, scheme));
        let ui = h.wait_chrome(MAIN, scheme, &format!("document.documentElement.dataset.theme === '{scheme}'"));
        c.check(format!("{scheme} mode: the UI follows"), ui.is_ok(), outcome(&ui, scheme));
    }
    update_settings(h, json!({ "colorScheme": "system" }))?;
    let system = h.wait_chrome(MAIN, "system colours", "!document.documentElement.dataset.theme");
    c.check("system mode follows Windows", system.is_ok(), outcome(&system, "system"));

    // Pinned New Tab shortcuts: what a person types is turned into a real address,
    // blanks are filled from the host, junk is dropped, and the order is kept so a
    // pinned site stays in front of the suggested ones.
    let pinned = json!([
        { "name": "YouTube", "url": "youtube.com" },
        { "name": "", "url": "https://example.com/watch" },
        { "name": "Nonsense", "url": "no spaces allowed" },
        { "name": "Again", "url": "https://youtube.com" }
    ]);
    let saved = update_settings(h, json!({ "shortcuts": pinned }));
    c.check("pinned shortcuts are accepted", saved.is_ok(), outcome(&saved, "accepted"));
    let stored = h.query(MAIN, json!({ "type": "settings" }))?;
    let shortcuts = stored["settings"]["shortcuts"].as_array().cloned().unwrap_or_default();
    c.equals("a bare host becomes an https address", shortcuts.first().cloned().unwrap_or_default()["url"].clone(), json!("https://youtube.com"));
    c.equals("the name given is kept", shortcuts.first().cloned().unwrap_or_default()["name"].clone(), json!("YouTube"));
    c.equals("a blank name is filled from the host", shortcuts.get(1).cloned().unwrap_or_default()["name"].clone(), json!("example.com"));
    c.equals("addresses that are not addresses are dropped, and so are repeats", shortcuts.len(), 2);
    let overflow = json!((0..20).map(|i| json!({ "name": format!("S{i}"), "url": format!("site{i}.example") })).collect::<Vec<_>>());
    update_settings(h, json!({ "shortcuts": overflow }))?;
    let capped = h.query(MAIN, json!({ "type": "settings" }))?["settings"]["shortcuts"].as_array().map(|a| a.len()).unwrap_or(0);
    c.equals("no more than twelve are kept", capped, 12);
    update_settings(h, json!({ "shortcuts": [] }))?;
    c.equals(
        "the row can be emptied again",
        h.query(MAIN, json!({ "type": "settings" }))?["settings"]["shortcuts"].as_array().map(|a| a.len()).unwrap_or(99),
        0,
    );

    update_settings(h, json!({ "searchEngine": "duckDuckGo" }))?;
    let first = list(h, json!({ "type": "suggest", "input": "two words" }))?.first().cloned().unwrap_or_default();
    c.check("the chosen search engine is used", first["url"].as_str().is_some_and(|u| u.starts_with("https://duckduckgo.com/")), &first);
    update_settings(h, json!({ "searchEngine": "xiro" }))?;
    let own = list(h, json!({ "type": "suggest", "input": "rust memory" }))?.first().cloned().unwrap_or_default();
    c.check(
        "XIRO Search is used when chosen",
        own["url"].as_str().is_some_and(|u| u.starts_with("http://127.0.0.1:8720/search?q=")),
        &own,
    );
    let moved = update_settings(h, json!({ "searchEngine": "xiro", "xiroSearchUrl": "not a url" }));
    c.check("so is a bad XIRO Search address", moved.is_err(), format!("{moved:?}"));
    update_settings(h, json!({ "searchEngine": "brave" }))?;
    c.check("unknown settings are refused", update_settings(h, json!({ "nonsense": true })).is_err(), "");
    let custom = update_settings(h, json!({ "searchEngine": "custom", "customSearchUrl": "no-placeholder" }));
    c.check("so is a search address without %s", custom.is_err(), format!("{custom:?}"));
    c.equals("leaving settings unchanged", h.snapshot()?.window.settings.search_engine_name, "Brave".to_string());
    h.close(tab)?;
    Ok(())
}

pub(super) fn profiles(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let tab = h.open_and_load(h.url("/set-cookie?name=profile_marker&value=default&persist=1"))?;
    let default_profile = h.ui(move |e| e.web_profile(tab))?;
    let before = h.windows()?;
    let id = h.command(MAIN, json!({ "type": "createProfile", "name": "Selftest", "color": COLORS[1] }))?;
    let window = h.wait("the profile's window", SHORT, || Ok(h.windows()?.into_iter().find(|w| !before.contains(w))))?;
    h.wait_ui(window)?;
    let info = h.snapshot_of(window)?.window;
    c.equals("a new profile opens its own window", (json!(info.profile.id), info.profile.name), (id.clone(), "Selftest".to_string()));
    c.equals("the app knows two profiles", info.profile_count, 2);
    let button = h.wait_chrome(window, "the profile button", "!!document.querySelector('[aria-label=\"Profile: Selftest\"]')");
    c.check("its toolbar names the profile", button.is_ok(), outcome(&button, "Selftest"));
    let other = active(h, window)?;
    h.navigate(other, &h.url("/cookies"))?;
    h.wait_page(other, &h.url("/cookies"))?;
    let cookies = text_content(h, other)?;
    c.check("it has its own cookies", !cookies.contains("profile_marker"), &cookies);
    let other_profile = h.ui(move |e| e.web_profile(other))?;
    c.check("in a separate WebView2 profile", other_profile.is_some() && other_profile != default_profile, format!("{default_profile:?} vs {other_profile:?}"));

    // With no web page loaded in a profile, its data is cleared through a
    // temporary WebView.
    let marked = h.url("/set-cookie?name=clear_marker&value=1&persist=1");
    h.navigate(other, &marked)?;
    h.wait_page(other, &marked)?;
    let cookies = h.eval_str(other, "fetch('/cookies').then((r) => r.text())")?;
    c.check("a cookie to clear is there", cookies.contains("clear_marker"), &cookies);
    h.command(window, json!({ "type": "newTab" }))?;
    h.command(window, json!({ "type": "closeTab", "id": other }))?;
    h.command(window, json!({ "type": "clearData", "what": { "cookies": true }, "range": "all" }))?;
    let confirmed = h.wait("the confirmation", SHORT, || {
        Ok((h.popup(window, "document.body.textContent.includes('Browsing data cleared')")? == json!(true)).then_some(()))
    });
    c.check("clearing with no page loaded is confirmed", confirmed.is_ok(), outcome(&confirmed, "toast shown"));
    h.command(window, json!({ "type": "newTab", "url": h.url("/cookies") }))?;
    let reader = active(h, window)?;
    h.wait_page(reader, &h.url("/cookies"))?;
    let cookies = text_content(h, reader)?;
    c.check("and removes the cookie", !cookies.contains("clear_marker"), &cookies);

    // With a page loaded, its own WebView2 profile is used.
    h.eval(reader, "document.cookie = 'clear_marker=2; max-age=600'; 1")?;
    h.wait("the first confirmation to go", SHORT, || {
        Ok((h.popup(window, "document.body.textContent.includes('Browsing data cleared')")? == json!(false)).then_some(()))
    })?;
    h.command(window, json!({ "type": "clearData", "what": { "cookies": true }, "range": "hour" }))?;
    let confirmed = h.wait("the confirmation", SHORT, || {
        Ok((h.popup(window, "document.body.textContent.includes('Browsing data cleared')")? == json!(true)).then_some(()))
    });
    c.check("clearing the last hour with a page loaded is confirmed", confirmed.is_ok(), outcome(&confirmed, "toast shown"));
    // The page's jar is updated a beat after the confirmation, so wait for it rather
    // than reading once and calling the timing a bug.
    let mut last = String::new();
    let cleared = h.wait("the new cookie to go", SHORT, || {
        last = h.eval_str(reader, "fetch('/cookies').then((r) => r.text())")?;
        Ok((!last.contains("clear_marker")).then_some(()))
    });
    c.check("and removes a new cookie", cleared.is_ok(), if cleared.is_ok() { "gone".to_string() } else { last.clone() });
    h.command(MAIN, json!({ "type": "deleteProfile", "id": id }))?;
    wait_window_gone(h, window)?;
    let left = h.query(MAIN, json!({ "type": "profiles" }))?["profiles"].as_array().map_or(0, Vec::len);
    c.equals("deleting it closes its windows and removes it", left, 1);
    c.check("the first profile cannot be deleted", h.command(MAIN, json!({ "type": "deleteProfile", "id": "default" })).is_err(), "");
    h.close(tab)?;
    Ok(())
}

pub(super) fn memory_saver(h: &Harness, c: &mut Case, _ctx: &mut Ctx) -> CaseResult {
    let url = h.url("/page?name=sleeper");
    let sleeper = h.open_and_load(url.clone())?;
    let awake = h.open_and_load(h.url("/page?name=awake"))?;
    let run = |minutes: u64| h.ui(move |e| e.run_memory_saver_at(Duration::from_secs(minutes * 60)));
    update_settings(h, json!({ "memorySaver": "balanced" }))?;
    run(10)?;
    let loaded = !h.tab(sleeper)?.asleep && h.ui(move |e| e.host_window(sleeper))?.is_some();
    c.check("Balanced keeps a tab hidden for 10 minutes loaded", loaded, "");
    update_settings(h, json!({ "memorySaver": "maximum" }))?;
    run(16)?;
    let asleep = h.wait("the hidden tab to sleep", SHORT, || Ok(h.tab(sleeper)?.asleep.then_some(())));
    c.check("Maximum puts a tab hidden for 16 minutes to sleep", asleep.is_ok(), outcome(&asleep, "asleep"));
    c.check("releasing its WebView", h.ui(move |e| e.host_window(sleeper))?.is_none(), "");
    c.check("the visible tab is never put to sleep", !h.tab(awake)?.asleep, "");
    let dimmed = h.wait_chrome(MAIN, "sleeping tabs", "document.querySelectorAll('[role=tab].asleep').length > 0");
    c.check("sleeping tabs look different", dimmed.is_ok(), outcome(&dimmed, "dimmed"));
    h.activate(sleeper)?;
    let back = h.wait_page(sleeper, &url);
    c.check("selecting it loads it again", back.is_ok() && !h.tab(sleeper)?.asleep, outcome(&back, "loaded"));
    update_settings(h, json!({ "memorySaver": "balanced" }))?;
    // Later cases expect every tab to be loaded.
    let asleep: Vec<(TabId, String)> = h.snapshot()?.tabs.iter().filter(|t| t.asleep).map(|t| (t.id, t.url.clone())).collect();
    for (id, url) in asleep {
        h.activate(id)?;
        h.wait_page(id, &url)?;
    }
    h.close(sleeper)?;
    h.close(awake)?;
    Ok(())
}

// -------------------------------------------------------------- persistence

/// What a restart must bring back: `(url, pinned, grouped)` per tab.
fn tab_summary(h: &Harness) -> Result<Vec<Value>, String> {
    Ok(h.snapshot()?.tabs.iter().map(|t| json!([t.url, t.pinned, t.group.is_some()])).collect())
}

pub(super) fn persist_setup(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let marker = unique_marker();
    let old = h.ids()?;
    let cookie = h.open_and_load(h.url(&format!("/set-cookie?name=persist_marker&value={marker}&persist=1")))?;
    h.eval(cookie, &format!("localStorage.setItem('persist_marker', '{marker}'); 1"))?;
    for id in old {
        h.close(id)?;
    }
    let pinned = h.open_and_load(h.url("/page?name=pinned"))?;
    h.command(MAIN, json!({ "type": "pinTab", "id": pinned, "pinned": true }))?;
    let grouped = h.open_and_load(h.url("/page?name=grouped"))?;
    let group = h.command(MAIN, json!({ "type": "groupTab", "id": grouped }))?;
    h.command(MAIN, json!({ "type": "updateGroup", "group": group, "name": "Saved" }))?;
    let last = h.open_and_load(h.url("/page?name=last"))?;
    // Not restored: reloading it would set the cookie again.
    h.close(cookie)?;
    h.command(MAIN, json!({ "type": "bookmarkPage", "id": last }))?;
    update_settings(h, json!({ "homepage": h.url("/page?name=home") }))?;

    let expected = json!({
        "marker": marker,
        "tabs": tab_summary(h)?,
        "active": h.tab(last)?.url,
    });
    std::fs::write(ctx.report_dir.join("persist.json"), expected.to_string()).map_err(|e| e.to_string())?;
    c.check("cookie, storage, bookmark, setting and tabs written", true, &expected);
    c.note("run again with --self-test=persist-verify and the same --data-dir to verify");
    Ok(())
}

fn saved(ctx: &Ctx) -> Result<Value, String> {
    let text = std::fs::read_to_string(ctx.report_dir.join("persist.json"))
        .map_err(|e| format!("run the full self-test first ({e})"))?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

pub(super) fn restored_session(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let expected = saved(ctx)?;
    h.wait_ui(MAIN)?;
    let snapshot = h.snapshot()?;
    c.equals("one window is restored", h.windows()?.len(), 1);
    c.equals("the same tabs come back, pinned and grouped", json!(tab_summary(h)?), expected["tabs"].clone());
    let active = snapshot.active.ok_or_else(|| "no active tab".to_string())?;
    c.equals("the same tab is selected", json!(h.tab(active)?.url), expected["active"].clone());
    let names: Vec<&str> = snapshot.groups.iter().map(|g| g.name.as_str()).collect();
    c.equals("the group keeps its name", names, vec!["Saved"]);
    h.wait_page(active, &h.tab(active)?.url)?;
    let others: Vec<(TabId, String)> =
        snapshot.tabs.iter().filter(|t| t.id != active).map(|t| (t.id, t.url.clone())).collect();
    let mut lazy = true;
    for (id, _) in &others {
        lazy &= h.tab(*id)?.asleep;
    }
    c.check("the other tabs wait until selected", lazy, "");
    for (id, url) in others {
        h.activate(id)?;
        let loaded = h.wait_page(id, &url);
        c.check(format!("{url} loads when selected"), loaded.is_ok(), outcome(&loaded, "loaded"));
    }
    Ok(())
}

pub(super) fn persisted_data(h: &Harness, c: &mut Case, ctx: &mut Ctx) -> CaseResult {
    let expected = saved(ctx)?;
    let marker = expected["marker"].as_str().ok_or_else(|| "no marker".to_string())?.to_string();
    let tab = h.open_and_load(h.url("/cookies"))?;
    let cookies = text_content(h, tab)?;
    c.check("the persistent cookie survived", cookies.contains(&format!("persist_marker={marker}")), &cookies);
    c.equals("so did localStorage", h.eval_str(tab, "String(localStorage.getItem('persist_marker'))")?, marker);
    let bookmarks = h.query(MAIN, json!({ "type": "bookmarks" }))?.to_string();
    c.check("the bookmark survived", bookmarks.contains("name=last"), "");
    let history = list(h, json!({ "type": "history", "search": "name=last", "limit": 10 }))?;
    c.check("history survived", !history.is_empty(), format!("{} visit(s)", history.len()));
    let settings = h.query(MAIN, json!({ "type": "settings" }))?;
    c.equals("settings survived", settings["settings"]["homepage"].clone(), json!(h.url("/page?name=home")));
    h.close(tab)?;
    Ok(())
}
