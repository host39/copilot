//! The Tauri shell both Copilot apps share: the Linux desktop app (`apps/deb`) and the Android
//! app (`apps/apk`). Each app is one window with the web app's production build. API calls go
//! through the HTTP plugin (`apps/web/src/native.ts`), and links in chats open in the system
//! browser through the opener plugin. The window only ever shows the bundled app
//! (`navigation.rs`), may use the microphone and nothing else (`microphone.rs`), and saves
//! downloads through the system's save dialog (`files.rs`). `copilot://` links (a tool server
//! sign-in handed back by the browser) reach the page through the deep-link plugin.
//!
//! Each app starts its own `tauri::Builder` (the desktop app registers the single-instance plugin
//! on it first), passes it through [`configure`], and runs it with its own `tauri.conf.json` and
//! capability. Each app's `build.rs` declares `save_file`, so its capability can grant
//! `allow-save-file`.

mod files;
mod microphone;
mod navigation;

/// Adds what both apps share: the deep-link, HTTP, opener, dialog, and file system plugins, the
/// navigation guard, the `save_file` command, and the microphone-only permission answer.
pub fn configure(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_http::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(navigation::init())
        .invoke_handler(tauri::generate_handler![files::save_file])
        .on_permission_request(|_, kind| microphone::answer(kind))
}
