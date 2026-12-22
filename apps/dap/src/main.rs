//! Copilot for Linux: the shared shell (`packages/native`) in one window, built as a `.deb`, an
//! AppImage, and an `.rpm`. On top of the shell, the desktop app keeps one copy running (a
//! `copilot://` link that starts a second copy hands the link to the running one, `links.rs`),
//! registers an AppImage for those links, turns on WebKitGTK's media streams for the
//! microphone (`microphone.rs`), runs the tool servers the user added on this computer
//! (`programs`), and stays when its window is closed, if the user wants that (`background.rs`).

mod background;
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
        tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if background::ends(args) {
                app.exit(0);
            } else {
                links::focus(app);
            }
        }));
    copilot_native::configure(builder, "Copilot for Linux")
        .plugin(programs::init())
        .plugin(background::init())
        .setup(|app| {
            microphone::enable(app)?;
            links::register(app);
            // Nothing was running that could end.
            if background::ends(std::env::args()) {
                app.handle().exit(0);
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the Tauri runtime starts with the bundled configuration");
    ExitCode::SUCCESS
}
