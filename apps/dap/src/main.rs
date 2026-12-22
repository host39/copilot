//! Copilot for Linux: the shared shell (`packages/native`) in one window, built as a `.deb`, an
//! AppImage, and an `.rpm`. On top of the shell, the desktop app keeps one copy running (a
//! `copilot://` link that starts a second copy hands the link to the running one, `links.rs`),
//! registers an AppImage for those links, and turns on WebKitGTK's media streams for the
//! microphone (`microphone.rs`), and runs the tool servers the user added on this computer
//! (`programs`).

mod links;
mod microphone;
mod programs;

use std::process::ExitCode;

fn main() -> ExitCode {
    // This program is also the process that reads a document.
    if let Some(code) = copilot_native::read_document() {
        return code;
    }
    // Before the rest, so a second start (a link) hands its arguments over and exits before it
    // starts anything else.
    let builder =
        tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            links::focus(app);
        }));
    copilot_native::configure(builder, "Copilot for Linux")
        .plugin(programs::init())
        .setup(|app| {
            microphone::enable(app)?;
            links::register(app);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the Tauri runtime starts with the bundled configuration");
    ExitCode::SUCCESS
}
