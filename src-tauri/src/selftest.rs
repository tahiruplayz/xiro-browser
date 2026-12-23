//! `xiro-browser --self-test` (being rewritten for the multi-window engine).

use std::path::PathBuf;

use tauri::AppHandle;

use crate::cli::SelfTest;

pub fn spawn(app: AppHandle, _mode: SelfTest, _report_dir: PathBuf) {
    app.exit(1);
}
