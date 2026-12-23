//! Process and memory measurements used by the self-test.

use std::{cell::RefCell, rc::Rc};

use serde::Serialize;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
// The glob above exports its own one-parameter `Result`; keep the standard one.
use std::result::Result;
use windows::{
    core::{Interface, PWSTR},
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{
                GetCurrentProcess, GetExitCodeProcess, GetGuiResources, GetProcessHandleCount, OpenProcess,
                TerminateProcess, GR_GDIOBJECTS, GR_USEROBJECTS, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_TERMINATE, PROCESS_VM_READ,
            },
        },
    },
};

const STILL_ACTIVE: u32 = 259;

#[derive(Debug, Clone, Serialize)]
pub struct WebViewProcess {
    pub pid: u32,
    pub kind: &'static str,
    /// Document URLs of the frames hosted by a renderer process.
    pub frames: Vec<String>,
}

fn kind_name(kind: COREWEBVIEW2_PROCESS_KIND) -> &'static str {
    match kind {
        COREWEBVIEW2_PROCESS_KIND_BROWSER => "browser",
        COREWEBVIEW2_PROCESS_KIND_RENDERER => "renderer",
        COREWEBVIEW2_PROCESS_KIND_UTILITY => "utility",
        COREWEBVIEW2_PROCESS_KIND_SANDBOX_HELPER => "sandbox-helper",
        COREWEBVIEW2_PROCESS_KIND_GPU => "gpu",
        _ => "other",
    }
}

fn process_entry(info: &ICoreWebView2ProcessInfo) -> windows::core::Result<WebViewProcess> {
    let mut pid = 0i32;
    let mut kind = COREWEBVIEW2_PROCESS_KIND::default();
    // SAFETY: UI thread.
    unsafe {
        info.ProcessId(&mut pid)?;
        info.Kind(&mut kind)?;
    }
    Ok(WebViewProcess { pid: pid as u32, kind: kind_name(kind), frames: Vec::new() })
}

fn frame_urls(info: &ICoreWebView2ProcessExtendedInfo) -> windows::core::Result<Vec<String>> {
    let mut urls = Vec::new();
    // SAFETY: UI thread; iterating a COM collection.
    unsafe {
        // The iterator does not keep its collection alive: the collection must
        // outlive the loop, or `GetCurrent` reads freed memory.
        let frames = info.AssociatedFrameInfos()?;
        let iterator = frames.GetIterator()?;
        let mut has = Default::default();
        iterator.HasCurrent(&mut has)?;
        while has.as_bool() {
            let mut source = PWSTR::null();
            iterator.GetCurrent()?.Source(&mut source)?;
            urls.push(take_pwstr(source));
            iterator.MoveNext(&mut has)?;
        }
    }
    Ok(urls)
}

/// Lists the processes of the environment's browser, with the frames each
/// renderer hosts when the runtime supports it.
pub fn list(env: &ICoreWebView2Environment, done: impl FnOnce(Result<Vec<WebViewProcess>, String>) + 'static) {
    let Ok(env13) = env.cast::<ICoreWebView2Environment13>() else {
        done(basic_list(env).map_err(|e| e.to_string()));
        return;
    };
    let done = Rc::new(RefCell::new(Some(done)));
    let done_in_handler = done.clone();
    let handler = GetProcessExtendedInfosCompletedHandler::create(Box::new(
        move |result: windows::core::Result<()>, infos: Option<ICoreWebView2ProcessExtendedInfoCollection>| {
            let collect = || -> windows::core::Result<Vec<WebViewProcess>> {
                result?;
                let Some(infos) = infos else { return Ok(Vec::new()) };
                let mut count = 0u32;
                // SAFETY: UI thread.
                unsafe { infos.Count(&mut count)? };
                let mut processes = Vec::new();
                for i in 0..count {
                    let extended = unsafe { infos.GetValueAtIndex(i)? };
                    let info = unsafe { extended.ProcessInfo()? };
                    let mut process = process_entry(&info)?;
                    process.frames = frame_urls(&extended).unwrap_or_default();
                    processes.push(process);
                }
                Ok(processes)
            };
            if let Some(done) = done_in_handler.borrow_mut().take() {
                done(collect().map_err(|e| e.to_string()));
            }
            Ok(())
        },
    ));
    // SAFETY: UI thread.
    if let Err(e) = unsafe { env13.GetProcessExtendedInfos(&handler) } {
        if let Some(done) = done.borrow_mut().take() {
            done(Err(e.to_string()));
        }
    }
}

fn basic_list(env: &ICoreWebView2Environment) -> windows::core::Result<Vec<WebViewProcess>> {
    let env8: ICoreWebView2Environment8 = env.cast()?;
    let mut processes = Vec::new();
    // SAFETY: UI thread.
    unsafe {
        let infos = env8.GetProcessInfos()?;
        let mut count = 0u32;
        infos.Count(&mut count)?;
        for i in 0..count {
            processes.push(process_entry(&infos.GetValueAtIndex(i)?)?);
        }
    }
    Ok(processes)
}

fn private_bytes_of(handle: HANDLE) -> u64 {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: the structure is larger than the base one and `cb` says so.
    let ok = unsafe {
        GetProcessMemoryInfo(
            handle,
            std::ptr::from_mut(&mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            size,
        )
    };
    match ok {
        Ok(()) if counters.PrivateUsage > 0 => counters.PrivateUsage as u64,
        Ok(()) => counters.PagefileUsage as u64,
        Err(_) => 0,
    }
}

/// Private memory of another process, or 0 if it cannot be read.
pub fn private_bytes(pid: u32) -> u64 {
    // SAFETY: the handle is closed before returning.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, false, pid) else {
            return 0;
        };
        let bytes = private_bytes_of(handle);
        let _ = CloseHandle(handle);
        bytes
    }
}

pub fn is_running(pid: u32) -> bool {
    // SAFETY: the handle is closed before returning.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut code = 0u32;
        let running = GetExitCodeProcess(handle, &mut code).is_ok() && code == STILL_ACTIVE;
        let _ = CloseHandle(handle);
        running
    }
}

/// Kills a process; used to simulate a browser process crash.
pub fn terminate(pid: u32) -> Result<(), String> {
    // SAFETY: the handle is closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, false, pid).map_err(|e| e.to_string())?;
        let result = TerminateProcess(handle, 1).map_err(|e| e.to_string());
        let _ = CloseHandle(handle);
        result
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostStats {
    pub private_bytes: u64,
    pub handles: u32,
    pub gdi_objects: u32,
    pub user_objects: u32,
}

/// Resource usage of the XIRO host process itself.
pub fn host_stats() -> HostStats {
    // SAFETY: pseudo handle of the current process needs no closing.
    unsafe {
        let me = GetCurrentProcess();
        let mut handles = 0u32;
        let _ = GetProcessHandleCount(me, &mut handles);
        HostStats {
            private_bytes: private_bytes_of(me),
            handles,
            gdi_objects: GetGuiResources(me, GR_GDIOBJECTS),
            user_objects: GetGuiResources(me, GR_USEROBJECTS),
        }
    }
}
