//! Memory saver: hidden tabs give memory back, are suspended, and after a long
//! time are discarded (and reloaded when opened again).

use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::Interface;
use xiro_core::tabs::TabId;

use super::{events::guard, Engine};
use crate::log_error;

/// Hidden tabs are asked to use less memory after this long.
const LOW_MEMORY_AFTER: Duration = Duration::from_secs(10);
/// On battery the same request is made sooner: the goal there is fewer wake-ups
/// and a smaller working set, and a reload costs less than the memory pressure.
const LOW_MEMORY_AFTER_ON_BATTERY: Duration = Duration::from_secs(5);
/// Under memory pressure a hidden tab may be dropped once it has been out of
/// sight this long, whatever the profile's own time limit says.
const PRESSURE_GRACE: Duration = Duration::from_secs(45);
/// One tab at most is dropped per tick, so a pressured machine does not stall
/// the UI thread by tearing down four renderers in one go.
const PRESSURE_DROPS_PER_TICK: usize = 1;

impl Engine {
    /// Applied when a view's visibility changes.
    pub(super) fn on_view_shown(&self, tab: TabId, shown: bool) {
        let (webview, low) = {
            let mut s = self.state.borrow_mut();
            let Some(view) = s.views.get_mut(&tab) else { return };
            if shown {
                view.hidden_since = None;
                view.suspended = false;
                let low = std::mem::take(&mut view.low_memory);
                (view.webview.clone(), low)
            } else {
                view.hidden_since.get_or_insert_with(Instant::now);
                (None, false)
            }
        };
        if low {
            if let Some(webview) = webview {
                set_memory_target(&webview, false);
            }
        }
    }

    pub fn run_memory_saver(self: &Rc<Self>, now: Instant) {
        #[derive(Clone, Copy, PartialEq)]
        enum Step {
            Low,
            Suspend,
            Discard,
            /// Dropped early because the machine ran short of memory.
            DiscardUnderPressure,
        }
        let pressure = super::sysinfo::low_memory();
        let on_battery = super::sysinfo::on_battery();
        let steps: Vec<(TabId, Step)> = {
            let s = self.state.borrow();
            s.views
                .iter()
                .filter_map(|(id, view)| {
                    let hidden = now.saturating_duration_since(view.hidden_since?);
                    let window = s.windows.get(&view.window)?;
                    // The selected tab of a window is never touched.
                    if window.strip.active() == Some(*id) || s.detached.contains(id) {
                        return None;
                    }
                    let tab = window.strip.get(*id)?;
                    let busy = tab.audible
                        || tab.loading
                        || !view.committed
                        || s.downloads.iter().any(|d| d.tab == *id && d.is_active())
                        || s.prompts.iter().any(|p| p.tab == *id);
                    let thresholds = self.stores.get(&window.profile).settings.borrow().memory_saver.thresholds();
                    let (suspend, discard) = thresholds?;
                    // Half the time limits on battery: suspending sooner is the
                    // cheap way to keep a laptop's working set small.
                    let scale = if on_battery { 0.5 } else { 1.0 };
                    let suspend = Duration::from_secs((suspend as f64 * scale) as u64);
                    let discard = Duration::from_secs((discard as f64 * scale) as u64);
                    let low_after = if on_battery { LOW_MEMORY_AFTER_ON_BATTERY } else { LOW_MEMORY_AFTER };
                    let internal = xiro_core::internal::InternalPage::parse(&tab.url).is_some();
                    let droppable = !busy && !tab.pinned && !internal;
                    let step = if droppable && hidden >= discard {
                        Step::Discard
                    } else if pressure && droppable && hidden >= PRESSURE_GRACE {
                        Step::DiscardUnderPressure
                    } else if !busy && !view.suspended && hidden >= suspend {
                        Step::Suspend
                    } else if !view.low_memory && hidden >= low_after {
                        Step::Low
                    } else {
                        return None;
                    };
                    Some((*id, step))
                })
                .collect()
        };
        let mut pressure_drops = 0;
        for (id, step) in steps {
            match step {
                Step::Discard => self.discard_view(id),
                Step::DiscardUnderPressure => {
                    if pressure_drops < PRESSURE_DROPS_PER_TICK {
                        pressure_drops += 1;
                        self.discard_view(id);
                    }
                }
                Step::Low => {
                    if let Some(view) = self.state.borrow_mut().views.get_mut(&id) {
                        view.low_memory = true;
                    }
                    if let Some(webview) = self.webview_of(id) {
                        set_memory_target(&webview, true);
                    }
                }
                Step::Suspend => self.suspend(id),
            }
        }
    }

    fn suspend(self: &Rc<Self>, id: TabId) {
        let Some(webview) = self.webview_of(id) else { return };
        let Ok(webview3) = webview.cast::<ICoreWebView2_3>() else { return };
        if let Some(view) = self.state.borrow_mut().views.get_mut(&id) {
            view.suspended = true;
        }
        let weak = Rc::downgrade(self);
        let done = TrySuspendCompletedHandler::create(Box::new(move |result, suspended| {
            guard("TrySuspend", || {
                if result.is_err() || !suspended {
                    if let Some(engine) = weak.upgrade() {
                        if let Some(view) = engine.state.borrow_mut().views.get_mut(&id) {
                            view.suspended = false;
                        }
                    }
                }
                Ok(())
            })
        }));
        // SAFETY: UI thread; the controller is invisible.
        if let Err(e) = unsafe { webview3.TrySuspend(&done) } {
            log_error!("cannot suspend a tab: {e}");
        }
    }
}

fn set_memory_target(webview: &ICoreWebView2, low: bool) {
    let Ok(webview19) = webview.cast::<ICoreWebView2_19>() else { return };
    let level = if low {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    // SAFETY: UI thread.
    if let Err(e) = unsafe { webview19.SetMemoryUsageTargetLevel(level) } {
        log_error!("cannot set the memory target: {e}");
    }
}
