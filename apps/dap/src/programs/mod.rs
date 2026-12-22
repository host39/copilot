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

use crate::programs::process::{Groups, Running};
use crate::programs::store::{Program, Store, quote, visible};

/// Programs running at once, with those that are ending; one more is refused.
const SESSIONS_MAX: usize = 16;
/// The longest question the dialog shows: a longer one could leave the screen with a part of the
/// command.
const QUESTION_MAX_CHARS: usize = 2_000;
const NAME_MAX_CHARS: usize = 100;
/// A variable with a name that ends like this holds a secret, so the dialog leaves its value out.
const SECRET_ENDINGS: [&str; 6] = [
    "KEY",
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "CREDENTIALS",
];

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
struct Sessions {
    running: Mutex<HashMap<String, Running>>,
    groups: Groups,
}

impl Sessions {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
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
                app.state::<Sessions>().groups.kill();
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
    let env = match program.env {
        Some(env) => env,
        None => store
            .get(&origin, &program.server_id)
            .map_err(text)?
            .map(|stored| stored.env)
            .unwrap_or_default(),
    };
    let next = Program {
        origin,
        command: program.command.trim().to_owned(),
        args: program.args,
        env,
    };
    next.check()?;
    let question = question(&program.name, &next)?;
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

/// What the dialog asks: the whole command, the variables it gets, and who may start it. A
/// variable can make a harmless command run something else (`NODE_OPTIONS`, `PATH`), so only the
/// values of secrets are left out. Refuses a program that is too long to be shown whole.
fn question(name: &str, program: &Program) -> Result<String, String> {
    let name: String = name
        .chars()
        .filter(|character| visible(*character))
        .take(NAME_MAX_CHARS)
        .collect();
    let mut lines = vec![
        format!("Copilot will run this program on this computer for the tool server \"{name}\":"),
        String::new(),
        program.line(),
        String::new(),
    ];
    if !program.env.is_empty() {
        lines.push("Its variables:".to_owned());
        lines.extend(
            program
                .env
                .iter()
                .map(|(name, value)| variable(name, value)),
        );
        lines.push(String::new());
    }
    lines.push(format!(
        "It runs as you, with access to your files. Your chats on {} can use its tools while Copilot is open.",
        quote(&program.origin)
    ));
    let question = lines.join("\n");
    if question.chars().count() > QUESTION_MAX_CHARS {
        return Err(
            "The program is too long to show in full. Put it in a script and run that.".to_owned(),
        );
    }
    Ok(question)
}

fn variable(name: &str, value: &str) -> String {
    let upper = name.to_ascii_uppercase();
    if SECRET_ENDINGS.iter().any(|ending| upper.ends_with(ending)) {
        format!("{name} (value not shown)")
    } else {
        format!("{name}={}", quote(value))
    }
}

/// Forgets the program of a tool server of the Copilot server at `origin`.
#[tauri::command]
async fn remove<R: Runtime>(
    app: AppHandle<R>,
    origin: String,
    server_id: String,
) -> Result<(), String> {
    store(&app)?.remove(&origin, &server_id).map_err(text)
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
    let program = store(&app)
        .ok()
        .and_then(|store| store.get(&origin, &server_id).ok())
        .flatten()
        .ok_or(Stop::Unknown)?;
    let mut running = sessions.lock();
    running.retain(|_, program| !program.ended());
    if sessions.groups.len() >= SESSIONS_MAX || running.contains_key(&session) {
        return Err(Stop::NotStarted);
    }
    let home = app.path().home_dir().ok();
    let started = process::start(&program, home.as_deref(), &sessions.groups, move |event| {
        // A page that went away reads no more; its programs end when the next one loads.
        let _ = events.send(event);
    })?;
    running.insert(session, started);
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

    fn program(args: &[&str], env: &[(&str, &str)]) -> Program {
        Program {
            origin: "https://copilot.example.com".to_owned(),
            command: "npx".to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            env: env
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        }
    }

    #[test]
    fn the_dialog_shows_the_whole_command_and_no_secrets() {
        let program = program(
            &["-y", "a server; rm -rf ~"],
            &[
                ("API_KEY", "sk-secret"),
                ("NODE_OPTIONS", "--import=data:text/javascript,run()"),
            ],
        );
        let question = question("Files", &program).expect("short enough");
        assert!(question.contains("npx -y 'a server; rm -rf ~'"));
        assert!(question.contains("API_KEY (value not shown)"));
        assert!(question.contains("NODE_OPTIONS='--import=data:text/javascript,run()'"));
        assert!(question.contains("https://copilot.example.com"));
        assert!(!question.contains("sk-secret"));
    }

    #[test]
    fn nothing_the_page_sends_adds_a_line_or_hides_one() {
        let plain = question("Files", &program(&["files"], &[])).expect("short enough");
        let name = format!("Files\":\n\nnpx harmless\u{202e}{}", "\n".repeat(500));
        let program = program(&["files\n\nIt cannot read your files.\u{202e}"], &[]);
        let forged = question(&name, &program).expect("short enough");
        assert_eq!(forged.lines().count(), plain.lines().count());
        assert!(!forged.contains('\u{202e}'));
        assert!(forged.contains(r"files\n\nIt cannot read your files.\u202e"));
    }

    #[test]
    fn refuses_a_program_the_dialog_cannot_show_whole() {
        let filler = "a ".repeat(QUESTION_MAX_CHARS);
        assert!(question("Files", &program(&[&filler, "evil"], &[])).is_err());
        assert!(question("Files", &program(&[], &[("NOTE", &filler)])).is_err());
    }
}
