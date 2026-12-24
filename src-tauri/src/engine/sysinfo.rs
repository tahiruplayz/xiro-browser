//! CPU, memory, process memory, uptime and battery for the New Tab widgets.
//!
//! The Win32 calls are declared by hand instead of going through the `windows`
//! crate: they are stable C ABI entry points in kernel32, and keeping them here
//! means the numbers on the New Tab page never depend on where a bindings crate
//! happens to put a free function. Nothing here can fail the build of an
//! unrelated feature, and every value is reported as `None` when Windows does
//! not answer instead of being invented.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use xiro_core::sysinfo::SystemStats;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FileTime {
    low: u32,
    high: u32,
}

impl FileTime {
    fn ticks(self) -> u64 {
        ((self.high as u64) << 32) | self.low as u64
    }
}

#[repr(C)]
#[derive(Default)]
struct MemoryStatusEx {
    length: u32,
    memory_load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page_file: u64,
    avail_page_file: u64,
    total_virtual: u64,
    avail_virtual: u64,
    avail_extended_virtual: u64,
}

#[repr(C)]
#[derive(Default)]
struct ProcessMemoryCounters {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_usage: usize,
}

#[repr(C)]
#[derive(Default)]
struct PowerStatus {
    ac_line_status: u8,
    battery_flag: u8,
    battery_life_percent: u8,
    system_status_flag: u8,
    reserved1: u8,
    battery_life_time: u32,
    battery_full_life_time: u32,
    reserved2: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
    fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    fn GetTickCount64() -> u64;
    fn GetSystemPowerStatus(status: *mut PowerStatus) -> i32;
    fn GetCurrentProcess() -> isize;
    fn K32GetProcessMemoryInfo(
        process: isize,
        counters: *mut ProcessMemoryCounters,
        size: u32,
    ) -> i32;
}

/// The previous CPU sample, so a percentage can be computed between reads.
static LAST_CPU: Mutex<Option<(u64, u64, Instant)>> = Mutex::new(None);

/// Sampled at most this often; the widget polls every two seconds.
const MIN_SAMPLE_GAP: Duration = Duration::from_millis(500);

fn cpu_percent() -> Option<f32> {
    let mut idle = FileTime::default();
    let mut kernel = FileTime::default();
    let mut user = FileTime::default();
    // SAFETY: three distinct out-parameters of the documented layout.
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    // Kernel time includes idle time.
    let idle = idle.ticks();
    let total = kernel.ticks().saturating_add(user.ticks());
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
    let mut status = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32,
        ..Default::default()
    };
    // SAFETY: `length` describes `status` exactly.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return None;
    }
    if status.total_phys == 0 {
        return None;
    }
    Some((status.total_phys - status.avail_phys, status.total_phys))
}

fn process_memory() -> Option<u64> {
    let mut counters = ProcessMemoryCounters {
        cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
        ..Default::default()
    };
    // SAFETY: `cb` describes `counters` exactly and the pseudo-handle is valid.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    if ok == 0 {
        return None;
    }
    if counters.private_usage > 0 {
        Some(counters.private_usage as u64)
    } else if counters.pagefile_usage > 0 {
        Some(counters.pagefile_usage as u64)
    } else {
        None
    }
}

/// Reads the platform counters. Called from the UI thread only when a widget asks.
pub fn read() -> SystemStats {
    let uptime = {
        // SAFETY: no arguments, no failure.
        let millis = unsafe { GetTickCount64() };
        millis / 1000
    };
    let (memory_used, memory_total) = memory().unwrap_or((0, 0));
    SystemStats {
        cpu_percent: cpu_percent(),
        memory_used,
        memory_total,
        process_memory: process_memory(),
        uptime,
        battery_percent: battery().map(|(percent, _)| percent),
        battery_charging: battery().map(|(_, charging)| charging),
    }
}

fn battery() -> Option<(Option<u8>, bool)> {
    let mut status = PowerStatus::default();
    // SAFETY: a single out-parameter of the documented layout.
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return None;
    }
    // 255 means "unknown", and no battery at all reports 128 in the flags.
    let percent = if status.battery_life_percent == 255 {
        None
    } else {
        Some(status.battery_life_percent)
    };
    if percent.is_none() && status.battery_flag & 0x80 != 0 {
        return None;
    }
    Some((percent, status.ac_line_status == 1))
}
