//! The shared WebView2 environment (browser process + profile) and recovery
//! when the browser process dies.

use std::{rc::Rc, time::Instant};

use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{HSTRING, PCWSTR, PWSTR};
use xiro_core::{
    internal::InternalPage,
    tabs::{TabId, TabStatus},
};

use super::{
    current, dispatcher, Engine, EngineStatus, Fullscreen, WindowId, MAX_BROWSER_RECOVERIES_PER_MINUTE,
    MIN_RUNTIME_VERSION,
};
use crate::{log_error, log_info};

const RUNTIME_HELP: &str =
    "Install the Microsoft Edge WebView2 Runtime from https://developer.microsoft.com/microsoft-edge/webview2/";

impl Engine {
    pub(super) fn create_environment(self: &Rc<Self>) {
        let generation = self.state.borrow().generation;
        let options = CoreWebView2EnvironmentOptions::default();
        // SAFETY: the options object is not shared yet.
        unsafe {
            options.set_target_compatible_browser_version(MIN_RUNTIME_VERSION.to_string());
            options.set_additional_browser_arguments(self.config.additional_browser_args.clone());
        }
        let options: ICoreWebView2EnvironmentOptions = options.into();

        let weak = Rc::downgrade(self);
        let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |result, env: Option<ICoreWebView2Environment>| {
                if let Some(engine) = weak.upgrade() {
                    engine.on_environment(generation, result, env);
                }
                Ok(())
            },
        ));

        let runtime_dir = self.config.runtime_dir.as_ref().map(|p| HSTRING::from(p.as_os_str()));
        let user_data = HSTRING::from(self.config.webview_data_dir().as_os_str());
        // SAFETY: UI thread (STA); all strings outlive the call.
        let started = unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                runtime_dir.as_ref().map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr())),
                &user_data,
                &options,
                &handler,
            )
        };
        if let Err(e) = started {
            self.environment_failed(&e.to_string());
        }
    }

    fn on_environment(
        self: &Rc<Self>,
        generation: u32,
        result: windows::core::Result<()>,
        env: Option<ICoreWebView2Environment>,
    ) {
        if self.state.borrow().generation != generation || self.state.borrow().shutting_down {
            return;
        }
        let env = match (result, env) {
            (Ok(()), Some(env)) => env,
            (result, _) => {
                self.environment_failed(&format!("{result:?}"));
                return;
            }
        };
        let mut version = PWSTR::null();
        let version = match unsafe { env.BrowserVersionString(&mut version) } {
            Ok(()) => take_pwstr(version),
            Err(_) => "unknown".into(),
        };
        log_info!("WebView2 environment ready, runtime {version}");

        let waiting: Vec<TabId> = {
            let mut s = self.state.borrow_mut();
            s.env = Some(env);
            s.status = EngineStatus::Ready { runtime_version: version };
            s.views.iter().filter(|(_, v)| v.controller.is_none()).map(|(id, _)| *id).collect()
        };
        // Creating a controller inside this completion handler is allowed, but
        // keeps the handler short.
        let weak = Rc::downgrade(self);
        dispatcher::defer(move || {
            let Some(engine) = weak.upgrade() else { return };
            for id in waiting {
                engine.create_controller(id);
            }
        });
        self.publish();
    }

    fn environment_failed(self: &Rc<Self>, detail: &str) {
        log_error!("WebView2 environment creation failed: {detail}");
        self.state.borrow_mut().status =
            EngineStatus::Failed { message: format!("Could not start WebView2 ({detail}). {RUNTIME_HELP}") };
        self.publish();
    }

    /// The browser process showing web pages exited, taking every tab's
    /// WebView with it. Build a new environment and reload the selected tab of
    /// each window; other tabs reload when selected. Back/forward history of
    /// the old WebViews cannot be recovered.
    pub(super) fn recover_browser_process(self: &Rc<Self>, generation: u32) {
        let (views, prompts, new_generation) = {
            let mut s = self.state.borrow_mut();
            // Every tab reports the same crash; only the first one acts.
            if s.shutting_down || s.generation != generation {
                return;
            }
            let now = Instant::now();
            s.recoveries.retain(|t| now.duration_since(*t).as_secs() < 60);
            if s.recoveries.len() >= MAX_BROWSER_RECOVERIES_PER_MINUTE {
                s.status = EngineStatus::Failed {
                    message: "The browser engine keeps crashing. Restart XIRO.".into(),
                };
                drop(s);
                self.publish();
                return;
            }
            s.recoveries.push(now);
            s.total_recoveries += 1;
            s.generation += 1;
            s.env = None;
            s.status = EngineStatus::Starting;
            for window in s.windows.values_mut() {
                window.find = None;
                if let Fullscreen::Element { user, .. } = window.fullscreen {
                    window.fullscreen = if user { Fullscreen::User } else { Fullscreen::No };
                }
                let active = window.strip.active();
                let ids: Vec<TabId> = window.strip.tabs().iter().map(|t| t.id).collect();
                for id in ids {
                    if let Some(tab) = window.strip.get_mut(id) {
                        if InternalPage::parse(&tab.url).is_none() {
                            tab.loading = false;
                            tab.audible = false;
                            tab.can_go_back = false;
                            tab.can_go_forward = false;
                            tab.status = TabStatus::Ok;
                            tab.asleep = Some(id) != active;
                        }
                    }
                }
            }
            s.extras.clear();
            s.detached.clear();
            for download in &mut s.downloads {
                download.process_lost();
            }
            (std::mem::take(&mut s.views), std::mem::take(&mut s.prompts), s.generation)
        };
        log_error!("the browser process exited; restoring {} tab(s)", views.len());
        drop(prompts);
        drop(views);
        let windows: Vec<WindowId> = self.window_ids();
        for window in windows {
            if let Some(active) = self.active_tab(window) {
                self.wake(active);
            }
            self.show_active(window);
        }
        self.publish();

        // Give the dead browser's child processes a moment to release the
        // user data folder before starting a new one.
        let app = self.app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let _ = app.run_on_main_thread(move || {
                if let Some(engine) = current() {
                    let retry = {
                        let s = engine.state.borrow();
                        s.generation == new_generation && s.env.is_none()
                    };
                    if retry {
                        engine.create_environment();
                    }
                }
            });
        });
    }
}
