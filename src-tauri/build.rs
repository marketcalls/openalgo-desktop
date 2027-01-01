fn main() {
    // The E2E test build's features (src/e2e.rs) build only where CI asks
    // for them in so many words; elsewhere lib.rs stops the build.
    println!("cargo::rustc-check-cfg=cfg(e2e_build_allowed)");
    println!("cargo:rerun-if-env-changed=OPENALGO_E2E_BUILD");
    let e2e_feature = ["CARGO_FEATURE_E2E_DEBUG_PORT", "CARGO_FEATURE_E2E_BROKER"]
        .iter()
        .any(|f| std::env::var_os(f).is_some());
    if e2e_feature && std::env::var("OPENALGO_E2E_BUILD").as_deref() == Ok("1") {
        println!("cargo:rustc-cfg=e2e_build_allowed");
    }
    // The server build (feature `server` without `desktop`) has no window
    // and so no Tauri context to generate.
    #[cfg(feature = "desktop")]
    tauri_app();
}

#[cfg(feature = "desktop")]
fn tauri_app() {
    // App commands get explicit permissions (`allow-<command>`), so each one
    // is reachable only from a capability that names it: the bundled
    // start-up page (`default`) or the app's own server page (`remote-app`).
    let app = tauri_build::AppManifest::new().commands(&[
        "startup_status",
        "retry_server",
        "restart_server",
        "open_external",
        "reset_account",
        "start_fresh",
        "window_proof",
        "restart_to_update",
        "save_card",
    ]);
    if let Err(e) = tauri_build::try_build(tauri_build::Attributes::new().app_manifest(app)) {
        panic!("tauri build failed: {e:#}");
    }
    // Tauri gives its manifest to the app's own binary alone. An example with
    // a window (examples/window_frame) needs the one line of it without which
    // Windows does not load a program that shows a dialog.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-examples=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-examples=/MANIFESTDEPENDENCY:type='win32' \
             name='Microsoft.Windows.Common-Controls' version='6.0.0.0' \
             processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    }
}
