//! The microphone for push to talk on Linux. The shared shell answers the web view's permission
//! requests (`packages/native/src/microphone.rs`: the microphone and nothing else); WebKitGTK also
//! needs its media streams turned on, or the page has no `navigator.mediaDevices` at all.

use tauri::Manager;
use webkit2gtk::{SettingsExt, WebViewExt};

/// Turns on WebKitGTK's media streams, which are off by default (wry leaves them off): without
/// them the page has no `navigator.mediaDevices` and cannot record.
///
/// Runs in `setup`, on the main thread, right after Tauri creates the windows of
/// `tauri.conf.json`. There `with_webview` runs at once, so the setting reaches the web process
/// before the first page commits.
pub fn enable<R: tauri::Runtime>(app: &tauri::App<R>) -> tauri::Result<()> {
    for window in app.webview_windows().values() {
        window.with_webview(|webview| {
            if let Some(settings) = WebViewExt::settings(&webview.inner()) {
                settings.set_enable_media_stream(true);
            }
        })?;
    }
    Ok(())
}
