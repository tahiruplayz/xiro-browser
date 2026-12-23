// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("XIRO Browser targets Windows: build with --target x86_64-pc-windows-msvc");

mod cli;
mod commands;
mod engine;
mod instance;
mod logging;
mod runtime;
mod selftest;

use tauri::{AppHandle, Manager, RunEvent, Window, WindowEvent};

use crate::{cli::Options, engine::Engine};

fn main() {
    let options = Options::from_args(std::env::args_os().skip(1));
    logging::install_panic_hook();

    if let Err(message) = runtime::check(options.runtime_dir.as_deref()) {
        runtime::show_missing_runtime(&message, options.self_test.is_some());
        std::process::exit(2);
    }
    if let Some(dir) = &options.runtime_dir {
        // Lets the UI WebViews (created by Tauri) use the same Fixed Version runtime.
        std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", dir);
    }

    let app = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![commands::browser_command, commands::browser_query])
        .setup(move |app| setup(app.handle(), options))
        .on_window_event(on_window_event)
        .build(tauri::generate_context!());

    match app {
        Ok(app) => app.run(|_, event| match event {
            // Windows are created on a later turn of the message loop, so
            // there can be a moment with none while the engine still has one.
            RunEvent::ExitRequested { code: None, api, .. } => {
                if engine::current().is_some_and(|e| !e.window_ids().is_empty()) {
                    api.prevent_exit();
                }
            }
            RunEvent::Exit => engine::shutdown(),
            _ => {}
        }),
        Err(e) => {
            runtime::show_error(&format!("XIRO could not start: {e}"));
            std::process::exit(1);
        }
    }
}

fn setup(app: &AppHandle, options: Options) -> Result<(), Box<dyn std::error::Error>> {
    let data_root = match &options.data_dir {
        Some(dir) => dir.clone(),
        None => app.path().app_local_data_dir()?,
    };
    // Self-tests never touch the user's real profile.
    let data_dir = match options.self_test {
        Some(_) => data_root.join("selftest-profile"),
        None => data_root.clone(),
    };
    if options.self_test.is_none() && instance::forward_to_running(&data_dir, &options.urls) {
        std::process::exit(0);
    }
    if matches!(options.self_test, Some(cli::SelfTest::All)) && data_dir.exists() {
        std::fs::remove_dir_all(&data_dir)?;
    }
    std::fs::create_dir_all(&data_dir)?;
    logging::open(&data_root.join("xiro.log"));
    log_info!("XIRO {} starting", env!("CARGO_PKG_VERSION"));

    let mut browser_args = options.browser_args.clone();
    if options.self_test.is_some() {
        // The self-test serves `*.xirotest` from its loopback server.
        browser_args.push_str(" --host-resolver-rules=\"MAP *.xirotest 127.0.0.1\"");
    }
    let engine = Engine::start(
        app.clone(),
        engine::EngineConfig {
            data_dir: data_dir.clone(),
            runtime_dir: options.runtime_dir.clone(),
            additional_browser_args: browser_args,
            close_window_with_last_tab: options.self_test.is_none(),
        },
    )?;

    match options.self_test {
        Some(mode) => {
            // Verifying persistence starts like a normal launch, restoring tabs.
            match mode {
                cli::SelfTest::All => {
                    engine.new_window(engine::WindowSpec::default());
                }
                cli::SelfTest::PersistVerify => engine.open_startup(Vec::new()),
            }
            let report_dir = options.report_dir.clone().unwrap_or_else(|| data_root.join("selftest-report"));
            selftest::spawn(app.clone(), mode, report_dir);
        }
        None => engine.open_startup(options.urls.clone()),
    }
    Ok(())
}

fn on_window_event(window: &Window, event: &WindowEvent) {
    if let Some(engine) = engine::current() {
        engine.window_event(window.label(), event);
    }
}
