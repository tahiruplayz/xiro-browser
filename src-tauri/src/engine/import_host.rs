//! The Windows half of the importer: where the other browsers keep their data,
//! and how their DNKEY/`v10` secrets are unwrapped.
//!
//! `CryptUnprotectData` is declared here by hand for the same reason the system
//! counters are: it is a stable `crypt32` entry point, and keeping it local means
//! the importer cannot break on a bindings-crate version. The call only ever runs
//! as the logged-in Windows user, which is exactly the protection Chromium itself
//! relies on — it is not a way around DPAPI.
//!
//! No value read here is ever logged: the module returns counts and, for passwords
//! and cookies, plaintext that goes straight into the run's result and no further.

use std::{ffi::c_void, path::PathBuf};

use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2_2, ICoreWebView2CookieManager, COREWEBVIEW2_COOKIE_SAME_SITE_KIND,
    COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX, COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE,
    COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT,
};
use windows::core::{Interface, HSTRING};
use xiro_core::import::{self, Categories, HistoricCookie, Family, Install, Preview, Report, Roots};

/// DPAPI as the engine uses it: `CryptUnprotectData` from the `windows` crate,
/// running as the logged-in user exactly like the other browsers do.
pub struct WindowsDpapi;

impl import::Dpapi for WindowsDpapi {
    fn unprotect(&self, blob: &[u8]) -> Result<Vec<u8>, String> {
        use windows::Win32::{
            Foundation::{LocalFree, HLOCAL},
            Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB},
        };
        if blob.is_empty() {
            return Err("nothing to unwrap".into());
        }
        let mut input = CRYPT_INTEGER_BLOB { cbData: blob.len() as u32, pbData: blob.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `input` describes `blob` exactly; `output` is written by Windows
        // and freed with `LocalFree` once it has been copied out.
        unsafe {
            CryptUnprotectData(&input, None, None, None, None, 0, &mut output)
                .map_err(|_| "Windows could not unwrap the key for this account".to_string())?;
        }
        let bytes = if output.pbData.is_null() || output.cbData == 0 {
            Vec::new()
        } else {
            // SAFETY: Windows returned `cbData` readable bytes at `pbData`.
            unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() }
        };
        // SAFETY: the block was allocated by `crypt32` for this process.
        unsafe {
            LocalFree(Some(HLOCAL(output.pbData as *mut c_void)));
        }
        if bytes.is_empty() {
            Err("the unwrapped key was empty".into())
        } else {
            Ok(bytes)
        }
    }
}

/// `%LOCALAPPDATA%` and `%APPDATA%` for the current user.
pub fn roots() -> Roots {
    Roots {
        local_app_data: std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        roaming_app_data: std::env::var_os("APPDATA").map(PathBuf::from),
    }
}

/// Every readable browser install, newest-detectable first.
pub fn detect() -> Vec<Install> {
    import::detect(&roots())
}

fn install_for(installs: &[Install], profile: &str) -> Option<(Install, import::Profile)> {
    let wanted = PathBuf::from(profile);
    for install in installs {
        for candidate in &install.profiles {
            if candidate.dir == wanted {
                return Some((install.clone(), candidate.clone()));
            }
        }
    }
    None
}

/// Counts for one profile, refusing any path that is not a detected profile.
pub fn preview(profile: &str) -> Result<Preview, String> {
    let installs = detect();
    let (install, candidate) =
        install_for(&installs, profile).ok_or("that profile is not one XIRO can read")?;
    let mut preview = import::preview(install.family, &candidate.dir);
    // Whether the key can be unwrapped decides what the wizard promises.
    if install.family == Family::Chromium {
        let key = import::master_key(&install.root.join("Local State"), &WindowsDpapi);
        if key.is_err() && preview.passwords > 0 {
            preview.notes.push(
                "The other browser's encryption key cannot be unwrapped for this Windows account, so its passwords cannot be read."
                    .to_string(),
            );
        }
    }
    Ok(preview)
}

/// Runs the import into the given profile store.
pub fn run(
    store: &xiro_core::store::Store,
    family: Family,
    profile: &str,
    categories: Categories,
    now: i64,
) -> Result<Report, String> {
    let installs = detect();
    let (install, candidate) = install_for(&installs, profile).ok_or("that profile is not one XIRO can read")?;
    if install.family != family {
        return Err("the profile does not belong to that browser".into());
    }
    let mut report = import::apply(store, family, &candidate.dir, categories, now, 5_000)?;
    let preview = import::preview(family, &candidate.dir);
    let key_available = install.family != Family::Chromium
        || import::master_key(&install.root.join("Local State"), &WindowsDpapi).is_ok();
    report.explain(&preview, key_available);
    Ok(report)
}

/// The cookies of a profile, decrypted where the browser allows it, plus how many
/// app-bound ones had to be left behind.
pub fn cookies_for(family: Family, profile: &str) -> Result<(Vec<HistoricCookie>, usize), String> {
    let installs = detect();
    let (install, candidate) =
        install_for(&installs, profile).ok_or("that profile is not one XIRO can read")?;
    let key = if family == Family::Chromium {
        import::master_key(&install.root.join("Local State"), &WindowsDpapi).ok()
    } else {
        None
    };
    let cookies = import::read_cookies(family, &candidate.dir, key.as_deref());
    Ok((cookies.cookies, cookies.app_bound))
}

/// `expires` (Unix milliseconds) → the OLE date WebView2 expects: days since
/// 1899-12-30, as a double.
fn ole_date(unix_ms: i64) -> f64 {
    const UNIX_EPOCH_AS_OLE_DAYS: f64 = 25_569.0;
    unix_ms as f64 / 86_400_000.0 + UNIX_EPOCH_AS_OLE_DAYS
}

fn same_site(kind: Option<i8>) -> COREWEBVIEW2_COOKIE_SAME_SITE_KIND {
    match kind {
        Some(0) => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE,
        Some(2) => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT,
        // Chromium treats an unset SameSite as Lax, and so does this.
        _ => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX,
    }
}

fn write_cookie(manager: &ICoreWebView2CookieManager, cookie: &HistoricCookie) -> Result<(), String> {
    let name = HSTRING::from(&cookie.name);
    let value = HSTRING::from(&cookie.value);
    let domain = HSTRING::from(&cookie.host);
    let path = HSTRING::from(&cookie.path);
    // SAFETY: UI thread; all four strings outlive the call.
    unsafe {
        let created = manager.CreateCookie(&name, &value, &domain, &path).map_err(|e| e.to_string())?;
        let _ = created.SetIsSecure(cookie.secure);
        let _ = created.SetIsHttpOnly(cookie.http_only);
        let _ = created.SetSameSite(same_site(cookie.same_site));
        if let Some(expires) = cookie.expires {
            let _ = created.SetExpires(ole_date(expires));
        }
        manager.AddOrUpdateCookie(&created).map_err(|e| e.to_string())
    }
}

/// Writes imported cookies into WebView2's own store for this profile.
///
/// One live WebView of the profile is enough: WebView2 keeps the cookie jar per
/// profile, so every tab of it sees the cookies afterwards. Returns how many were
/// written and how many WebView2 refused.
pub fn apply_cookies(views: &[ICoreWebView2], cookies: &[HistoricCookie]) -> (usize, usize) {
    let mut manager: Option<ICoreWebView2CookieManager> = None;
    for view in views {
        // SAFETY: the vtable call is made on the UI thread with a live interface.
        let found = unsafe {
            view.cast::<ICoreWebView2_2>().and_then(|webview| webview.CookieManager())
        };
        if let Ok(found) = found {
            manager = Some(found);
            break;
        }
    }
    let Some(manager) = manager else {
        return (0, cookies.len());
    };
    let mut written = 0;
    let mut refused = 0;
    for cookie in cookies {
        match write_cookie(&manager, cookie) {
            Ok(()) => written += 1,
            Err(e) => {
                crate::log_error!("could not write an imported cookie: {e}");
                refused += 1;
            }
        }
    }
    (written, refused)
}
