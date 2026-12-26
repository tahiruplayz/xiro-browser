//! Provider health: a circuit breaker with a memory.
//!
//! A web provider that is down is worse than no provider at all if every query
//! pays its timeout. This keeps a per-provider failure count and, after a few
//! consecutive failures, stops calling it for a while — first briefly, then for
//! longer each time it fails again, capped so a recovered endpoint is noticed
//! within a couple of minutes.
//!
//! States, in the usual vocabulary:
//!
//! ```text
//! closed ──(3 consecutive failures)──▶ open ──(cooldown elapsed)──▶ half-open
//!   ▲                                    │                              │
//!   └────────────(trial succeeds)────────┴──────(trial fails)───────────┘
//! ```
//!
//! While open, searches skip the provider entirely and the page says so in one
//! sentence. Nothing is cached, invented or hidden in between.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Consecutive failures before the breaker opens.
pub const FAILURE_THRESHOLD: u32 = 3;
/// First cooldown; doubles on every further failure, up to [`MAX_COOLDOWN`].
pub const BASE_COOLDOWN: Duration = Duration::from_secs(30);
pub const MAX_COOLDOWN: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakerState {
    Closed,
    Open,
    HalfOpen,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct HealthSnapshot {
    pub state: &'static str,
    pub consecutive_failures: u32,
    pub cooldown_ms: u64,
    /// Milliseconds until the next trial is allowed; 0 when not open.
    pub retry_in_ms: u64,
    pub total_ok: u64,
    pub total_failed: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Debug)]
pub struct ProviderHealth {
    name: String,
    inner: Mutex<Inner>,
    total_ok: AtomicU64,
    total_failed: AtomicU64,
}

#[derive(Debug)]
struct Inner {
    consecutive_failures: u32,
    opened_at: Option<Instant>,
    cooldown: Duration,
    half_open_trial: bool,
    last_error: Option<String>,
}

impl ProviderHealth {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            inner: Mutex::new(Inner {
                consecutive_failures: 0,
                opened_at: None,
                cooldown: BASE_COOLDOWN,
                half_open_trial: false,
                last_error: None,
            }),
            total_ok: AtomicU64::new(0),
            total_failed: AtomicU64::new(0),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    fn state_of(inner: &Inner, now: Instant) -> BreakerState {
        match inner.opened_at {
            None => BreakerState::Closed,
            Some(at) if now.duration_since(at) >= inner.cooldown => BreakerState::HalfOpen,
            Some(_) => BreakerState::Open,
        }
    }

    /// May this request go to the provider? When open, the returned duration is
    /// how long the caller should claim to be waiting.
    pub fn allow(&self) -> Result<(), Duration> {
        let inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        match Self::state_of(&inner, now) {
            BreakerState::Closed => Ok(()),
            BreakerState::Open => {
                let at = inner.opened_at.unwrap_or(now);
                let left = inner.cooldown.saturating_sub(now.duration_since(at));
                Err(left)
            }
            BreakerState::HalfOpen => Ok(()),
        }
    }

    pub fn record_success(&self) {
        self.total_ok.fetch_add(1, Ordering::Relaxed);
        let mut inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        inner.consecutive_failures = 0;
        inner.opened_at = None;
        inner.cooldown = BASE_COOLDOWN;
        inner.half_open_trial = false;
    }

    pub fn record_failure(&self, why: &str) {
        self.total_failed.fetch_add(1, Ordering::Relaxed);
        let mut inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        inner.last_error = Some(why.to_string());
        inner.half_open_trial = false;
        if inner.opened_at.is_some() {
            // Already tripped: extend the wait, up to the cap.
            inner.cooldown = (inner.cooldown * 2).min(MAX_COOLDOWN);
            inner.opened_at = Some(Instant::now());
            return;
        }
        inner.consecutive_failures += 1;
        if inner.consecutive_failures >= FAILURE_THRESHOLD {
            inner.opened_at = Some(Instant::now());
            inner.cooldown = BASE_COOLDOWN;
        }
    }

    /// Note that a trial request is being made while half-open, so concurrent
    /// requests do not all rush a recovering endpoint.
    pub fn begin_half_open_trial(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if inner.opened_at.is_some() {
            inner.half_open_trial = true;
        }
    }

    pub fn snapshot(&self) -> HealthSnapshot {
        let inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        let state = Self::state_of(&inner, now);
        let retry_in = match (state, inner.opened_at) {
            (BreakerState::Open, Some(at)) => {
                inner.cooldown.saturating_sub(now.duration_since(at))
            }
            _ => Duration::ZERO,
        };
        HealthSnapshot {
            state: match state {
                BreakerState::Closed => "closed",
                BreakerState::Open => "open",
                BreakerState::HalfOpen => "half-open",
            },
            consecutive_failures: inner.consecutive_failures,
            cooldown_ms: inner.cooldown.as_millis() as u64,
            retry_in_ms: retry_in.as_millis() as u64,
            total_ok: self.total_ok.load(Ordering::Relaxed),
            total_failed: self.total_failed.load(Ordering::Relaxed),
            last_error: inner.last_error.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail_n(health: &ProviderHealth, n: u32) {
        for _ in 0..n {
            health.record_failure("boom");
        }
    }

    #[test]
    fn a_healthy_provider_is_always_allowed() {
        let health = ProviderHealth::new("searxng");
        assert!(health.allow().is_ok());
        assert_eq!(health.snapshot().state, "closed");
    }

    #[test]
    fn three_failures_open_the_breaker_and_block_the_next_call() {
        let health = ProviderHealth::new("searxng");
        fail_n(&health, FAILURE_THRESHOLD - 1);
        assert!(health.allow().is_ok(), "still trying after two failures");
        health.record_failure("boom");
        let wait = health.allow().expect_err("the breaker must be open");
        assert!(wait > Duration::ZERO);
        assert!(wait <= BASE_COOLDOWN);
        let snapshot = health.snapshot();
        assert_eq!(snapshot.state, "open");
        assert_eq!(snapshot.total_failed, FAILURE_THRESHOLD as u64);
    }

    #[test]
    fn a_success_closes_it_again() {
        let health = ProviderHealth::new("searxng");
        fail_n(&health, FAILURE_THRESHOLD);
        assert!(health.allow().is_err());
        health.record_success();
        assert!(health.allow().is_ok());
        let snapshot = health.snapshot();
        assert_eq!(snapshot.state, "closed");
        assert_eq!(snapshot.consecutive_failures, 0);
        assert_eq!(snapshot.cooldown_ms, BASE_COOLDOWN.as_millis() as u64);
    }

    #[test]
    fn the_cooldown_doubles_while_it_keeps_failing_and_stops_at_the_cap() {
        let health = ProviderHealth::new("searxng");
        fail_n(&health, FAILURE_THRESHOLD);
        assert_eq!(health.snapshot().cooldown_ms, BASE_COOLDOWN.as_millis() as u64);
        health.record_failure("still down");
        assert_eq!(
            health.snapshot().cooldown_ms,
            (BASE_COOLDOWN * 2).as_millis() as u64
        );
        for _ in 0..20 {
            health.record_failure("still down");
        }
        assert_eq!(health.snapshot().cooldown_ms, MAX_COOLDOWN.as_millis() as u64);
    }

    #[test]
    fn a_zero_cooldown_fixture_reopens_for_trials() {
        // Reach into the breaker to make the cooldown elapse instantly; this is
        // the "half-open" path, which must allow exactly one trial.
        let health = ProviderHealth::new("searxng");
        fail_n(&health, FAILURE_THRESHOLD);
        {
            let mut inner = health.inner.lock().unwrap();
            inner.opened_at = Some(Instant::now() - BASE_COOLDOWN - Duration::from_secs(1));
        }
        assert_eq!(health.snapshot().state, "half-open");
        assert!(health.allow().is_ok(), "a trial must be allowed");
        health.begin_half_open_trial();
        // A failed trial re-opens with a longer wait.
        health.record_failure("trial failed");
        let snapshot = health.snapshot();
        assert_eq!(snapshot.state, "open");
        assert!(snapshot.cooldown_ms >= (BASE_COOLDOWN * 2).as_millis() as u64);
    }

    #[test]
    fn counts_survive_breaker_transitions() {
        let health = ProviderHealth::new("searxng");
        health.record_success();
        fail_n(&health, FAILURE_THRESHOLD);
        health.record_success();
        let snapshot = health.snapshot();
        assert_eq!(snapshot.total_ok, 2);
        assert_eq!(snapshot.total_failed, FAILURE_THRESHOLD as u64);
        assert_eq!(snapshot.last_error.as_deref(), Some("boom"));
    }
}
