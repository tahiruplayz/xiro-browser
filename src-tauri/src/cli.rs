//! Command line:
//!
//! ```text
//! xiro-browser [URL]... [--url URL]... [--data-dir DIR] [--runtime-dir DIR]
//!              [--self-test[=all|persist-verify]] [--report-dir DIR]
//!              [--browser-args ARGS]
//! ```

use std::{ffi::OsString, path::PathBuf};

use crate::log_error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfTest {
    /// The full suite; ends by writing data for `PersistVerify`.
    All,
    /// Run after a restart to check that the profile persisted.
    PersistVerify,
}

#[derive(Debug, Default)]
pub struct Options {
    pub urls: Vec<String>,
    pub data_dir: Option<PathBuf>,
    pub runtime_dir: Option<PathBuf>,
    pub self_test: Option<SelfTest>,
    pub report_dir: Option<PathBuf>,
    /// Extra Chromium switches for content WebViews (diagnostics only).
    pub browser_args: String,
}

impl Options {
    pub fn from_args(args: impl Iterator<Item = OsString>) -> Self {
        let mut options = Options::default();
        let mut args = args;
        while let Some(arg) = args.next() {
            let text = arg.to_string_lossy().into_owned();
            let (flag, inline) = match text.split_once('=') {
                Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
                _ => (text.clone(), None),
            };
            let mut value = || inline.clone().or_else(|| args.next().map(|a| a.to_string_lossy().into_owned()));
            match flag.as_str() {
                "--url" => options.urls.extend(value()),
                "--data-dir" => options.data_dir = value().map(PathBuf::from),
                "--runtime-dir" => options.runtime_dir = value().map(PathBuf::from),
                "--report-dir" => options.report_dir = value().map(PathBuf::from),
                "--browser-args" => options.browser_args = value().unwrap_or_default(),
                "--self-test" => {
                    options.self_test = match inline.as_deref() {
                        None | Some("all") => Some(SelfTest::All),
                        Some("persist-verify") => Some(SelfTest::PersistVerify),
                        Some(other) => {
                            log_error!("unknown self-test mode {other:?}");
                            std::process::exit(64);
                        }
                    }
                }
                f if f.starts_with('-') => log_error!("ignoring unknown option {f}"),
                _ => options.urls.push(text),
            }
        }
        options
    }
}
