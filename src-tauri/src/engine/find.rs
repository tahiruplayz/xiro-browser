//! Find in page: WebView2's find API where the runtime has it, otherwise a
//! script that highlights matches with the CSS Custom Highlight API.

use std::rc::Rc;

use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{Interface, HSTRING};
use xiro_core::tabs::TabId;

use super::{events::guard, Engine, FindInfo};
use crate::log_error;

const MAX_QUERY: usize = 500;

/// Defines `window.__xiroFind` once; returns `{count, active}` (1-based).
const SCRIPT: &str = r#"(() => {
  if (window.__xiroFind) return;
  const sheet = new CSSStyleSheet();
  sheet.replaceSync('::highlight(xiro-find){background:#ffe066;color:#111}' +
                    '::highlight(xiro-find-active){background:#ff8a00;color:#111}');
  let ranges = [], at = -1;
  const paint = () => {
    CSS.highlights.set('xiro-find', new Highlight(...ranges));
    CSS.highlights.set('xiro-find-active', new Highlight(...(at >= 0 ? [ranges[at]] : [])));
    if (at >= 0) {
      const node = ranges[at].startContainer.parentElement;
      node && node.scrollIntoView({ block: 'center', inline: 'nearest' });
    }
    return { count: ranges.length, active: at + 1 };
  };
  window.__xiroFind = {
    search(term, matchCase) {
      if (!document.adoptedStyleSheets.includes(sheet)) document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
      const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT, {
        acceptNode: (n) => {
          const e = n.parentElement;
          if (!e || /^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE)$/.test(e.tagName)) return NodeFilter.FILTER_REJECT;
          return e.checkVisibility && !e.checkVisibility() ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT;
        },
      });
      const nodes = [], starts = [];
      let text = '';
      for (let n; (n = walker.nextNode()) && text.length < 4e6;) {
        starts.push(text.length); nodes.push(n); text += n.data;
      }
      const hay = matchCase ? text : text.toLocaleLowerCase();
      const needle = matchCase ? term : term.toLocaleLowerCase();
      const locate = (offset) => {
        let lo = 0, hi = starts.length - 1;
        while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (starts[mid] <= offset) lo = mid; else hi = mid - 1; }
        return [nodes[lo], offset - starts[lo]];
      };
      ranges = [];
      for (let i = needle ? hay.indexOf(needle) : -1; i >= 0 && ranges.length < 1000; i = hay.indexOf(needle, i + needle.length)) {
        const range = document.createRange();
        range.setStart(...locate(i));
        const end = locate(i + needle.length - 1);
        range.setEnd(end[0], end[1] + 1);
        ranges.push(range);
      }
      const top = ranges.findIndex((r) => r.getBoundingClientRect().bottom >= 0);
      at = ranges.length ? Math.max(top, 0) : -1;
      return paint();
    },
    step(forward) {
      if (ranges.length) at = (at + (forward ? 1 : ranges.length - 1)) % ranges.length;
      return paint();
    },
    stop() {
      ranges = []; at = -1;
      CSS.highlights.delete('xiro-find'); CSS.highlights.delete('xiro-find-active');
      return { count: 0, active: 0 };
    },
  };
})();"#;

impl Engine {
    pub fn find(self: &Rc<Self>, tab: TabId, text: &str, match_case: bool) {
        let Some(window) = self.window_of(tab) else { return };
        let text: String = text.chars().take(MAX_QUERY).collect();
        {
            let mut s = self.state.borrow_mut();
            let Some(w) = s.windows.get_mut(&window) else { return };
            let previous = w.find.take();
            w.find = Some(FindInfo {
                tab,
                text: text.clone(),
                match_case,
                matches: previous.as_ref().map_or(0, |p| p.matches),
                active: 0,
            });
        }
        if text.is_empty() {
            self.stop_find(tab);
            self.set_find_result(tab, 0, 0);
            return;
        }
        if let Err(e) = self.start_native_find(tab, &text, match_case) {
            if e.code() != windows::core::HRESULT(0) {
                log_error!("find: using the script fallback ({e})");
            }
            let call = format!(
                "{SCRIPT} window.__xiroFind.search({}, {match_case})",
                serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".into())
            );
            self.run_find_script(tab, &call);
        }
        self.publish();
    }

    fn native_find(&self, tab: TabId) -> Option<ICoreWebView2Find> {
        let webview = self.webview_of(tab)?;
        let webview28: ICoreWebView2_28 = webview.cast().ok()?;
        // SAFETY: UI thread.
        unsafe { webview28.Find() }.ok()
    }

    fn start_native_find(self: &Rc<Self>, tab: TabId, text: &str, match_case: bool) -> windows::core::Result<()> {
        let find = self.native_find(tab).ok_or_else(windows::core::Error::empty)?;
        let env15: ICoreWebView2Environment15 =
            self.environment().ok_or_else(windows::core::Error::empty)?.cast()?;
        // SAFETY: UI thread.
        let options = unsafe { env15.CreateFindOptions()? };
        unsafe {
            options.SetFindTerm(&HSTRING::from(text))?;
            options.SetIsCaseSensitive(match_case)?;
            options.SetShouldHighlightAllMatches(true)?;
            options.SetSuppressDefaultFindDialog(true)?;
        }
        let subscribe = self.state.borrow().views.get(&tab).is_some_and(|v| !v.find_subscribed);
        if subscribe {
            let mut token = 0;
            let weak = Rc::downgrade(self);
            let count = FindMatchCountChangedEventHandler::create(Box::new(move |find, _| {
                guard("MatchCountChanged", || {
                    if let (Some(engine), Some(find)) = (weak.upgrade(), find) {
                        engine.read_find(tab, &find)?;
                    }
                    Ok(())
                })
            }));
            let weak = Rc::downgrade(self);
            let index = FindActiveMatchIndexChangedEventHandler::create(Box::new(move |find, _| {
                guard("ActiveMatchIndexChanged", || {
                    if let (Some(engine), Some(find)) = (weak.upgrade(), find) {
                        engine.read_find(tab, &find)?;
                    }
                    Ok(())
                })
            }));
            unsafe {
                find.add_MatchCountChanged(&count, &mut token)?;
                find.add_ActiveMatchIndexChanged(&index, &mut token)?;
            }
            if let Some(view) = self.state.borrow_mut().views.get_mut(&tab) {
                view.find_subscribed = true;
            }
        }
        let weak = Rc::downgrade(self);
        let done = FindStartCompletedHandler::create(Box::new(move |result| {
            guard("FindStart", || {
                result?;
                if let Some(engine) = weak.upgrade() {
                    if let Some(find) = engine.native_find(tab) {
                        engine.read_find(tab, &find)?;
                    }
                }
                Ok(())
            })
        }));
        unsafe { find.Start(&options, &done) }
    }

    fn read_find(self: &Rc<Self>, tab: TabId, find: &ICoreWebView2Find) -> windows::core::Result<()> {
        let mut matches = 0;
        let mut active = 0;
        // SAFETY: UI thread.
        unsafe {
            find.MatchCount(&mut matches)?;
            find.ActiveMatchIndex(&mut active)?;
        }
        // The runtime reports -1 while nothing is selected.
        let active = if matches > 0 { active.max(0) } else { 0 };
        self.set_find_result(tab, matches.max(0), active);
        Ok(())
    }

    fn set_find_result(self: &Rc<Self>, tab: TabId, matches: i32, active: i32) {
        {
            let mut s = self.state.borrow_mut();
            let Some(window) = s.window_of(tab) else { return };
            let Some(find) = s.windows.get_mut(&window).and_then(|w| w.find.as_mut()) else { return };
            if find.tab != tab {
                return;
            }
            find.matches = matches;
            find.active = active;
        }
        self.publish();
    }

    fn run_find_script(self: &Rc<Self>, tab: TabId, script: &str) {
        let Some(webview) = self.webview_of(tab) else { return };
        let weak = Rc::downgrade(self);
        let done = ExecuteScriptCompletedHandler::create(Box::new(move |result, json: String| {
            guard("find script", || {
                result?;
                let value: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
                if let Some(engine) = weak.upgrade() {
                    let number = |k: &str| value.get(k).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                    engine.set_find_result(tab, number("count"), number("active"));
                }
                Ok(())
            })
        }));
        // SAFETY: UI thread.
        if let Err(e) = unsafe { webview.ExecuteScript(&HSTRING::from(script), &done) } {
            log_error!("find failed: {e}");
        }
    }

    pub fn find_next(self: &Rc<Self>, tab: TabId, forward: bool) {
        let native = self.state.borrow().views.get(&tab).is_some_and(|v| v.find_subscribed);
        if native {
            if let Some(find) = self.native_find(tab) {
                // SAFETY: UI thread.
                let result = unsafe { if forward { find.FindNext() } else { find.FindPrevious() } };
                if let Err(e) = result {
                    log_error!("find failed: {e}");
                }
                return;
            }
        }
        self.run_find_script(tab, &format!("window.__xiroFind ? window.__xiroFind.step({forward}) : null"));
    }

    fn stop_find(self: &Rc<Self>, tab: TabId) {
        let native = self.state.borrow().views.get(&tab).is_some_and(|v| v.find_subscribed);
        if native {
            if let Some(find) = self.native_find(tab) {
                // SAFETY: UI thread.
                let _ = unsafe { find.Stop() };
                return;
            }
        }
        if self.webview_of(tab).is_some() {
            self.run_find_script(tab, "window.__xiroFind ? window.__xiroFind.stop() : null");
        }
    }

    pub fn find_close(self: &Rc<Self>, tab: TabId) {
        self.stop_find(tab);
        if let Some(window) = self.window_of(tab) {
            if let Some(w) = self.state.borrow_mut().windows.get_mut(&window) {
                w.find = None;
            }
        }
        self.publish();
    }
}
