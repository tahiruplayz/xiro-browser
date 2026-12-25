//! CPU, memory, process memory, uptime and battery for the New Tab widgets.
//!
//! Every call goes through the `windows` crate bindings the rest of the engine
//! already uses, so a signature change is caught by the compiler instead of
//! failing at runtime. Nothing is invented: when Windows does not answer, the
//! field stays `None` and the widget says so.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use windows::Win32::{
    Foundation::FILETIME,
    System::{
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
        SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::{GetCurrentProcess, GetProcessTimes, GetSystemTimes},
    },
};
use xiro_core::sysinfo::SystemStats;

/// The previous CPU sample, so a percentage can be computed between reads.
static LAST_CPU: Mutex<Option<(u64, u64, Instant)>> = Mutex::new(None);

/// Sampled at most this often; the widget polls every two seconds.
const MIN_SAMPLE_GAP: Duration = Duration::from_millis(500);

fn ticks(time: FILETIME) -> u64 {
    ((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64
}

fn cpu_percent() -> Option<f32> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: three distinct out-parameters of the documented layout.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    // Kernel time includes idle time, so busy = (kernel - idle) + user.
    let idle = ticks(idle);
    let total = ticks(kernel).saturating_add(ticks(user));
    let busy = total.saturating_sub(idle);
    let now = Instant::now();

    let mut slot = LAST_CPU.lock().ok()?;
    let previous = *slot;
    *slot = Some((busy, total, now));
    let (busy_then, total_then, at) = previous?;
    if now.saturating_duration_since(at) < MIN_SAMPLE_GAP {
        return None;
    }
    SystemStats::cpu_from_deltas(busy, total, busy_then, total_then)
}

fn memory() -> Option<(u64, u64)> {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `dwLength` describes `status` exactly.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    if status.ullTotalPhys == 0 {
        return None;
    }
    Some((status.ullTotalPhys - status.ullAvailPhys, status.ullTotalPhys))
}

fn process_memory() -> Option<u64> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: the structure is larger than the base one and `cb` says so.
    unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::from_mut(&mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            size,
        )
    }
    .ok()?;
    if counters.PrivateUsage > 0 {
        Some(counters.PrivateUsage as u64)
    } else if counters.PagefileUsage > 0 {
        Some(counters.PagefileUsage as u64)
    } else {
        None
    }
}

fn battery() -> Option<(Option<u8>, bool)> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: a single out-parameter of the documented layout.
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    // 128 in the flags means there is no battery at all; 255 means "unknown".
    let percent = if status.BatteryLifePercent == 255 {
        None
    } else {
        Some(status.BatteryLifePercent)
    };
    if percent.is_none() && status.BatteryFlag & 0x80 != 0 {
        return None;
    }
    Some((percent, status.ACLineStatus == 1))
}

/// CPU time this process has used (user plus kernel) in seconds. Two reads a
/// known interval apart give the browser's own CPU share, which unlike the
/// machine-wide number is not disturbed by whatever else the test machine runs.
pub fn process_cpu_seconds() -> Option<f64> {
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: four distinct out-parameters of the documented layout.
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut creation, &mut exit, &mut kernel, &mut user) }.ok()?;
    // FILETIME counts 100 ns ticks; kernel time includes the drivers' share only.
    let ticks = ticks(kernel).saturating_add(ticks(user));
    Some(ticks as f64 / 10_000_000.0)
}

/// True when the machine is running on its battery rather than mains power.
pub fn on_battery() -> bool {
    match battery() {
        Some((_, charging)) => !charging,
        None => false,
    }
}

/// True when the machine is short of memory: under 512 MB free, or under a tenth
/// of physical RAM. Used by the memory saver to give memory back early instead of
/// waiting for a tab's ordinary time limit.
pub fn low_memory() -> bool {
    match memory() {
        Some((used, total)) if total > 0 => {
            let free = total.saturating_sub(used);
            free < 512 * 1024 * 1024 || free * 10 < total
        }
        _ => false,
    }
}

/// Reads the platform counters. Called from the UI thread only when a widget asks.
pub fn read() -> SystemStats {
    // SAFETY: no arguments and no failure path.
    let uptime = unsafe { GetTickCount64() } / 1000;
    let (memory_used, memory_total) = memory().unwrap_or((0, 0));
    let battery = battery();
    SystemStats {
        cpu_percent: cpu_percent(),
        memory_used,
        memory_total,
        process_memory: process_memory(),
        uptime,
        battery_percent: battery.and_then(|(percent, _)| percent),
        battery_charging: battery.map(|(_, charging)| charging),
    }
}
