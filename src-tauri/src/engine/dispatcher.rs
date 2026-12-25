//! A message-only window on the UI thread. It runs closures on a later turn of
//! the message loop, drives a periodic tick, and receives URLs from a second
//! XIRO start (see `crate::instance`).
//!
//! WebView2 event handlers must not close or create WebViews synchronously, and
//! Tauri's `run_on_main_thread` executes immediately when already on the main
//! thread, so tasks are posted here instead.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    panic::{catch_unwind, AssertUnwindSafe},
    rc::Rc,
};

use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::{DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, KillTimer, PostMessageW, RegisterClassW, SetTimer, HWND_MESSAGE,
            WINDOW_EX_STYLE,
            WINDOW_STYLE, WM_APP, WM_COPYDATA, WM_TIMER, WNDCLASSW,
        },
    },
};

use crate::log_error;

const WM_RUN_TASK: u32 = WM_APP + 0x51;
const TICK_TIMER: usize = 1;
pub const CLASS_NAME: &str = "XiroDispatcher";
const CLASS: PCWSTR = w!("XiroDispatcher");
/// `dwData` of the message another XIRO instance sends.
pub const COPYDATA_OPEN: usize = 0x5849_524F;
const MAX_MESSAGE_BYTES: u32 = 256 * 1024;

type Task = Box<dyn FnOnce()>;
type Tick = Rc<dyn Fn()>;
type Handler = Rc<dyn Fn(String)>;

thread_local! {
    static WINDOW: Cell<isize> = const { Cell::new(0) };
    static QUEUE: RefCell<VecDeque<Task>> = const { RefCell::new(VecDeque::new()) };
    static TICK: RefCell<Option<Tick>> = const { RefCell::new(None) };
    static MESSAGES: RefCell<Option<Handler>> = const { RefCell::new(None) };
}

fn run(task: impl FnOnce()) {
    if catch_unwind(AssertUnwindSafe(task)).is_err() {
        log_error!("deferred task panicked");
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_RUN_TASK => {
            if let Some(task) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
                run(task);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TICK_TIMER => {
            if let Some(tick) = TICK.with(|t| t.borrow().clone()) {
                run(move || tick());
            }
            LRESULT(0)
        }
        WM_COPYDATA => {
            let data = lparam.0 as *const COPYDATASTRUCT;
            if data.is_null() || (*data).dwData != COPYDATA_OPEN || (*data).cbData > MAX_MESSAGE_BYTES {
                return LRESULT(0);
            }
            let bytes = if (*data).cbData == 0 {
                &[][..]
            } else {
                std::slice::from_raw_parts((*data).lpData.cast::<u8>(), (*data).cbData as usize)
            };
            let message = String::from_utf8_lossy(bytes).into_owned();
            // The sender is blocked until we return.
            defer(move || {
                if let Some(handler) = MESSAGES.with(|m| m.borrow().clone()) {
                    handler(message);
                }
            });
            LRESULT(1)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Creates the window. `title` identifies this XIRO instance to other starts.
pub(super) fn install(title: &str) {
    if WINDOW.get() != 0 {
        return;
    }
    // SAFETY: registers a class and creates a message-only window on the UI thread.
    unsafe {
        let instance = GetModuleHandleW(None).map(|m| HINSTANCE(m.0)).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        match CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            &HSTRING::from(title),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance),
            None,
        ) {
            Ok(hwnd) => WINDOW.set(hwnd.0 as isize),
            Err(e) => log_error!("cannot create dispatcher window: {e}"),
        }
    }
}

fn window() -> HWND {
    HWND(WINDOW.get() as *mut core::ffi::c_void)
}

pub fn defer(task: impl FnOnce() + 'static) {
    QUEUE.with(|q| q.borrow_mut().push_back(Box::new(task)));
    // SAFETY: posting to our own window.
    if let Err(e) = unsafe { PostMessageW(Some(window()), WM_RUN_TASK, WPARAM(0), LPARAM(0)) } {
        log_error!("cannot schedule task: {e}");
    }
}

/// Changes how often the tick runs, keeping the callback. Called when the
/// browser moves between "busy" and "idle" so an idle window is not woken up
/// every second for work that has nothing to do.
pub(super) fn retune_tick(milliseconds: u32) {
    // SAFETY: the timer belongs to our own window and the callback stays put.
    unsafe {
        KillTimer(Some(window()), TICK_TIMER).ok();
        if SetTimer(Some(window()), TICK_TIMER, milliseconds, None) == 0 {
            log_error!("cannot retune the timer");
        }
    }
}

pub(super) fn set_tick(milliseconds: u32, tick: impl Fn() + 'static) {
    TICK.with(|t| *t.borrow_mut() = Some(Rc::new(tick)));
    // SAFETY: a timer on our own window.
    if unsafe { SetTimer(Some(window()), TICK_TIMER, milliseconds, None) } == 0 {
        log_error!("cannot start the timer");
    }
}

pub(super) fn set_message_handler(handler: impl Fn(String) + 'static) {
    MESSAGES.with(|m| *m.borrow_mut() = Some(Rc::new(handler)));
}
