//! Website permission requests. XIRO keeps its own decisions per profile and
//! shows its own prompt; WebView2 does not remember them.

use std::rc::Rc;

use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::Interface;
use xiro_core::{
    permissions::{origin_of, PermissionKind},
    settings::PermissionDefault,
    tabs::TabId,
};

use super::{events::string_from, now_ms, Engine, PromptInfo, WindowId};
use crate::log_error;

/// A request waiting for the user.
pub(super) struct Prompt {
    pub request: u64,
    pub tab: TabId,
    pub origin: String,
    pub kind: PermissionKind,
    args: ICoreWebView2PermissionRequestedEventArgs,
    deferral: Option<ICoreWebView2Deferral>,
}

impl Prompt {
    pub(super) fn info(&self) -> PromptInfo {
        PromptInfo {
            request: self.request,
            origin: self.origin.clone(),
            kind: self.kind,
            phrase: self.kind.request_phrase(),
        }
    }

    fn finish(&mut self, allow: bool) {
        let Some(deferral) = self.deferral.take() else { return };
        // SAFETY: UI thread.
        unsafe {
            if let Err(e) = self.args.SetState(state(allow)) {
                log_error!("cannot answer a permission request: {e}");
            }
            let _ = deferral.Complete();
        }
    }
}

impl Drop for Prompt {
    fn drop(&mut self) {
        // Unanswered requests (tab closed, navigated away) are denied.
        self.finish(false);
    }
}

fn state(allow: bool) -> COREWEBVIEW2_PERMISSION_STATE {
    if allow {
        COREWEBVIEW2_PERMISSION_STATE_ALLOW
    } else {
        COREWEBVIEW2_PERMISSION_STATE_DENY
    }
}

impl Engine {
    pub(super) fn on_permission(
        self: &Rc<Self>,
        tab: TabId,
        args: ICoreWebView2PermissionRequestedEventArgs,
    ) -> windows::core::Result<()> {
        // SAFETY: UI thread.
        let uri = string_from(|p| unsafe { args.Uri(p) })?;
        let mut raw = COREWEBVIEW2_PERMISSION_KIND::default();
        unsafe { args.PermissionKind(&mut raw)? };
        let kind = PermissionKind::from_webview2(raw.0);
        if let Ok(args3) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
            unsafe { args3.SetSavesInProfile(false)? };
        }
        let deny = || unsafe { args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY) };
        let (Some(origin), Some((profile, _))) = (origin_of(&uri), self.profile_of_tab(tab)) else {
            return deny();
        };
        let data = self.stores.get(&profile);
        let stored = data.store.permission(&origin, kind).unwrap_or_else(|e| {
            log_error!("cannot read permissions: {e}");
            None
        });
        if let Some(allow) = stored {
            return unsafe { args.SetState(state(allow)) };
        }
        if data.settings.borrow().permission_default(kind) == PermissionDefault::Block {
            return deny();
        }
        // SAFETY: UI thread.
        let deferral = unsafe { args.GetDeferral()? };
        let request = self.state.borrow_mut().request_id();
        let prompt = Prompt { request, tab, origin, kind, args, deferral: Some(deferral) };
        self.state.borrow_mut().prompts.push(prompt);
        self.publish();
        Ok(())
    }

    /// The user's answer. "Remember" also answers other pending requests for
    /// the same site and permission.
    pub fn answer_permission(self: &Rc<Self>, window: WindowId, request: u64, allow: bool, remember: bool) {
        let taken = {
            let mut s = self.state.borrow_mut();
            let Some(at) = s.prompts.iter().position(|p| p.request == request) else { return };
            let prompt = s.prompts.remove(at);
            let mut same = Vec::new();
            if remember {
                let mut i = 0;
                while i < s.prompts.len() {
                    if s.prompts[i].origin == prompt.origin && s.prompts[i].kind == prompt.kind {
                        same.push(s.prompts.remove(i));
                    } else {
                        i += 1;
                    }
                }
            }
            same.insert(0, prompt);
            same
        };
        let Some((profile, private)) = self.profile_of_tab(taken[0].tab) else { return };
        if remember && !private {
            let data = self.stores.get(&profile);
            let first = &taken[0];
            if let Err(e) = data.store.set_permission(&first.origin, first.kind, Some(allow), now_ms()) {
                log_error!("cannot save the permission: {e}");
            }
            self.bump(|v| v.permissions += 1);
        }
        for mut prompt in taken {
            prompt.finish(allow);
        }
        self.publish();
        self.focus_window_content(window);
    }

    pub(super) fn cancel_prompts_for(self: &Rc<Self>, tab: TabId) {
        let cancelled: Vec<Prompt> = {
            let mut s = self.state.borrow_mut();
            let (cancelled, keep): (Vec<_>, Vec<_>) = s.prompts.drain(..).partition(|p| p.tab == tab);
            s.prompts = keep;
            cancelled
        };
        if !cancelled.is_empty() {
            drop(cancelled);
            self.publish();
        }
    }
}
