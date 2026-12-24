//! Platform-neutral shape of the system readings shown by New Tab widgets.
//!
//! The numbers themselves come from the operating system in
//! `src-tauri/src/engine/sysinfo.rs`; this module owns the wire shape and the
//! arithmetic that turns cumulative CPU counters into a percentage, so both can
//! be tested without Windows.

use serde::{Deserialize, Serialize};

/// A single reading. Every field is optional-friendly: a platform that does not
/// report something leaves it empty rather than inventing a number.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SystemStats {
    /// Busy share of all processors, 0–100, over the interval since the last read.
    pub cpu_percent: Option<f32>,
    pub memory_used: u64,
    pub memory_total: u64,
    /// Private memory of the browser process, when the platform reports it.
    pub process_memory: Option<u64>,
    /// Seconds since the system started.
    pub uptime: u64,
    pub battery_percent: Option<u8>,
    pub battery_charging: Option<bool>,
}

impl SystemStats {
    /// Busy percentage from two cumulative samples of the CPU counters.
    ///
    /// `busy` counts non-idle time and `total` counts all time (idle included),
    /// both in the same units. Counters that go backwards (a reset) or repeated
    /// samples produce `None` instead of a misleading number.
    pub fn cpu_from_deltas(
        busy_now: u64,
        total_now: u64,
        busy_then: u64,
        total_then: u64,
    ) -> Option<f32> {
        if total_now <= total_then || busy_now < busy_then {
            return None;
        }
        let busy = (busy_now - busy_then) as f64;
        let total = (total_now - total_then) as f64;
        if total <= 0.0 {
            return None;
        }
        Some((busy / total * 100.0).clamp(0.0, 100.0) as f32)
    }

    /// True when nothing useful could be read at all.
    pub fn is_empty(&self) -> bool {
        self.cpu_percent.is_none() && self.memory_total == 0 && self.process_memory.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_percentage_is_busy_over_total() {
        // 30 busy of 120 total ticks in the interval.
        let percent = SystemStats::cpu_from_deltas(130, 320, 100, 200).unwrap();
        assert!((percent - 25.0).abs() < 0.01, "{percent}");
    }

    #[test]
    fn cpu_percentage_refuses_nonsense() {
        assert_eq!(
            SystemStats::cpu_from_deltas(10, 100, 20, 100),
            None,
            "busy went backwards"
        );
        assert_eq!(
            SystemStats::cpu_from_deltas(10, 100, 5, 100),
            None,
            "no time passed"
        );
        assert_eq!(
            SystemStats::cpu_from_deltas(10, 90, 5, 100),
            None,
            "total went backwards"
        );
    }

    #[test]
    fn cpu_percentage_is_clamped() {
        assert_eq!(SystemStats::cpu_from_deltas(50, 150, 0, 100), Some(100.0));
    }

    #[test]
    fn empty_reading_is_recognised() {
        assert!(SystemStats::default().is_empty());
        let stats = SystemStats {
            memory_total: 8 << 30,
            ..Default::default()
        };
        assert!(!stats.is_empty());
    }

    #[test]
    fn wire_format_is_camel_case() {
        let stats = SystemStats {
            cpu_percent: Some(12.5),
            memory_total: 1,
            uptime: 3,
            ..Default::default()
        };
        let text = serde_json::to_string(&stats).unwrap();
        assert!(text.contains("\"cpuPercent\":12.5"), "{text}");
        assert!(text.contains("\"memoryTotal\":1"), "{text}");
    }
}
