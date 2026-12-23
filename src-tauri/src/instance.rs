//! One XIRO per data folder: a second start hands its URLs to the first one.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    time::Duration,
};

use windows::{
    core::{HSTRING, PCWSTR},
    Win32::{
        Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, WPARAM},
        System::DataExchange::COPYDATASTRUCT,
        UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, FindWindowExW, SendMessageTimeoutW, ASFW_ANY, HWND_MESSAGE, SMTO_ABORTIFHUNG,
            WM_COPYDATA,
        },
    },
};

use crate::{engine::dispatcher, log_error, log_info};

// Declared here: the `windows` crate version needs its large Security bindings
// only for the attributes pointer, which is null.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(attributes: *const core::ffi::c_void, initial_owner: i32, name: PCWSTR) -> HANDLE;
}

/// Name shared by all starts with the same data folder.
pub fn window_name(data_dir: &Path) -> String {
    let mut hasher = DefaultHasher::new();
    data_dir.to_string_lossy().to_lowercase().trim_end_matches(['\\', '/']).hash(&mut hasher);
    format!("XIRO-Browser-{:016x}", hasher.finish())
}

/// Returns true if another instance was found and given `urls`; the caller
/// should then exit. Otherwise this process owns the data folder.
pub fn forward_to_running(data_dir: &Path, urls: &[String]) -> bool {
    let name = window_name(data_dir);
    let mutex_name = HSTRING::from(format!("Local\\{name}"));
    // SAFETY: a named mutex; the handle is intentionally kept until exit.
    let existing = unsafe {
        let handle = CreateMutexW(core::ptr::null(), 0, PCWSTR(mutex_name.as_ptr()));
        if handle.is_invalid() {
            log_error!("cannot create the instance mutex: {}", windows::core::Error::from_thread());
            false
        } else {
            GetLastError() == ERROR_ALREADY_EXISTS
        }
    };
    if !existing {
        return false;
    }
    let class = HSTRING::from(dispatcher::CLASS_NAME);
    let title = HSTRING::from(name);
    // The first instance may still be starting.
    let mut target = None;
    for _ in 0..50 {
        // SAFETY: looking up a message-only window by class and title.
        if let Ok(hwnd) = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, &class, &title) } {
            target = Some(hwnd);
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let Some(target) = target else {
        log_error!("XIRO is already running but does not respond");
        return false;
    };
    if send(target, urls) {
        log_info!("handed {} URL(s) to the running XIRO", urls.len());
        true
    } else {
        false
    }
}

fn send(target: HWND, urls: &[String]) -> bool {
    let mut bytes = serde_json::to_vec(urls).unwrap_or_default();
    let data = COPYDATASTRUCT {
        dwData: dispatcher::COPYDATA_OPEN,
        cbData: bytes.len() as u32,
        lpData: bytes.as_mut_ptr().cast(),
    };
    let mut result = 0usize;
    // SAFETY: `data` and `bytes` outlive the synchronous send.
    let sent = unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        SendMessageTimeoutW(
            target,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&data as *const _ as isize),
            SMTO_ABORTIFHUNG,
            5000,
            Some(&mut result),
        )
    };
    sent.0 != 0 && result == 1
}
