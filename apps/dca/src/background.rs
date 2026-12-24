//! Keeps the app running after its window was closed, when the person wants that: the schedules of
//! an encrypted account run only while the app does (`docs/encryption.md`).
//!
//! The window is hidden then. A second start brings it back (`links::focus`), and there are two
//! ways to end the app: the page's button, and Quit in the menu of the app's icon, which starts it
//! with [`QUIT`] (`linux/copilot.desktop`).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager, RunEvent, Runtime, WindowEvent};

const QUIT: &str = "--quit";

/// The plugin with its commands (`background:default` in the capability).
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("background")
        .invoke_handler(tauri::generate_handler![is_on, set, quit])
        .on_event(|app, event| {
            let RunEvent::WindowEvent {
                label,
                event: WindowEvent::CloseRequested { api, .. },
                ..
            } = event
            else {
                return;
            };
            let is_kept = file(app).is_ok_and(|file| file.exists());
            // A window that cannot be hidden closes.
            if is_kept
                && let Some(window) = app.get_webview_window(label)
                && window.hide().is_ok()
            {
                api.prevent_close();
            }
        })
        .build()
}

/// Whether the arguments of a start ask the app to end.
pub fn ends(args: impl IntoIterator<Item = String>) -> bool {
    args.into_iter().skip(1).any(|arg| arg == QUIT)
}

/// The app stays while this file is there.
fn file<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<PathBuf> {
    Ok(app.path().app_config_dir()?.join("background"))
}

#[tauri::command]
fn is_on<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    let file = file(&app).map_err(|error| error.to_string())?;
    Ok(file.exists())
}

#[tauri::command]
fn set<R: Runtime>(app: AppHandle<R>, on: bool) -> Result<(), String> {
    let file = file(&app).map_err(|error| error.to_string())?;
    keep(&file, on).map_err(|error| error.to_string())
}

fn keep(file: &Path, on: bool) -> std::io::Result<()> {
    if on {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        return std::fs::write(file, "");
    }
    match std::fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[tauri::command]
fn quit<R: Runtime>(app: AppHandle<R>) {
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_argument_of_the_menu_ends_the_app() {
        let args =
            |args: &[&str]| -> Vec<String> { args.iter().map(|arg| (*arg).into()).collect() };
        assert!(ends(args(&["copilot-dca", "--quit"])));
        assert!(!ends(args(&["copilot-dca"])));
        assert!(!ends(args(&["copilot-dca", "copilot://oauth/done?--quit"])));
        assert!(!ends(args(&["--quit"])), "the program's own name");
    }

    #[test]
    fn the_choice_stays_until_it_is_taken_back() {
        let name = format!("copilot-background-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let file = folder.join("background");
        keep(&file, false).unwrap();
        for _ in 0..2 {
            keep(&file, true).unwrap();
            assert!(file.exists());
        }
        keep(&file, false).unwrap();
        assert!(!file.exists());
        std::fs::remove_dir(folder).unwrap();
    }
}
