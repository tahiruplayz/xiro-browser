//! Self-test results, written after every case so a hang or crash still leaves
//! evidence behind.

use std::{collections::BTreeMap, path::Path};

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pass,
    Fail,
    Skip,
}

#[derive(Debug, Serialize)]
pub struct Check {
    pub what: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Serialize)]
pub struct Case {
    pub name: &'static str,
    pub title: &'static str,
    pub status: Status,
    pub millis: u128,
    pub checks: Vec<Check>,
    pub notes: Vec<String>,
    pub measurements: BTreeMap<String, Value>,
}

impl Case {
    pub fn new(name: &'static str, title: &'static str) -> Self {
        Case {
            name,
            title,
            status: Status::Pass,
            millis: 0,
            checks: Vec::new(),
            notes: Vec::new(),
            measurements: BTreeMap::new(),
        }
    }

    pub fn check(&mut self, what: impl Into<String>, ok: bool, detail: impl std::fmt::Display) {
        self.checks.push(Check { what: what.into(), ok, detail: detail.to_string() });
    }

    pub fn equals<T: PartialEq + std::fmt::Debug>(&mut self, what: impl Into<String>, actual: T, expected: T) {
        let ok = actual == expected;
        let detail = if ok { format!("{actual:?}") } else { format!("got {actual:?}, expected {expected:?}") };
        self.check(what, ok, detail);
    }

    pub fn note(&mut self, note: impl Into<String>) {
        self.notes.push(note.into());
    }

    pub fn measure(&mut self, key: &str, value: impl Serialize) {
        self.measurements.insert(key.into(), serde_json::to_value(value).unwrap_or(Value::Null));
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub app_version: &'static str,
    pub mode: String,
    pub environment: BTreeMap<String, Value>,
    pub cases: Vec<Case>,
    pub completed: bool,
}

impl Report {
    pub fn count(&self, status: Status) -> usize {
        self.cases.iter().filter(|c| c.status == status).count()
    }

    pub fn write(&self, dir: &Path) {
        let json = serde_json::to_string_pretty(self).unwrap_or_default();
        let prefix = if self.mode == "all" { "report".to_string() } else { format!("report-{}", self.mode) };
        if let Err(e) = std::fs::write(dir.join(format!("{prefix}.json")), json) {
            crate::log_error!("cannot write report: {e}");
        }
        if let Err(e) = std::fs::write(dir.join(format!("{prefix}.md")), self.markdown()) {
            crate::log_error!("cannot write report: {e}");
        }
    }

    fn markdown(&self) -> String {
        let mut out = format!(
            "# XIRO self-test ({})\n\nPassed {} · Failed {} · Skipped {}{}\n\n## Environment\n\n",
            self.mode,
            self.count(Status::Pass),
            self.count(Status::Fail),
            self.count(Status::Skip),
            if self.completed { "" } else { " · **run did not complete**" },
        );
        for (k, v) in &self.environment {
            out.push_str(&format!("- {k}: {}\n", plain(v)));
        }
        out.push_str("\n## Results\n\n| Case | Result | Time |\n|---|---|---|\n");
        for c in &self.cases {
            out.push_str(&format!("| {} | {} | {:.1} s |\n", c.title, label(c.status), c.millis as f64 / 1000.0));
        }
        for c in &self.cases {
            out.push_str(&format!("\n## {} — {}\n\n", c.title, label(c.status)));
            for check in &c.checks {
                let mark = if check.ok { "✅" } else { "❌" };
                out.push_str(&format!("- {mark} {}: {}\n", check.what, check.detail.replace('\n', " ")));
            }
            for note in &c.notes {
                out.push_str(&format!("- ℹ️ {note}\n"));
            }
            if !c.measurements.is_empty() {
                out.push_str("\n```json\n");
                out.push_str(&serde_json::to_string_pretty(&c.measurements).unwrap_or_default());
                out.push_str("\n```\n");
            }
        }
        out
    }
}

fn label(status: Status) -> &'static str {
    match status {
        Status::Pass => "PASS",
        Status::Fail => "FAIL",
        Status::Skip => "SKIP",
    }
}

fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}
