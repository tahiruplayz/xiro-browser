//! Keeps the XIRO Search service alive alongside the browser.
//!
//! XIRO Search is an ordinary local process (`xiro-search serve`). The browser
//! starts it when the first window opens, watches it, restarts it after a crash
//! (a few times, then it stops trying), and shuts it down on exit so no stray
//! process is left behind. If something is already answering on the configured
//! port — an earlier XIRO, or the user's own `xiro-search` — it is simply used.
//!
//! The engine never starts a second copy on the same port and never talks to a
//! third-party search engine: when the service is down the address bar reports
//! that XIRO Search is unavailable and offers to try again.

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use crate::{log_error, log_info};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
/// Hides the console window of the service.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const HEALTH_TIMEOUT: Duration = Duration::from_millis(400);
/// A question put to the local index must never hold up a navigation.
const PROBE_TIMEOUT: Duration = Duration::from_millis(250);
const STARTUP_GRACE: Duration = Duration::from_secs(12);
const MAX_RESTARTS: usize = 3;
const RESTART_WINDOW: Duration = Duration::from_secs(60);
const DB_FILE: &str = "xiro-search-index.db";

/// The empty-index migration runs at most once per process.
static MIGRATED: AtomicBool = AtomicBool::new(false);

/// What the engine asks for on every tick.
pub struct SearchPlan {
    /// Base address the UI will use, e.g. `http://127.0.0.1:8720`.
    pub url: String,
    pub port: u16,
    /// `xiro-search.exe`, when it can be found.
    pub exe: Option<PathBuf>,
    /// Index database; created by the service when missing.
    pub db: PathBuf,
    pub autostart: bool,
}

#[derive(Default)]
pub struct SearchService {
    child: Option<Child>,
    restarts: Vec<Instant>,
    started_at: Option<Instant>,
    /// Set once a start has failed for good, so the log is not flooded.
    gave_up: bool,
    missing_logged: bool,
    /// When the next health probe is due, and how far apart probes are.
    next_probe: Option<Instant>,
    probe_gap: Duration,
    /// False until the service has answered once, so startup is watched closely.
    steady: bool,
}

/// Probes right after startup, then backs off: a healthy sidecar does not need a
/// loopback request every second, and each probe wakes both processes up.
const PROBE_START_MS: u64 = 1_000;
const PROBE_STEADY_MS: u64 = 15_000;
const PROBE_IDLE_MS: u64 = 30_000;

impl SearchService {
    /// True while the service still needs a fast tick: starting up, or a probe
    /// is due within the second.
    pub fn wants_fast_tick(&self, now: Instant) -> bool {
        match self.next_probe {
            Some(due) => due <= now + Duration::from_millis(1_100),
            None => false,
        }
    }

    /// Whether a health probe is allowed now. Read-only: the schedule is only
    /// pushed forward once a probe has actually run.
    fn probe_due(&self, now: Instant) -> bool {
        match self.next_probe {
            Some(due) => due <= now,
            None => true,
        }
    }

    /// Called from the engine tick.
    pub fn tick(&mut self, plan: Option<SearchPlan>) {
        let Some(plan) = plan else {
            self.stop();
            return;
        };
        if !plan.autostart || !is_local(&plan.url) {
            self.stop();
            return;
        }
        let now = Instant::now();
        let due = self.probe_due(now);

        // Reap a child that has ended.
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    self.child = None;
                    self.started_at = None;
                    self.steady = false;
                    crate::log_info!("XIRO Search stopped ({status}); will restart");
                }
                Ok(None) => {
                    // Still running. Nothing else to do between probes.
                    if !due {
                        return;
                    }
                    self.next_probe = Some(now + self.probe_gap);
                    if health(plan.port) {
                        self.steady = true;
                        self.probe_gap = Duration::from_millis(PROBE_STEADY_MS);
                        return;
                    }
                    // Not answering yet: keep watching every second until the
                    // startup grace runs out.
                    self.steady = false;
                    self.probe_gap = Duration::from_millis(PROBE_START_MS);
                    if let Some(started) = self.started_at {
                        if started.elapsed() < STARTUP_GRACE {
                            return;
                        }
                        log_error!("XIRO Search did not answer within {}s", STARTUP_GRACE.as_secs());
                        self.stop();
                    } else {
                        return;
                    }
                }
                Err(e) => {
                    log_error!("cannot read XIRO Search status: {e}");
                    self.child = None;
                }
            }
        }

        // Something healthy is already serving this port: use it, start nothing.
        // Checked less and less often once it has proved stable.
        if !due {
            return;
        }
        self.next_probe = Some(now + self.probe_gap);
        if health(plan.port) {
            self.gave_up = false;
            self.steady = true;
            self.probe_gap = Duration::from_millis(if self.child.is_some() { PROBE_STEADY_MS } else { PROBE_IDLE_MS });
            return;
        }

        if self.gave_up {
            return;
        }
        let now = Instant::now();
        self.restarts.retain(|at| now.saturating_duration_since(*at) < RESTART_WINDOW);
        if self.restarts.len() >= MAX_RESTARTS {
            self.gave_up = true;
            log_error!("XIRO Search keeps stopping; leaving it stopped until the browser restarts");
            return;
        }

        let Some(exe) = plan.exe else {
            if !self.missing_logged {
                self.missing_logged = true;
                log_error!("xiro-search.exe was not found next to XIRO; the search service cannot start");
            }
            return;
        };
        if !ensure_db(&exe, &plan.db) {
            return;
        }

        match spawn(&exe, &plan.db, plan.port) {
            Ok(child) => {
                crate::log_info!("XIRO Search started on port {}", plan.port);
                self.child = Some(child);
                self.started_at = Some(now);
                self.restarts.push(now);
                self.missing_logged = false;
                // Watch the startup closely, then back off.
                self.steady = false;
                self.probe_gap = Duration::from_millis(PROBE_START_MS);
                self.next_probe = Some(now);
            }
            Err(e) => {
                log_error!("cannot start XIRO Search: {e}");
                self.restarts.push(now);
            }
        }
    }

    /// Asks the service to stop and waits briefly for it.
    pub fn stop(&mut self) {
        self.steady = false;
        self.next_probe = None;
        let Some(mut child) = self.child.take() else { return };
        // `kill` ends the process; `wait` reaps it so no zombie or handle stays.
        let _ = child.kill();
        let _ = child.wait();
        self.started_at = None;
    }

    /// A child was started by the engine (used by the self-test diagnostics).
    pub fn is_running(&self) -> bool {
        self.child.is_some()
    }
}

impl Drop for SearchService {
    fn drop(&mut self) {
        self.stop();
    }
}

use xiro_core::searchsvc::is_local;

/// `GET /api/stats` with a hard timeout; true on any 2xx answer.
pub fn health(port: u16) -> bool {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, HEALTH_TIMEOUT) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(HEALTH_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HEALTH_TIMEOUT));
    let request = b"GET /api/stats HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
    if stream.write_all(request).is_err() {
        return false;
    }
    let mut buffer = [0u8; 64];
    match stream.read(&mut buffer) {
        Ok(count) if count >= 12 => {
            let head = String::from_utf8_lossy(&buffer[..count]);
            head.starts_with("HTTP/1.") && head.contains("200")
        }
        _ => false,
    }
}

/// How many pages the local index says it has for `query`.
///
/// `None` means the question could not be put — no service, a timeout, an answer
/// nobody can read — and the caller must behave as it did before. `Some(0)` is a
/// real answer: the index has nothing, so the search would be an empty page.
pub fn match_count(base: &str, query: &str) -> Option<u64> {
    let (host, port) = split_local(base)?;
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, PROBE_TIMEOUT).ok()?;
    let _ = stream.set_read_timeout(Some(PROBE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(PROBE_TIMEOUT));
    let path = format!("/api/search?q={}&per_page=1", encode_component(query));
    let request = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut body = Vec::new();
    // The JSON is small (`per_page=1`); read until the socket closes or the
    // timeout runs out, whichever comes first.
    let mut buffer = [0u8; 4096];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                body.extend_from_slice(&buffer[..count]);
                if body.len() > 256 * 1024 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&body);
    if !(text.starts_with("HTTP/1.1 200") || text.starts_with("HTTP/1.0 200")) {
        return None;
    }
    total_of(&text)
}

/// The `"total"` field of a search response, without pulling in a JSON parser.
fn total_of(text: &str) -> Option<u64> {
    let start = text.find("\"total\"")?;
    let rest = &text[start + 7..];
    let colon = rest.find(':')?;
    let digits: String = rest[colon + 1..]
        .trim_start()
        .chars()
        .take_while(|c: &char| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// `http://127.0.0.1:8720` → (`127.0.0.1`, 8720). Anything else is refused.
fn split_local(base: &str) -> Option<(&'static str, u16)> {
    let rest = base.trim().trim_end_matches('/');
    let rest = rest.strip_prefix("http://")?;
    let (host, port) = rest.split_once(':')?;
    let port: u16 = port.split('/').next()?.parse().ok()?;
    match host {
        "127.0.0.1" | "localhost" => Some(("127.0.0.1", port)),
        _ => None,
    }
}

/// Percent-encodes a query the way a browser would (spaces become `%20`).
fn encode_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The database is kept in the writable data folder; a copy shipped next to the
/// executable is moved there the first time so an installed XIRO can write to it.
fn ensure_db(exe: &Path, db: &Path) -> bool {
    let bundled = exe.parent().map(|dir| dir.join(DB_FILE)).filter(|path| path.is_file());

    if db.exists() {
        // An install that was first started by a build which shipped an empty index
        // keeps that empty file for good, so every query answers "no results" even
        // though the installer now carries pages. Replace it — but only when it holds
        // nothing, so a user's own crawl is never overwritten.
        if let Some(bundled) = bundled {
            if !MIGRATED.swap(true, Ordering::Relaxed) {
                let current = document_count(exe, db);
                if current == Some(0) && document_count(exe, &bundled).is_some_and(|pages| pages > 0) {
                    match std::fs::copy(&bundled, db) {
                        Ok(bytes) => log_info!("replaced the empty index with the bundled one ({bytes} bytes)"),
                        Err(e) => log_error!("cannot replace the empty index: {e}"),
                    }
                }
            }
        }
        return true;
    }

    if let Some(dir) = db.parent() {
        if let Err(e) = std::fs::create_dir_all(dir) {
            log_error!("cannot create {}: {e}", dir.display());
            return false;
        }
    }
    if let Some(bundled) = bundled {
        match std::fs::copy(&bundled, db) {
            Ok(bytes) => {
                log_info!("copied the bundled index ({bytes} bytes) to {}", db.display());
                return true;
            }
            Err(e) => log_error!("cannot copy the bundled index: {e}"),
        }
    }
    // No bundled index: the service starts with an empty one and can be crawled.
    true
}

/// How many pages an index holds, or `None` when it cannot be read.
fn document_count(exe: &Path, db: &Path) -> Option<u64> {
    let mut command = Command::new(exe);
    command.arg("stats").arg("--db").arg(db);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let output = command.output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines().find_map(|line| {
        line.trim()
            .strip_prefix("documents")
            .and_then(|rest| rest.trim().parse().ok())
    })
}

fn spawn(exe: &Path, db: &Path, port: u16) -> std::io::Result<Child> {
    let mut command = Command::new(exe);
    command
        .arg("serve")
        .arg("--db")
        .arg(db)
        .arg("--port")
        .arg(port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command.spawn()
}

/// `xiro-search.exe` next to the browser, in `resources/`, or beside the installed
/// executable — the three places an installer can put it.
pub fn find_exe() -> Option<PathBuf> {
    let current = std::env::current_exe().ok()?;
    let dir = current.parent()?;
    let candidates = [
        dir.join("xiro-search.exe"),
        dir.join("resources").join("xiro-search.exe"),
        dir.join("bin").join("xiro-search.exe"),
    ];
    candidates.into_iter().find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_port_is_not_healthy() {
        // Port 1 is never served; the check must answer false, not hang.
        let started = Instant::now();
        assert!(!health(1));
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
