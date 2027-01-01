// Declaring the app's commands here turns off Tauri's default of "every
// registered command is callable by every window": each listed command gets an
// `allow-<name>` / `deny-<name>` permission, and only what a capability grants
// can be called (https://docs.rs/tauri-build/latest/tauri_build/struct.AppManifest.html).
// Keep this list, `generate_handler!` in src/lib.rs, NATIVE_COMMANDS in
// src/lib/api/client.ts and capabilities/main.json in step.
const COMMANDS: &[&str] = &[
    "app_status",
    "check_update",
    "list_usernames",
    "get_record",
    "get_extractions",
    "export_record",
    "open_external",
    "reveal_path",
    "list_cases",
    "list_sites",
    "shared_facts",
    "get_settings",
    "get_calibrations",
    "save_settings",
    "ai_save",
    "delete_username",
    "plan_scan",
    "start_scan",
    "cancel_job",
    "attach_job",
    "watch_quit",
    "watch_alert",
    "watch_window",
    "window_action",
    "place_maximize_button",
    "quit_app",
    "build_profile",
    "ai_discover",
    "ai_setup_close",
    "pick_folder",
    "pick_file",
    "set_api_key",
    "has_api_key",
    "delete_api_key",
    "cloud_state",
    "grant_cloud_consent",
    "revoke_cloud_consent",
    "list_cloud_models",
    "cloud_quota",
    "browser_license_notice",
    "install_browser",
    "remove_browser",
    "start_calibration",
    "list_people",
    "get_person",
    "get_person_extractions",
    "suggest_links",
    "create_person",
    "rename_person",
    "delete_person",
    "link_usernames",
    "unlink_username",
    "set_account_state",
    "remove_fact",
    "restore_fact",
];

fn main() {
    let mut attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS));

    // tauri-build embeds the Windows application manifest into the app binary
    // only; test executables then fail to start (STATUS_ENTRYPOINT_NOT_FOUND,
    // no Common Controls v6). Embed the same manifest through the linker
    // instead, which covers binaries and tests alike.
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" && target_env == "msvc" {
        attributes = attributes
            .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
        let manifest =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("windows-app-manifest.xml");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    }

    tauri_build::try_build(attributes).expect("tauri-build failed");
}
