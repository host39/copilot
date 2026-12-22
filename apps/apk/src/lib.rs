//! Copilot for Android: the shared shell (`packages/native`) in the app's activity. Android's
//! manifest (`gen/android`) takes `copilot://oauth/done` links in its intent filter, and the
//! activity is `singleTask`, so a link reaches the running app through the deep-link plugin.

/// Starts the app; the Android activity calls it through the JNI entry point Tauri generates.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    copilot_native::configure(tauri::Builder::default(), "Copilot for Android")
        .run(tauri::generate_context!())
        .expect("the Tauri runtime starts with the bundled configuration");
}
