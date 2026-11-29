//! `copilot://` links: the page a tool server sign-in returns to hands the sign-in back to the app
//! in `copilot://oauth/done?...` (`docs/design/copilot.md`, Tool Server Sign-In). Tauri's
//! deep-link plugin receives each link and the page reads it (`apps/web/src/native.ts`), checks it
//! against the sign-ins it started, and confirms with its owner's session; the shell only
//! delivers it.
//!
//! - **Linux**: a link starts the app with the link as its one argument (the desktop entry's
//!   `Exec=copilot-native %u`, `linux/copilot.desktop`). While the app runs, the single-instance
//!   plugin hands that start's arguments to the running app over D-Bus and ends it; the
//!   deep-link plugin then delivers the link, and [`focus`] brings the window forward. An
//!   AppImage has no installed desktop entry, so it registers itself as the scheme's handler at
//!   every start ([`register`]).
//! - **Android**: the manifest's intent filter takes `copilot://oauth/done` only, and the
//!   activity is `singleTask`, so a link reaches the running app.

#[cfg(any(target_os = "linux", test))]
use std::ffi::OsStr;

#[cfg(desktop)]
use tauri::{AppHandle, Manager, Runtime};

/// Shows the main window in front: a second start (a link) found the app running.
#[cfg(desktop)]
pub fn focus<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        // A desktop that refuses focus still gets the window shown; the link arrives either way.
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Whether the app runs from an AppImage: the runtime sets `APPIMAGE` to its path.
#[cfg(any(target_os = "linux", test))]
pub fn appimage(path: Option<&OsStr>) -> bool {
    path.is_some_and(|path| !path.is_empty())
}

/// Registers an AppImage as the handler of `copilot://` links: the deep-link plugin writes
/// `~/.local/share/applications/copilot-native-handler.desktop` (hidden from menus, `Exec` the
/// AppImage's path with `%u`) and makes it the default for `x-scheme-handler/copilot` with
/// `xdg-mime`. It runs on its own thread, so a slow `xdg-mime` never holds the window back. The
/// `.deb` installs its own desktop entry and never registers here. A failure (no `xdg-mime`)
/// leaves the typed code, which always works.
#[cfg(target_os = "linux")]
pub fn register<R: Runtime>(app: &tauri::App<R>) {
    use tauri_plugin_deep_link::DeepLinkExt;

    if !appimage(app.env().appimage.as_deref()) {
        return;
    }
    let handle = app.handle().clone();
    std::thread::spawn(move || {
        let _ = handle.deep_link().register_all();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_appimage_registers_itself() {
        assert!(appimage(Some(OsStr::new(
            "/home/me/Copilot_0.1.0_amd64.AppImage"
        ))));
        assert!(!appimage(Some(OsStr::new(""))));
        assert!(!appimage(None));
    }
}
