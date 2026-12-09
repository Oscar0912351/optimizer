fn main() {
    // The build id of a release (scripts/build-release.mjs, 08 §7).
    println!("cargo:rerun-if-env-changed=OSSI_OPTIMIZER_BUILD_ID");
    // Replaces Tauri's default manifest, so it must keep the Common Controls
    // dependency that the default declares (plan 08 §6.1).
    let windows =
        tauri_build::WindowsAttributes::new().app_manifest(include_str!("windows/app.manifest"));
    if let Err(error) =
        tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
    {
        panic!("tauri-build failed: {error:#}");
    }

    // The manifest above is only embedded in the app binary. Test binaries
    // link Tauri too and need Common Controls 6, or they fail to start with
    // STATUS_ENTRYPOINT_NOT_FOUND. They stay asInvoker, so tests never need UAC.
    // (Cargo has no link-arg instruction for lib unit tests only.)
    #[cfg(target_os = "windows")]
    println!(
        "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
    );
}
