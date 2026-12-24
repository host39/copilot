// The app's own commands get permissions like a plugin's, so the capability grants each one by
// name (`allow-save-file`) instead of every window getting every command. The plugins of
// this crate (`src/programs`, `src/background.rs`) and of the shell (`modules.rs`) declare their
// commands here too (`programs:default`, `background:default`, `modules:default`).
fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["api", "cancel", "save_file"]))
            .plugin(
                "programs",
                tauri_build::InlinedPlugin::new()
                    .commands(&[
                        "computer", "list", "save", "remove", "start", "send", "stop",
                    ])
                    .default_permission(tauri_build::DefaultPermissionRule::AllowAllCommands),
            )
            .plugin(
                "modules",
                tauri_build::InlinedPlugin::new()
                    .commands(&[
                        "list",
                        "allow",
                        "remove",
                        "clear",
                        "fetch",
                        "read_secret",
                        "write_secret",
                    ])
                    .default_permission(tauri_build::DefaultPermissionRule::AllowAllCommands),
            )
            .plugin(
                "background",
                tauri_build::InlinedPlugin::new()
                    .commands(&["is_on", "set", "quit"])
                    .default_permission(tauri_build::DefaultPermissionRule::AllowAllCommands),
            ),
    )
    .expect("the Tauri build script runs");
}
