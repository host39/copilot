//! Tool servers on this computer: programs that speak MCP over their stdin and stdout.
//!
//! The programs are this computer's own setting (`store.rs`): the Copilot server names a tool
//! server and never a program, so neither it nor anything a model writes can choose what runs
//! here. The page asks for a program to be saved, and the app shows the whole command in a
//! dialog of its own before it is, so a page that misbehaves cannot add one unseen either.
//!
//! The page keeps the link to the server and relays its messages (`apps/web/src/devices/`); this
//! plugin starts a program per session (`process.rs`), passes lines both ways, and ends it. Every
//! program ends when the page loads again and when the app quits.

mod process;
mod store;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::plugin::TauriPlugin;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, RunEvent, Runtime, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use crate::programs::process::Running;
use crate::programs::store::{Program, Store};

/// Programs running at once; one more is refused.
const SESSIONS_MAX: usize = 16;

/// Why a program is not running, in the server's words (`DeviceStop`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    Unknown,
    NotFound,
    NotStarted,
    Exited,
}

/// What a running program tells the page.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// One line of its stdout.
    Message { data: String },
    /// It ended; nothing follows.
    Closed { reason: Stop },
}

/// A saved program as the page sees it: never the values of its variables.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    server_id: String,
    command: String,
    args: Vec<String>,
    env_names: Vec<String>,
}

/// A program the page wants saved for a tool server.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    server_id: String,
    /// The tool server's name, for the dialog.
    name: String,
    command: String,
    args: Vec<String>,
    /// `None` keeps the stored variables.
    env: Option<BTreeMap<String, String>>,
}

#[derive(Default)]
struct Sessions(Mutex<HashMap<String, Running>>);

impl Sessions {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Running>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The plugin with its commands (`programs:default` in the capability).
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("programs")
        .invoke_handler(tauri::generate_handler![
            computer, list, save, remove, start, send, stop
        ])
        .setup(|app, _| {
            app.manage(Sessions::default());
            Ok(())
        })
        .on_page_load(|webview, payload| {
            // The page that relayed for them is gone.
            if payload.event() == PageLoadEvent::Started {
                webview.state::<Sessions>().lock().clear();
            }
        })
        .on_event(|app, event| {
            if let RunEvent::Exit = event {
                for running in app.state::<Sessions>().lock().values() {
                    running.kill();
                }
            }
        })
        .build()
}

fn store<R: Runtime>(app: &AppHandle<R>) -> Result<Store, String> {
    let folder: PathBuf = app.path().app_config_dir().map_err(text)?;
    Ok(Store::new(folder.join("programs.json")))
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// This computer's name, for the tool servers it runs.
#[tauri::command]
fn computer() -> String {
    nix::unistd::gethostname()
        .ok()
        .and_then(|name| name.into_string().ok())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "This computer".to_owned())
}

/// The programs saved for the Copilot server at `origin`.
#[tauri::command]
async fn list<R: Runtime>(app: AppHandle<R>, origin: String) -> Result<Vec<Shown>, String> {
    let programs = store(&app)?.read().map_err(text)?;
    Ok(programs
        .into_iter()
        .filter(|(_, program)| program.origin == origin)
        .map(|(server_id, program)| Shown {
            server_id,
            command: program.command,
            args: program.args,
            env_names: program.env.into_keys().collect(),
        })
        .collect())
}

/// Saves a program after the user allowed it in the app's own dialog; `false` when they did not.
#[tauri::command]
async fn save<R: Runtime>(
    app: AppHandle<R>,
    origin: String,
    program: Input,
) -> Result<bool, String> {
    let store = store(&app)?;
    let stored = store.read().map_err(text)?.remove(&program.server_id);
    let env = program
        .env
        .or(stored.map(|stored| stored.env))
        .unwrap_or_default();
    let next = Program {
        origin,
        command: program.command.trim().to_owned(),
        args: program.args,
        env,
    };
    next.check()?;
    let question = question(&program.name, &next);
    let dialog = app.clone();
    let allowed = tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = dialog
            .dialog()
            .message(question)
            .title("Run This Program on Your Computer?")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "Allow".to_owned(),
                "Cancel".to_owned(),
            ));
        if let Some(window) = app.get_webview_window("main") {
            dialog = dialog.parent(&window);
        }
        dialog.blocking_show()
    })
    .await
    .map_err(text)?;
    if allowed {
        store.save(program.server_id, next).map_err(text)?;
    }
    Ok(allowed)
}

/// What the dialog asks: the whole command, which variables it gets, and who may start it.
fn question(name: &str, program: &Program) -> String {
    let mut lines = vec![
        format!("Copilot will run this program on this computer for the tool server \"{name}\":"),
        String::new(),
        program.line(),
        String::new(),
    ];
    if !program.env.is_empty() {
        let names: Vec<&str> = program.env.keys().map(String::as_str).collect();
        lines.push(format!("Extra variables: {}", names.join(", ")));
        lines.push(String::new());
    }
    lines.push(format!(
        "It runs as you, with access to your files. Your chats on {} can use its tools while Copilot is open.",
        program.origin
    ));
    lines.join("\n")
}

/// Forgets the program of a tool server.
#[tauri::command]
async fn remove<R: Runtime>(app: AppHandle<R>, server_id: String) -> Result<(), String> {
    store(&app)?.remove(&server_id).map_err(text)
}

/// Starts the program of `server_id` as `session`; its lines and its end go to `events`.
#[tauri::command]
async fn start<R: Runtime>(
    app: AppHandle<R>,
    sessions: State<'_, Sessions>,
    origin: String,
    server_id: String,
    session: String,
    events: Channel<Event>,
) -> Result<(), Stop> {
    let mut programs = store(&app)
        .ok()
        .and_then(|store| store.read().ok())
        .unwrap_or_default();
    let program = programs
        .remove(&server_id)
        .filter(|program| program.origin == origin)
        .ok_or(Stop::Unknown)?;
    let mut sessions = sessions.lock();
    sessions.retain(|_, running| !running.ended());
    if sessions.len() >= SESSIONS_MAX || sessions.contains_key(&session) {
        return Err(Stop::NotStarted);
    }
    let home = app.path().home_dir().ok();
    let running = process::start(&program, home.as_deref(), move |event| {
        // A page that went away reads no more; its programs end when the next one loads.
        let _ = events.send(event);
    })?;
    sessions.insert(session, running);
    Ok(())
}

/// Writes one line to the session's stdin; `false` when its program is gone.
#[tauri::command]
async fn send(sessions: State<'_, Sessions>, session: String, data: String) -> Result<bool, ()> {
    let stdin = sessions.lock().get(&session).map(Running::stdin);
    Ok(match stdin {
        Some(stdin) => stdin.send(data).await.is_ok(),
        None => false,
    })
}

/// Ends the session's program: its stdin closes, and it is killed when it stays.
#[tauri::command]
fn stop(sessions: State<'_, Sessions>, session: String) {
    sessions.lock().remove(&session);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_shows_the_whole_command_and_no_values() {
        let program = Program {
            origin: "https://copilot.example.com".to_owned(),
            command: "npx".to_owned(),
            args: vec!["-y".to_owned(), "a server; rm -rf ~".to_owned()],
            env: BTreeMap::from([("API_KEY".to_owned(), "sk-secret".to_owned())]),
        };
        let question = question("Files", &program);
        assert!(question.contains("npx -y 'a server; rm -rf ~'"));
        assert!(question.contains("API_KEY"));
        assert!(question.contains("https://copilot.example.com"));
        assert!(!question.contains("sk-secret"));
    }
}
