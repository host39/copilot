//! The Tauri shell both Copilot apps share: the Linux desktop app (`apps/dca`) and the Android
//! app (`apps/apk`). Each app is one window with the web app's production build. The page makes no
//! network requests of its own: every API call comes through `api` (`api.rs`) to `copilot-device`,
//! which answers it for an encrypted account or sends it to the server. Links in chats open in the
//! system browser through the opener plugin. The window only ever shows the bundled app
//! (`navigation.rs`), may use the microphone and nothing else (`microphone.rs`), and saves
//! downloads through the system's save dialog (`files.rs`). `copilot://` links (a tool server
//! sign-in handed back by the browser) reach the page through the deep-link plugin. The key of an
//! encrypted account stays in the secret store of the system (`secrets.rs`), and its documents are
//! read in a process of their own (`reader.rs`). What the plugins of this device may do is decided
//! and done here (`modules.rs`), while the page runs them.
//!
//! Each app starts its own `tauri::Builder` (the desktop app registers the single-instance plugin
//! on it first), passes it through [`configure`], and runs it with its own `tauri.conf.json` and
//! capability. Each app's `build.rs` declares the commands, so its capability can grant them.

mod api;
mod files;
mod ipc;
mod microphone;
mod modules;
mod navigation;
mod reader;
mod secrets;
mod settings;
mod text;

use std::sync::Arc;

use copilot_device::{Device, Options};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::webview::PageLoadEvent;
use tauri::{Manager, Wry};

pub use crate::reader::read_document;
pub use crate::settings::SettingsFile;
pub use crate::text::{shown_name, visible};

use crate::api::Requests;
use crate::secrets::SystemSecrets;

/// Adds what both apps share: the plugins, the navigation guard, the commands, and the
/// microphone-only permission answer. `name` is how the app shows in the list of sessions.
pub fn configure(builder: tauri::Builder<Wry>, name: &'static str) -> tauri::Builder<Wry> {
    let secrets = Arc::new(SystemSecrets::new());
    builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(navigation::init())
        .plugin(device(name, secrets.clone()))
        .plugin(modules::init(secrets))
        .invoke_handler(tauri::generate_handler![
            api::api,
            api::cancel,
            files::save_file
        ])
        .on_permission_request(|_, kind| microphone::answer(kind))
}

/// Opens what the app keeps on this device before the page asks for it.
fn device(name: &'static str, secrets: Arc<SystemSecrets>) -> TauriPlugin<Wry> {
    Builder::new("device")
        .setup(move |app, _| {
            let folder = app.path().app_local_data_dir()?.join("device");
            let options = Options {
                folder,
                name,
                secrets,
                reader: Arc::new(reader::reader()?),
            };
            // Its tasks run on the runtime of the app.
            let device = tauri::async_runtime::block_on(async { Device::open(options) });
            let device = device.map_err(|error| error as Box<dyn std::error::Error>)?;
            app.manage(device);
            app.manage(Requests::default());
            Ok(())
        })
        .on_page_load(|webview, page| {
            if page.event() == PageLoadEvent::Started {
                webview.state::<Requests>().stop_all();
            }
        })
        .build()
}
