fn main() {
    // Declaring the app commands turns each one into a permission
    // (`allow-<command>`), so only the capability below can call them.
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "get_state",
            "new_tab",
            "close_tab",
            "activate_tab",
            "cycle_tab",
            "navigate",
            "go_back",
            "go_forward",
            "reload",
            "stop",
            "focus_content",
            "set_chrome_height",
        ]),
    ))
    .expect("failed to run tauri-build");
}
