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

use xiro_core::import::{self, Categories, Family, Install, Preview, Report, Roots};

#[repr(C)]
struct DataBlob {
    size: u32,
    data: *mut u8,
}

#[link(name = "crypt32")]
extern "system" {
    fn CryptUnprotectData(
        input: *const DataBlob,
        description: *mut *mut u16,
        entropy: *const DataBlob,
        reserved: *mut c_void,
        prompt: *mut c_void,
        flags: u32,
        output: *mut DataBlob,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(handle: *mut c_void) -> *mut c_void;
}

/// DPAPI as the engine uses it.
pub struct WindowsDpapi;

impl import::Dpapi for WindowsDpapi {
    fn unprotect(&self, blob: &[u8]) -> Result<Vec<u8>, String> {
        if blob.is_empty() {
            return Err("nothing to unwrap".into());
        }
        let mut input = DataBlob { size: blob.len() as u32, data: blob.as_ptr() as *mut u8 };
        let mut output = DataBlob { size: 0, data: std::ptr::null_mut() };
        // SAFETY: `input` describes `blob` exactly; `output` is filled by Windows
        // and freed with `LocalFree` after it is copied out.
        let ok = unsafe {
            CryptUnprotectData(
                &mut input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                &mut output,
            )
        };
        if ok == 0 {
            return Err("Windows could not unwrap the key for this account".into());
        }
        let bytes = if output.data.is_null() || output.size == 0 {
            Vec::new()
        } else {
            // SAFETY: Windows returned `size` readable bytes at `data`.
            unsafe { std::slice::from_raw_parts(output.data, output.size as usize).to_vec() }
        };
        // SAFETY: the block was allocated by Windows for us.
        unsafe { LocalFree(output.data as *mut c_void) };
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
