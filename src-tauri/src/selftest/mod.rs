//! `xiro-browser --self-test`: drives the real browser (engine, UI and WebView2
//! instances in real windows), then exits with 0 (all passed), 1 (failures) or
//! 3 (timed out). Evidence goes to the report directory.

mod cases;
mod features;
mod harness;
mod report;
mod server;

use std::{
    collections::BTreeMap,
    panic::{catch_unwind, AssertUnwindSafe},
    path::PathBuf,
    time::{Duration, Instant},
};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use windows::{
    core::{s, w},
    Win32::System::{
        LibraryLoader::{GetModuleHandleW, GetProcAddress},
        SystemInformation::{GetNativeSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, OSVERSIONINFOW, SYSTEM_INFO},
    },
};

use xiro_core::tabs::TabId;

use self::{
    harness::Harness,
    report::{Case, Report, Status},
};
use crate::{cli::SelfTest, log_error, log_info};

const WATCHDOG: Duration = Duration::from_secs(25 * 60);

pub enum Abort {
    Skip(String),
    Fail(String),
}

impl From<String> for Abort {
    fn from(message: String) -> Self {
        Abort::Fail(message)
    }
}

pub type CaseResult = Result<(), Abort>;
type CaseFn = fn(&Harness, &mut Case, &mut Ctx) -> CaseResult;

/// State shared by cases; later cases reuse tabs A and B.
pub struct Ctx {
    report_dir: PathBuf,
    runtime_version: Option<String>,
    a: Option<TabId>,
    b: Option<TabId>,
}

impl Ctx {
    fn a(&self) -> Result<TabId, Abort> {
        self.a.ok_or_else(|| Abort::Skip("tab A was not created".into()))
    }
    fn b(&self) -> Result<TabId, Abort> {
        self.b.ok_or_else(|| Abort::Skip("tab B was not created".into()))
    }
}

/// The full suite, in order.
const ALL: &[(&str, &str, CaseFn)] = &[
    ("engine_ready", "WebView2 environment and first window start", cases::engine_ready),
    ("independent_webviews", "Independent WebView2 instances in one window", cases::independent_webviews),
    ("renderer_processes", "Different sites get different renderer processes", cases::renderer_processes),
    ("switching", "Switching tabs preserves page state", cases::switching_preserves_state),
    ("navigation", "Navigation and history are per tab", cases::navigation_independence),
    ("cookies", "Cookies and storage are shared by normal tabs", cases::cookies_and_storage),
    ("redirects_errors", "Redirects, errors, reload and stop", cases::redirects_errors_reload_stop),
    ("blocked_navigation", "Web content cannot reach local files or app origins", cases::blocked_navigations),
    ("no_ipc", "Web content has no IPC or host access", cases::no_host_access),
    ("popup", "window.open opens a connected tab", cases::popup_window_open),
    ("target_blank", "target=_blank link click opens a tab", cases::popup_target_blank),
    ("popup_blocked", "Popups without a user gesture are blocked", cases::popup_blocked),
    ("keyboard", "Keyboard shortcuts while web content has focus", cases::keyboard_shortcuts),
    ("chrome_ui", "Toolbar UI drives the engine end to end", cases::chrome_ui),
    ("internal_pages", "XIRO pages share a tab's history with web pages", features::internal_pages),
    ("tab_management", "Duplicate, pin, mute, groups, closed tabs, moving tabs", features::tab_management),
    ("private_window", "Private windows are isolated and leave no trace", features::private_window),
    ("bookmarks", "Bookmarks", features::bookmarks),
    ("history", "History and address bar suggestions", features::history),
    ("find", "Find in page", features::find_in_page),
    ("zoom", "Zoom is remembered per site", features::zoom),
    ("downloads", "Downloads", features::downloads),
    ("permissions", "Site permission prompts", features::permissions),
    ("https_only", "HTTPS-only mode", features::https_only),
    ("settings", "Settings", features::settings),
    ("free_widgets", "Widgets can be put anywhere on the page", features::free_widgets),
    ("video_wallpaper", "Video wallpapers are allowed by the content policy", features::video_wallpaper),
    ("profiles", "Profiles are separate", features::profiles),
    ("memory_saver", "Memory saver discards and restores hidden tabs", features::memory_saver),
    ("close_releases", "Closing a tab releases its resources", cases::close_releases_resources),
    ("leak", "Repeated create/close does not leak", cases::repeated_create_close),
    ("renderer_crash", "Renderer crash is contained and recoverable", cases::renderer_crash),
    ("browser_crash", "Browser process crash is recovered", cases::browser_process_crash),
    ("real_sites", "Real websites in separate tabs", cases::real_sites),
    ("performance", "CPU, memory and latency measurements", cases::performance_probe),
    ("persist_setup", "Write data for the restart test", features::persist_setup),
];

/// Run after a restart.
const PERSIST_VERIFY: &[(&str, &str, CaseFn)] = &[
    ("restored", "Tabs are restored after a restart", features::restored_session),
    ("persisted", "Profile data survives a restart", features::persisted_data),
];

pub fn spawn(app: AppHandle, mode: SelfTest, report_dir: PathBuf) {
    let watchdog_dir = report_dir.clone();
    std::thread::spawn(move || {
        std::thread::sleep(WATCHDOG);
        log_error!("self-test watchdog expired");
        let _ = std::fs::write(watchdog_dir.join("watchdog.txt"), "self-test timed out\n");
        std::process::exit(3);
    });
    std::thread::spawn(move || {
        let code = run(&app, mode, report_dir);
        log_info!("self-test finished with exit code {code}");
        app.exit(code);
    });
}

fn run(app: &AppHandle, mode: SelfTest, report_dir: PathBuf) -> i32 {
    if let Err(e) = std::fs::create_dir_all(&report_dir) {
        log_error!("cannot create report directory: {e}");
        return 1;
    }
    let mode_name = match mode {
        SelfTest::All => "all",
        SelfTest::PersistVerify => "persist-verify",
    };
    let mut report = Report {
        app_version: env!("CARGO_PKG_VERSION"),
        mode: mode_name.into(),
        environment: environment(app),
        cases: Vec::new(),
        completed: false,
    };
    report.write(&report_dir);

    if let Err(e) = server::start() {
        log_error!("{e}");
        let mut case = Case::new("test_server", "Local test server");
        case.status = Status::Fail;
        case.check("listen", false, e);
        report.cases.push(case);
        report.write(&report_dir);
        return 1;
    }

    let harness = Harness { app: app.clone() };
    let mut ctx = Ctx { report_dir: report_dir.clone(), runtime_version: None, a: None, b: None };
    let cases = match mode {
        SelfTest::All => ALL,
        SelfTest::PersistVerify => PERSIST_VERIFY,
    };

    // For debugging: `XIRO_SELFTEST_ONLY=find,zoom` runs just those cases.
    let only = std::env::var("XIRO_SELFTEST_ONLY").ok();
    let wanted = |name: &str| {
        only.as_deref().is_none_or(|list| name == "engine_ready" || list.split(',').any(|n| n.trim() == name))
    };

    for &(name, title, function) in cases.iter().filter(|case| wanted(case.0)) {
        log_info!("self-test: {title}");
        let mut case = Case::new(name, title);
        let start = Instant::now();
        let outcome = catch_unwind(AssertUnwindSafe(|| function(&harness, &mut case, &mut ctx)));
        case.millis = start.elapsed().as_millis();
        match outcome {
            Ok(Ok(())) => {}
            Ok(Err(Abort::Skip(reason))) => {
                case.status = Status::Skip;
                case.note(format!("skipped: {reason}"));
            }
            Ok(Err(Abort::Fail(message))) => case.check("case completed", false, message),
            Err(_) => case.check("case completed", false, "the test panicked"),
        }
        if case.checks.iter().any(|c| !c.ok) {
            case.status = Status::Fail;
        }
        for failed in case.checks.iter().filter(|c| !c.ok) {
            log_error!("self-test FAILED {name}: {}: {}", failed.what, failed.detail);
        }
        log_info!("self-test: {title}: {:?} ({} ms)", case.status, case.millis);
        report.cases.push(case);
        if let Some(version) = ctx.runtime_version.clone() {
            report.environment.insert("WebView2 runtime".into(), Value::String(version));
        }
        report.write(&report_dir);
    }

    report.completed = true;
    report.write(&report_dir);
    log_info!(
        "self-test summary: {} passed, {} failed, {} skipped",
        report.count(Status::Pass),
        report.count(Status::Fail),
        report.count(Status::Skip)
    );
    i32::from(report.count(Status::Fail) > 0)
}

/// Facts needed to interpret the results (most importantly: real Windows or Wine).
fn environment(app: &AppHandle) -> BTreeMap<String, Value> {
    let mut env = BTreeMap::new();
    env.insert("host".into(), json!(wine_version().map_or("Windows".to_string(), |v| format!("Wine {v} (not real Windows)"))));
    if let Some(build) = os_build() {
        env.insert("Windows build reported".into(), json!(build));
    }
    let mut info = SYSTEM_INFO::default();
    // SAFETY: plain out-parameters.
    unsafe { GetNativeSystemInfo(&mut info) };
    env.insert("logical processors".into(), json!(info.dwNumberOfProcessors));
    let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut memory) }.is_ok() {
        env.insert("physical memory (MB)".into(), json!(memory.ullTotalPhys / (1024 * 1024)));
    }
    env.insert("debug build".into(), json!(cfg!(debug_assertions)));
    if let Some(window) = app.get_window("w1") {
        env.insert("window scale factor".into(), json!(window.scale_factor().unwrap_or(1.0)));
    }
    env
}

fn wine_version() -> Option<String> {
    // SAFETY: `wine_get_version` has this signature in Wine's ntdll.
    unsafe {
        let ntdll = GetModuleHandleW(w!("ntdll.dll")).ok()?;
        let function = GetProcAddress(ntdll, s!("wine_get_version"))?;
        let function: unsafe extern "system" fn() -> *const std::ffi::c_char = std::mem::transmute(function);
        let version = function();
        (!version.is_null()).then(|| std::ffi::CStr::from_ptr(version).to_string_lossy().into_owned())
    }
}

fn os_build() -> Option<u32> {
    // SAFETY: RtlGetVersion fills an OSVERSIONINFOW and ignores manifests.
    unsafe {
        let ntdll = GetModuleHandleW(w!("ntdll.dll")).ok()?;
        let function = GetProcAddress(ntdll, s!("RtlGetVersion"))?;
        let function: unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32 = std::mem::transmute(function);
        let mut info = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
        (function(&mut info) == 0).then_some(info.dwBuildNumber)
    }
}
