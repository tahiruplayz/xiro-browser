//! Minimal logger to stderr and `<data>/xiro.log`. Never logs page URLs.

use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::Path,
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

static FILE: OnceLock<Mutex<File>> = OnceLock::new();

pub fn open(path: &Path) {
    // Start a new file once it passes 1 MB.
    let too_big = std::fs::metadata(path).map(|m| m.len() > 1_000_000).unwrap_or(false);
    let file = OpenOptions::new().create(true).append(!too_big).write(true).truncate(too_big).open(path);
    if let Ok(file) = file {
        let _ = FILE.set(Mutex::new(file));
    }
}

pub fn write(level: &str, message: std::fmt::Arguments<'_>) {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let line = format!("{seconds} {level} {message}");
    let _ = writeln!(std::io::stderr(), "{line}");
    if let Some(file) = FILE.get() {
        if let Ok(mut file) = file.lock() {
            let _ = writeln!(file, "{line}");
        }
    }
}

pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        write("PANIC", format_args!("{info}"));
    }));
}

#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => { $crate::logging::write("INFO", format_args!($($arg)*)) };
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => { $crate::logging::write("ERROR", format_args!($($arg)*)) };
}
