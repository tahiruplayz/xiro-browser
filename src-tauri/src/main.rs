// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("XIRO Browser targets Windows: build with --target x86_64-pc-windows-msvc");

mod cli;
mod commands;
mod engine;
mod logging;
mod runtime;
mod selftest;

use tauri::{
    webview::NewWindowResponse, AppHandle, Manager, RunEvent, Theme, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, Window, WindowEvent,
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, ProcessFailedEventHandler};
use xiro_core::address::{self, SearchProvider};

use crate::{cli::Options, engine::Engine};

/// Sites opened on start when no `--url` is given, so the proof of concept
/// immediately shows two independent WebViews.
const DEFAULT_TABS: [&str; 2] = ["https://example.com/", "https://www.wikipedia.org/"];

fn main() {
    let options = Options::from_args(std::env::args_os().skip(1));
    logging::install_panic_hook();

    if let Err(message) = runtime::check(options.runtime_dir.as_deref()) {
        runtime::show_missing_runtime(&message, options.self_test.is_some());
        std::process::exit(2);
    }
    if let Some(dir) = &options.runtime_dir {
        // Lets the chrome WebView (created by Tauri) use the same Fixed Version runtime.
        std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", dir);
    }

    let app = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::new_tab,
            commands::close_tab,
            commands::activate_tab,
            commands::cycle_tab,
            commands::navigate,
            commands::go_back,
            commands::go_forward,
            commands::reload,
            commands::stop,
            commands::focus_content,
            commands::set_chrome_height,
        ])
        .setup(move |app| setup(app.handle(), options))
        .on_window_event(on_window_event)
        .build(tauri::generate_context!());

    match app {
        Ok(app) => app.run(|_, event| {
            if let RunEvent::Exit = event {
                engine::shutdown();
            }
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
    let profile = if options.self_test.is_some() {
        data_root.join("selftest-profile")
    } else {
        data_root.join("profiles").join("default")
    };
    if matches!(options.self_test, Some(cli::SelfTest::All)) && profile.exists() {
        std::fs::remove_dir_all(&profile)?;
    }
    std::fs::create_dir_all(&profile)?;
    logging::open(&data_root.join("xiro.log"));
    log_info!("XIRO {} starting", env!("CARGO_PKG_VERSION"));

    let window = create_main_window(app)?;
    clip_chrome_webview(&window);
    recover_chrome_on_crash(&window);

    let engine = Engine::start(
        app.clone(),
        window.hwnd()?,
        engine::EngineConfig {
            user_data_dir: profile,
            runtime_dir: options.runtime_dir.clone(),
            additional_browser_args: options.browser_args.clone(),
        },
    );

    if let Some(mode) = options.self_test {
        let report_dir = options.report_dir.clone().unwrap_or_else(|| data_root.join("selftest-report"));
        selftest::spawn(app.clone(), mode, report_dir);
    } else {
        let urls: Vec<String> = if options.urls.is_empty() {
            DEFAULT_TABS.iter().map(|s| s.to_string()).collect()
        } else {
            options.urls.clone()
        };
        for (i, input) in urls.iter().enumerate() {
            match address::resolve(input, SearchProvider::default()) {
                Ok(target) => {
                    engine.open_tab(engine::OpenTab {
                        url: Some(target.url().to_string()),
                        background: i > 0,
                        ..Default::default()
                    });
                }
                Err(e) => log_error!("ignoring start page: {e}"),
            }
        }
    }
    Ok(())
}

fn create_main_window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let dev = tauri::is_dev();
    WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
        .title("XIRO BROWSER")
        .inner_size(1200.0, 800.0)
        .min_inner_size(640.0, 420.0)
        .theme(Some(Theme::Dark))
        .background_color(tauri::window::Color(9, 9, 11, 255))
        // The chrome WebView has IPC access, so it must never leave the app.
        .on_navigation(move |url| {
            url.scheme() == "tauri"
                || url.host_str() == Some("tauri.localhost")
                || (dev && url.host_str() == Some("localhost") && url.port() == Some(1420))
        })
        .on_new_window(|_, _| NewWindowResponse::Deny)
        // The toolbar uses no file-drop events. Tauri's handler would replace
        // WebView2's own drop targets and break HTML5 drag and drop (needed
        // for reordering tabs).
        .disable_drag_drop_handler()
        .build()
}

/// Keeps the toolbar WebView from painting over the tabs stacked above it.
fn clip_chrome_webview(window: &WebviewWindow) {
    let result = window.with_webview(|platform| {
        let mut container = Default::default();
        // SAFETY: `with_webview` runs on the UI thread.
        match unsafe { platform.controller().ParentWindow(&mut container) } {
            Ok(()) => engine::clip_siblings(container),
            Err(e) => log_error!("cannot find the chrome window: {e}"),
        }
    });
    if let Err(e) = result {
        log_error!("cannot access chrome WebView: {e}");
    }
}

/// Reload the chrome UI if its renderer process dies.
fn recover_chrome_on_crash(window: &WebviewWindow) {
    let result = window.with_webview(|platform| {
        let handler = ProcessFailedEventHandler::create(Box::new(|webview, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            // SAFETY: UI thread.
            unsafe { args.ProcessFailedKind(&mut kind)? };
            log_error!("chrome UI process failed (kind {})", kind.0);
            if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                if let Some(webview) = webview {
                    unsafe { webview.Reload()? };
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: `with_webview` runs on the UI thread.
        let added = unsafe {
            platform.controller().CoreWebView2().and_then(|core| core.add_ProcessFailed(&handler, &mut token))
        };
        if let Err(e) = added {
            log_error!("cannot watch chrome UI: {e}");
        }
    });
    if let Err(e) = result {
        log_error!("cannot access chrome WebView: {e}");
    }
}

fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != "main" {
        return;
    }
    let Some(engine) = engine::current() else { return };
    match event {
        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
            engine.set_window_visible(!window.is_minimized().unwrap_or(false));
            engine.layout();
        }
        WindowEvent::Moved(_) => engine.parent_moved(),
        WindowEvent::CloseRequested { .. } => engine::shutdown(),
        _ => {}
    }
}
