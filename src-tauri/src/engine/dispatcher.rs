//! Runs closures on a later turn of the UI message loop.
//!
//! WebView2 event handlers must not close or create WebViews synchronously, and
//! Tauri's `run_on_main_thread` executes immediately when already on the main
//! thread, so we post to our own message-only window instead.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    panic::{catch_unwind, AssertUnwindSafe},
};

use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, PostMessageW, RegisterClassW, HWND_MESSAGE, WINDOW_EX_STYLE,
            WINDOW_STYLE, WM_APP, WNDCLASSW,
        },
    },
};

use crate::log_error;

const WM_RUN_TASK: u32 = WM_APP + 0x51;
const CLASS: PCWSTR = w!("XiroDispatcher");

type Task = Box<dyn FnOnce()>;

thread_local! {
    static WINDOW: Cell<isize> = const { Cell::new(0) };
    static QUEUE: RefCell<VecDeque<Task>> = const { RefCell::new(VecDeque::new()) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_RUN_TASK {
        let task = QUEUE.with(|q| q.borrow_mut().pop_front());
        if let Some(task) = task {
            if catch_unwind(AssertUnwindSafe(task)).is_err() {
                log_error!("deferred task panicked");
            }
        }
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub(super) fn install() {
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
            PCWSTR::null(),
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

pub(super) fn defer(task: impl FnOnce() + 'static) {
    let hwnd = HWND(WINDOW.get() as *mut core::ffi::c_void);
    QUEUE.with(|q| q.borrow_mut().push_back(Box::new(task)));
    // SAFETY: posting to our own window.
    if let Err(e) = unsafe { PostMessageW(Some(hwnd), WM_RUN_TASK, WPARAM(0), LPARAM(0)) } {
        log_error!("cannot schedule task: {e}");
    }
}
