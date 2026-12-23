fn main() {
    // Declaring the app commands turns each one into a permission
    // (`allow-<command>`), so only the capability below can call them.
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["browser_command", "browser_query"])),
    )
    .expect("failed to run tauri-build");
}
