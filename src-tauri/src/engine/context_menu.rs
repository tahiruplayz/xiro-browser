//! The page context menu: WebView2's own menu (spell checking, copy, paste,
//! save, print, inspect, ...) with XIRO's tab and window actions added.

use std::rc::{Rc, Weak};

use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{Interface, HSTRING};
use xiro_core::{
    permissions::origin_of,
    tabs::TabId,
};

use super::{dispatcher, events::flag, events::string_from, tabs::OpenTab, Engine, WindowSpec, WindowTabs};

#[derive(Debug, Clone)]
enum MenuAction {
    NewTab(String),
    NewWindow { url: String, private: bool },
    Search(String),
    Bookmark,
}

/// Longest selection shown in "Search for …".
const LABEL_CHARS: usize = 30;

fn shorten(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > LABEL_CHARS {
        format!("{}…", flat.chars().take(LABEL_CHARS).collect::<String>().trim_end())
    } else {
        flat
    }
}

impl Engine {
    pub(super) fn extend_context_menu(
        self: &Rc<Self>,
        tab: TabId,
        args: &ICoreWebView2ContextMenuRequestedEventArgs,
    ) -> windows::core::Result<()> {
        let Some(env) = self.environment() else { return Ok(()) };
        let env9: ICoreWebView2Environment9 = env.cast()?;
        // SAFETY: UI thread, args valid for the duration of the event.
        let (items, target) = unsafe { (args.MenuItems()?, args.ContextMenuTarget()?) };

        // Replaced by XIRO's own entry below.
        let mut count = 0;
        unsafe { items.Count(&mut count)? };
        for i in (0..count).rev() {
            let item = unsafe { items.GetValueAtIndex(i)? };
            let name = string_from(|p| unsafe { item.Name(p) })?;
            if name == "openLinkInNewWindow" {
                unsafe { items.RemoveValueAtIndex(i)? };
            }
        }

        let mut kind = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND::default();
        unsafe { target.Kind(&mut kind)? };
        let web = |url: &str| origin_of(url).is_some();
        let mut entries: Vec<Option<(String, MenuAction)>> = Vec::new();
        let private_window = self.profile_of_tab(tab).is_some_and(|(_, private)| private);

        if flag(|p| unsafe { target.HasLinkUri(p) })? {
            let link = string_from(|p| unsafe { target.LinkUri(p) })?;
            if web(&link) {
                entries.push(Some(("Open link in new tab".into(), MenuAction::NewTab(link.clone()))));
                entries.push(Some((
                    "Open link in new window".into(),
                    MenuAction::NewWindow { url: link.clone(), private: private_window },
                )));
                if !private_window {
                    entries.push(Some((
                        "Open link in private window".into(),
                        MenuAction::NewWindow { url: link, private: true },
                    )));
                }
            }
        }
        if kind == COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE && flag(|p| unsafe { target.HasSourceUri(p) })? {
            let source = string_from(|p| unsafe { target.SourceUri(p) })?;
            if web(&source) {
                entries.push(Some(("Open image in new tab".into(), MenuAction::NewTab(source))));
            }
        }
        if flag(|p| unsafe { target.HasSelection(p) })? {
            let selection = string_from(|p| unsafe { target.SelectionText(p) })?;
            let selection = selection.trim().to_string();
            if !selection.is_empty() {
                let engine_name = self
                    .profile_of_tab(tab)
                    .map(|(profile, _)| self.stores.get(&profile).settings.borrow().engine().name().to_string())
                    .unwrap_or_default();
                entries.push(Some((
                    format!("Search {engine_name} for “{}”", shorten(&selection)),
                    MenuAction::Search(selection),
                )));
            }
        }
        if entries.is_empty() && kind == COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_PAGE {
            entries.push(Some(("Bookmark this page…".into(), MenuAction::Bookmark)));
        }
        if entries.is_empty() {
            return Ok(());
        }
        entries.push(None);

        for (index, entry) in entries.into_iter().enumerate() {
            let item = unsafe {
                match &entry {
                    Some((label, _)) => env9.CreateContextMenuItem(
                        &HSTRING::from(label.replace('&', "&&")),
                        None,
                        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
                    )?,
                    None => env9.CreateContextMenuItem(
                        &HSTRING::new(),
                        None,
                        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
                    )?,
                }
            };
            if let Some((_, action)) = entry {
                let weak = Rc::downgrade(self);
                let handler = CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                    run_later(weak.clone(), tab, action.clone());
                    Ok(())
                }));
                let mut token = 0;
                unsafe { item.add_CustomItemSelected(&handler, &mut token)? };
            }
            unsafe { items.InsertValueAtIndex(index as u32, &item)? };
        }
        Ok(())
    }

    fn run_menu_action(self: &Rc<Self>, tab: TabId, action: MenuAction) {
        let Some(window) = self.window_of(tab) else { return };
        let Some((profile, private)) = self.profile_of_tab(tab) else { return };
        match action {
            MenuAction::NewTab(url) => {
                self.open_tab(OpenTab {
                    url: Some(url),
                    window: Some(window),
                    background: true,
                    opener: Some(tab),
                    close_if_download: true,
                    ..Default::default()
                });
            }
            MenuAction::NewWindow { url, private } => {
                self.new_window(WindowSpec { profile, private, tabs: WindowTabs::Urls(vec![url]), ..Default::default() });
            }
            MenuAction::Search(text) => {
                let url = self.stores.get(&profile).settings.borrow().engine().search_url(&text).to_string();
                self.open_tab(OpenTab {
                    url: Some(url),
                    window: Some(window),
                    private,
                    opener: Some(tab),
                    ..Default::default()
                });
            }
            MenuAction::Bookmark => {
                self.ui_event(window, serde_json::json!({ "type": "bookmarkPage", "tab": tab }));
            }
        }
    }
}

fn run_later(weak: Weak<Engine>, tab: TabId, action: MenuAction) {
    dispatcher::defer(move || {
        if let Some(engine) = weak.upgrade() {
            engine.run_menu_action(tab, action);
        }
    });
}
