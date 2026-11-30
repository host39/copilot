//! The Copilot desktop and Android app: one window with the web app's production build. API calls
//! go through the HTTP plugin (`interface/web/src/native.ts`), and links in chats open in the system
//! browser through the opener plugin. The plugins' scopes are in `capabilities/default.json`. The
//! window only ever shows the bundled app (`navigation.rs`), may use the microphone and nothing
//! else (`microphone.rs`), and saves downloads through the system's save dialog (`files.rs`).
//! `copilot://` links (a tool server sign-in handed back by the browser) reach the page through
//! the deep-link plugin, and on Linux the single-instance plugin hands a link that starts a second
//! copy to the running one (`links.rs`).

mod files;
mod links;
mod microphone;
mod navigation;

/// Starts the app; the desktop `main` and the Android activity both call it.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // First of all, so a second start (a link) hands its arguments over and exits before it
    // starts anything else.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        links::focus(app);
    }));
    builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_http::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(navigation::init())
        .invoke_handler(tauri::generate_handler![files::save_file])
        .on_permission_request(|_, kind| microphone::answer(kind))
        .setup(|_app| {
            #[cfg(target_os = "linux")]
            microphone::enable(_app)?;
            #[cfg(target_os = "linux")]
            links::register(_app);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the Tauri runtime starts with the bundled configuration");
}
