//! WebView2 Runtime detection. Clean Windows 10 PCs may not have it.

use std::path::Path;

use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
// The glob above exports its own one-parameter `Result`; keep the standard one.
use std::result::Result;
use windows::{
    core::{w, HSTRING, PCWSTR, PWSTR},
    Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK},
};

use crate::{engine::MIN_RUNTIME_VERSION, log_error, log_info};

/// Returns the runtime version, or why the app cannot run.
pub fn check(runtime_dir: Option<&Path>) -> Result<String, String> {
    let dir = runtime_dir.map(|p| HSTRING::from(p.as_os_str()));
    let dir_ptr = dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr()));
    let mut version = PWSTR::null();
    // SAFETY: `version` is freed by `take_pwstr`.
    let found = unsafe { GetAvailableCoreWebView2BrowserVersionString(dir_ptr, &mut version) };
    let version = match found {
        Ok(()) if !version.is_null() => take_pwstr(version),
        Ok(()) => return Err("The Microsoft Edge WebView2 Runtime is not installed.".into()),
        Err(e) => return Err(format!("The Microsoft Edge WebView2 Runtime is not available ({e}).")),
    };
    let mut order = 0i32;
    // "135.0.3179.98 beta" style suffixes are accepted by CompareBrowserVersions.
    let compared = unsafe {
        CompareBrowserVersions(&HSTRING::from(version.as_str()), &HSTRING::from(MIN_RUNTIME_VERSION), &mut order)
    };
    if compared.is_ok() && order < 0 {
        return Err(format!(
            "The WebView2 Runtime {version} is too old; XIRO needs {MIN_RUNTIME_VERSION} or newer."
        ));
    }
    log_info!("WebView2 runtime {version} found");
    Ok(version)
}

pub fn show_missing_runtime(message: &str, silent: bool) {
    log_error!("{message}");
    if silent {
        return; // self-tests run unattended
    }
    show_error(&format!(
        "{message}\n\nDownload it from:\nhttps://developer.microsoft.com/microsoft-edge/webview2/"
    ));
}

pub fn show_error(message: &str) {
    log_error!("{message}");
    // SAFETY: modal message box with no owner.
    unsafe {
        MessageBoxW(None, &HSTRING::from(message), w!("XIRO BROWSER"), MB_OK | MB_ICONERROR);
    }
}
