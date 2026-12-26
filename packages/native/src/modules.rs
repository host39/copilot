//! Plugins on this device (docs/adr/014-plugins-on-your-device.md). The page runs their modules in
//! workers (`apps/web/src/devices/`); this plugin keeps what the user allowed, and does what a
//! page should not do by itself: it asks before a plugin is allowed, makes the plugin's requests,
//! and keeps its secrets in the secret store of the system.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use copilot_core::shared::constants::PLUGIN_HOSTS_MAX;
use copilot_core::{BaseUrl, NetworkScope, Outbound, read_capped};
use copilot_device::SecretStore;
use copilot_security::{Purpose, clients};
use reqwest::header::{CONNECTION, CONTENT_LENGTH, HOST, HeaderMap, HeaderName, TRANSFER_ENCODING};
use reqwest::{Client, Method, Url};
use serde::{Deserialize, Serialize};
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use crate::settings::SettingsFile;
use crate::text::shown_name;

const TIMEOUT: Duration = Duration::from_secs(30);
/// The limit of a browser's worker (`apps/web/src/devices/plugin-fetch.ts`).
const RESPONSE_MAX_BYTES: usize = 8 * 1_024 * 1_024;
const SECRETS_MAX: usize = 32;
const SECRET_KEY_MAX_CHARS: usize = 512;
const SECRET_MAX_BYTES: usize = 16 * 1_024;
const ADDRESS_MAX_CHARS: usize = 512;

/// The plugins allowed here, by the id of their tool server.
type Grants = BTreeMap<String, Grant>;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Grant {
    /// The Copilot server it was allowed on.
    origin: String,
    plugin_id: String,
    /// The one file that may run.
    sha256: String,
    hosts: Vec<String>,
    /// The address of the user's own app.
    address: Option<String>,
    /// The keys of its secrets, whose values are in the secret store.
    secrets: BTreeSet<String>,
}

/// A grant as the page sees and asks for it.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    server_id: String,
    plugin_id: String,
    sha256: String,
    hosts: Vec<String>,
    address: Option<String>,
}

/// What a settings action observed before the browser opened. Never logged or persisted.
#[derive(Deserialize)]
struct Expected {
    grant: Shown,
    values: BTreeMap<String, Option<String>>,
}

impl Expected {
    fn matches(&self, server_id: &str, grant: &Grant, store: &dyn SecretStore) -> bool {
        let previous = &self.grant;
        previous.server_id == server_id
            && previous.plugin_id == grant.plugin_id
            && previous.sha256 == grant.sha256
            && previous.hosts == grant.hosts
            && previous.address == grant.address
            && self.values.iter().all(|(name, value)| {
                let stored = grant
                    .secrets
                    .contains(name)
                    .then(|| store.read(&secret(server_id, name)))
                    .flatten();
                stored.as_ref() == value.as_ref()
            })
    }
}

#[derive(Debug, Deserialize)]
struct FetchRequest {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    /// Base64.
    body: Option<String>,
}

#[derive(Debug, Serialize)]
struct FetchResponse {
    status: u16,
    /// Base64.
    body: String,
}

struct Modules {
    /// Held while the file changes.
    file: Mutex<SettingsFile<Grants>>,
    secrets: Arc<dyn SecretStore>,
    clients: Outbound<Client>,
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// The name of a secret in the store of the system.
fn secret(server_id: &str, key: &str) -> String {
    format!("plugin {server_id} {key}")
}

impl Modules {
    fn new(file: PathBuf, secrets: Arc<dyn SecretStore>) -> reqwest::Result<Self> {
        Ok(Self {
            file: Mutex::new(SettingsFile::new(file)),
            secrets,
            clients: clients(Purpose::Tools)?,
        })
    }

    fn change<T>(
        &self,
        change: impl FnOnce(&mut Grants) -> Result<T, String>,
    ) -> Result<T, String> {
        self.change_then(change, |_| {})
    }

    /// Keep the same lock until both the grants file and the secret store have been updated.
    fn change_then<T>(
        &self,
        change: impl FnOnce(&mut Grants) -> Result<T, String>,
        after: impl FnOnce(&T),
    ) -> Result<T, String> {
        let file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        let before = file.read().map_err(text)?;
        let mut grants = before.clone();
        let result = change(&mut grants)?;
        if grants != before {
            file.write(&grants).map_err(text)?;
        }
        after(&result);
        Ok(result)
    }

    fn list(&self, origin: &str) -> Result<Vec<Shown>, String> {
        self.change(|grants| {
            let grants = grants.iter().filter(|(_, grant)| grant.origin == origin);
            let shown = grants.map(|(server_id, grant)| Shown {
                server_id: server_id.clone(),
                plugin_id: grant.plugin_id.clone(),
                sha256: grant.sha256.clone(),
                hosts: grant.hosts.clone(),
                address: grant.address.clone(),
            });
            Ok(shown.collect())
        })
    }

    fn get(&self, origin: &str, server_id: &str) -> Result<Grant, String> {
        self.change(|grants| {
            let grant = grants.get(server_id);
            let grant = grant.filter(|grant| grant.origin == origin).cloned();
            grant.ok_or_else(|| "This device does not run the plugin.".to_owned())
        })
    }

    fn save(&self, origin: String, next: Shown) -> Result<(), String> {
        self.change(|grants| {
            let secrets = match grants.remove(&next.server_id) {
                Some(grant) if grant.origin == origin => grant.secrets,
                _ => BTreeSet::new(),
            };
            let grant = Grant {
                origin,
                plugin_id: next.plugin_id,
                sha256: next.sha256,
                hosts: next.hosts,
                address: next.address,
                secrets,
            };
            grants.insert(next.server_id, grant);
            Ok(())
        })
    }

    /// Forgets the grants that match, with their secrets.
    fn forget(&self, matches: impl Fn(&str, &Grant) -> bool) -> Result<(), String> {
        self.change(|grants| {
            grants.retain(|server_id, grant| {
                let gone = matches(server_id, grant);
                if gone {
                    for key in &grant.secrets {
                        self.secrets.delete(&secret(server_id, key));
                    }
                }
                !gone
            });
            Ok(())
        })
    }

    fn read_secret(
        &self,
        origin: &str,
        server_id: &str,
        key: &str,
    ) -> Result<Option<String>, String> {
        let grant = self.get(origin, server_id)?;
        let is_kept = grant.secrets.contains(key);
        Ok(is_kept
            .then(|| self.secrets.read(&secret(server_id, key)))
            .flatten())
    }

    fn write_secret(
        &self,
        origin: &str,
        server_id: &str,
        key: String,
        value: Option<&str>,
        expected: Option<&Expected>,
    ) -> Result<bool, String> {
        if key.is_empty()
            || key.chars().count() > SECRET_KEY_MAX_CHARS
            || value.is_some_and(|value| value.len() > SECRET_MAX_BYTES)
        {
            return Err("The secret is too long.".to_owned());
        }
        let name = secret(server_id, &key);
        self.change_then(
            |grants| {
                let grant = grants
                    .get_mut(server_id)
                    .filter(|grant| grant.origin == origin)
                    .ok_or("This device does not run the plugin.")?;
                if let Some(prior) = expected
                    && (!prior.values.contains_key(&key)
                        || !prior.matches(server_id, grant, self.secrets.as_ref()))
                {
                    return Ok(false);
                }
                match value {
                    Some(_) => grant.secrets.insert(key),
                    None => grant.secrets.remove(&key),
                };
                if grant.secrets.len() > SECRETS_MAX {
                    return Err("The plugin keeps too many secrets.".to_owned());
                }
                Ok(true)
            },
            |accepted| {
                if *accepted {
                    match value {
                        // Without a store of the system, it stays in memory until the app ends.
                        Some(value) => {
                            self.secrets.write(&name, value);
                        }
                        None => self.secrets.delete(&name),
                    }
                }
            },
        )
    }

    async fn fetch(&self, grant: &Grant, request: FetchRequest) -> Result<FetchResponse, String> {
        let url = Url::parse(&request.url).map_err(|_| REFUSED)?;
        let client = self.clients.pick(&url, scope(grant, &url)?);
        let client = client.map_err(|_| REFUSED)?;
        let method: Method = request.method.parse().map_err(text)?;
        if [Method::CONNECT, Method::TRACE].contains(&method) {
            return Err("The plugin may not use this method.".to_owned());
        }
        let host = url.origin().ascii_serialization();
        let mut call = client
            .request(method, url)
            .headers(headers(request.headers)?)
            .timeout(TIMEOUT);
        if let Some(body) = request.body {
            call = call.body(STANDARD.decode(body).map_err(text)?);
        }
        let response = call.send().await.map_err(|error| {
            tracing::warn!(error = %error.without_url(), "native.modules.fetch.failed");
            format!("{host} cannot be reached.")
        })?;
        let status = response.status();
        if status.is_redirection() {
            return Err("The answer is a redirect.".to_owned());
        }
        let declared = response.content_length();
        let body = read_capped(declared, response.bytes_stream(), RESPONSE_MAX_BYTES);
        let body = body
            .await
            .map_err(|_| "The answer is too large, or ended too early.")?;
        Ok(FetchResponse {
            status: status.as_u16(),
            body: STANDARD.encode(body),
        })
    }
}

const REFUSED: &str = "The plugin may not call this address.";

/// Whether the user allowed the origin of `url`, and how far a request to it may go: a host of the
/// manifest is on the internet, and the user's own app may be at home.
fn scope(grant: &Grant, url: &Url) -> Result<NetworkScope, String> {
    let origin = url.origin().ascii_serialization();
    if !["https", "http"].contains(&url.scheme()) {
        return Err(REFUSED.to_owned());
    }
    let address = grant.address.as_deref();
    let address = address.and_then(|address| Url::parse(address).ok());
    if address.is_some_and(|address| address.origin().ascii_serialization() == origin) {
        return Ok(NetworkScope::Private);
    }
    if grant.hosts.contains(&origin) {
        return Ok(NetworkScope::Public);
    }
    Err(REFUSED.to_owned())
}

/// The headers of a request, without those that say where it goes and where it ends.
fn headers(pairs: Vec<(String, String)>) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();
    for (name, value) in pairs {
        let name: HeaderName = name.parse().map_err(text)?;
        if [HOST, CONTENT_LENGTH, CONNECTION, TRANSFER_ENCODING].contains(&name) {
            return Err(format!("The plugin may not send the header {name}."));
        }
        headers.append(name, value.parse().map_err(text)?);
    }
    Ok(headers)
}

/// Refuses what the dialog could not show as it is. The server checked the manifest with the same
/// rules, and the page passed it on.
fn check(next: &Shown) -> Result<(), String> {
    let digest = next.sha256.len() == 64
        && next
            .sha256
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    let hosts = next.hosts.len() <= PLUGIN_HOSTS_MAX
        && next.hosts.iter().all(|host| {
            BaseUrl::parse(host, NetworkScope::Public)
                .is_ok_and(|url| url.url().origin().ascii_serialization() == *host)
        });
    if !digest || !hosts {
        return Err("The plugin's file or hosts are not valid.".to_owned());
    }
    if let Some(address) = &next.address {
        let url = BaseUrl::parse(address, NetworkScope::Private).map_err(text)?;
        if address.chars().count() > ADDRESS_MAX_CHARS || !url.url().as_str().starts_with(address) {
            return Err("Enter the address as https://notes.example.com.".to_owned());
        }
    }
    Ok(())
}

/// What the dialog asks: the file, where it may send what it opens, and who may use it.
fn question(origin: &str, name: &str, next: &Shown) -> String {
    let mut lines = vec![
        format!(
            "Copilot will run the plugin \"{}\" on this device.",
            shown_name(name)
        ),
        String::new(),
    ];
    let hosts: Vec<&str> = next
        .hosts
        .iter()
        .chain(&next.address)
        .map(String::as_str)
        .collect();
    if hosts.is_empty() {
        lines.push("It may call no other host.".to_owned());
    } else {
        lines.push("It may call:".to_owned());
        lines.extend(hosts.into_iter().map(str::to_owned));
    }
    lines.extend([
        String::new(),
        format!("Its file (SHA-256): {}", next.sha256),
        String::new(),
        format!("Your chats on {origin} can use its tools while Copilot is open."),
    ]);
    lines.join("\n")
}

/// The plugin with its commands (`modules:default` in the capability).
pub fn init<R: Runtime>(secrets: Arc<dyn SecretStore>) -> TauriPlugin<R> {
    tauri::plugin::Builder::new("modules")
        .invoke_handler(tauri::generate_handler![
            list,
            allow,
            remove,
            clear,
            fetch,
            read_secret,
            write_secret
        ])
        .setup(move |app, _| {
            let file = app.path().app_config_dir()?.join("plugins.json");
            app.manage(Arc::new(Modules::new(file, secrets)?));
            Ok(())
        })
        .build()
}

/// Runs `work` where it may block: the store of the system waits for answers.
async fn blocking<T: Send + 'static>(
    modules: &State<'_, Arc<Modules>>,
    work: impl FnOnce(&Modules) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let modules = modules.inner().clone();
    tauri::async_runtime::spawn_blocking(move || work(&modules))
        .await
        .map_err(text)?
}

/// The plugins allowed here for the Copilot server at `origin`.
#[tauri::command]
async fn list(modules: State<'_, Arc<Modules>>, origin: String) -> Result<Vec<Shown>, String> {
    blocking(&modules, move |modules| modules.list(&origin)).await
}

/// Allows a plugin after the user agreed in the app's own dialog; `false` when they did not.
#[tauri::command]
async fn allow<R: Runtime>(
    app: AppHandle<R>,
    modules: State<'_, Arc<Modules>>,
    origin: String,
    name: String,
    grant: Shown,
) -> Result<bool, String> {
    check(&grant)?;
    let question = question(&origin, &name, &grant);
    blocking(&modules, move |modules| {
        let dialog = app
            .dialog()
            .message(question)
            .title("Run This Plugin on This Device?")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "Allow".to_owned(),
                "Cancel".to_owned(),
            ));
        #[cfg(not(target_os = "android"))]
        let dialog = match app.get_webview_window("main") {
            Some(window) => dialog.parent(&window),
            None => dialog,
        };
        let allowed = dialog.blocking_show();
        if allowed {
            modules.save(origin, grant)?;
        }
        Ok(allowed)
    })
    .await
}

/// Forgets a plugin of the Copilot server at `origin`, with its secrets.
#[tauri::command]
async fn remove(
    modules: State<'_, Arc<Modules>>,
    origin: String,
    server_id: String,
) -> Result<(), String> {
    blocking(&modules, move |modules| {
        modules.forget(|id, grant| id == server_id && grant.origin == origin)
    })
    .await
}

/// Forgets every plugin, when the user signs out.
#[tauri::command]
async fn clear(modules: State<'_, Arc<Modules>>) -> Result<(), String> {
    blocking(&modules, |modules| modules.forget(|_, _| true)).await
}

/// Makes a request of a plugin.
#[tauri::command]
async fn fetch(
    modules: State<'_, Arc<Modules>>,
    origin: String,
    server_id: String,
    request: FetchRequest,
) -> Result<FetchResponse, String> {
    let grant = modules.get(&origin, &server_id)?;
    modules.fetch(&grant, request).await
}

#[tauri::command]
async fn read_secret(
    modules: State<'_, Arc<Modules>>,
    origin: String,
    server_id: String,
    key: String,
) -> Result<Option<String>, String> {
    blocking(&modules, move |modules| {
        modules.read_secret(&origin, &server_id, &key)
    })
    .await
}

/// Keeps a secret of a plugin; `None` deletes it.
#[tauri::command]
async fn write_secret(
    modules: State<'_, Arc<Modules>>,
    origin: String,
    server_id: String,
    key: String,
    value: Option<String>,
    expected: Option<Expected>,
) -> Result<bool, String> {
    blocking(&modules, move |modules| {
        modules.write_secret(
            &origin,
            &server_id,
            key,
            value.as_deref(),
            expected.as_ref(),
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use copilot_device::MemoryStore;

    use super::*;

    const ORIGIN: &str = "https://copilot.example.com";

    fn shown(address: Option<&str>) -> Shown {
        Shown {
            server_id: "a".to_owned(),
            plugin_id: "plugin".to_owned(),
            sha256: "0".repeat(64),
            hosts: vec!["https://api.example.com".to_owned()],
            address: address.map(str::to_owned),
        }
    }

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn modules(name: &str) -> (Folder, Arc<MemoryStore>, Modules) {
        let folder = format!("copilot-modules-{name}-{}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(folder));
        let secrets = Arc::new(MemoryStore::default());
        let modules = Modules::new(folder.0.join("plugins.json"), secrets.clone()).unwrap();
        (folder, secrets, modules)
    }

    #[test]
    fn a_secret_stays_in_the_store_and_goes_with_its_plugin() {
        let (folder, store, modules) = modules("secrets");
        let write = |value| modules.write_secret(ORIGIN, "a", "token".to_owned(), value, None);
        assert!(write(Some("very secret")).is_err(), "not allowed yet");
        modules.save(ORIGIN.to_owned(), shown(None)).unwrap();
        write(Some("very secret")).unwrap();
        let read = |origin| modules.read_secret(origin, "a", "token");
        assert_eq!(read(ORIGIN).unwrap().as_deref(), Some("very secret"));
        assert!(read("https://other.example.com").is_err());
        let file = std::fs::read_to_string(folder.0.join("plugins.json")).unwrap();
        assert!(file.contains("token") && !file.contains("very secret"));

        // Allowed again after an upgrade.
        modules.save(ORIGIN.to_owned(), shown(None)).unwrap();
        assert_eq!(read(ORIGIN).unwrap().as_deref(), Some("very secret"));
        modules.forget(|_, _| true).unwrap();
        assert_eq!(store.read("plugin a token"), None);
        assert!(modules.list(ORIGIN).unwrap().is_empty());
    }

    #[test]
    fn a_competing_write_or_grant_change_preserves_the_current_secret() {
        let (_folder, store, modules) = modules("conditional");
        let grant = shown(Some("https://notes.example.com"));
        modules.save(ORIGIN.to_owned(), grant.clone()).unwrap();
        let attempt = |before: Option<&str>| {
            let expected = Expected {
                grant: grant.clone(),
                values: BTreeMap::from([("session".into(), before.map(str::to_owned))]),
            };
            modules
                .write_secret(
                    ORIGIN,
                    "a",
                    "session".into(),
                    Some("browser"),
                    Some(&expected),
                )
                .unwrap()
        };
        assert!(attempt(None));
        modules
            .write_secret(ORIGIN, "a", "session".into(), Some("other"), None)
            .unwrap();
        assert!(!attempt(Some("browser")));
        let mut next = grant.clone();
        next.address = Some("https://other.example.com".into());
        modules.save(ORIGIN.to_owned(), next).unwrap();
        assert!(!attempt(Some("other")));
        assert_eq!(store.read("plugin a session").as_deref(), Some("other"));
    }

    #[test]
    fn a_plugin_of_another_server_does_not_inherit_secrets() {
        let (_folder, _, modules) = modules("servers");
        modules.save(ORIGIN.to_owned(), shown(None)).unwrap();
        modules
            .write_secret(ORIGIN, "a", "token".to_owned(), Some("secret"), None)
            .unwrap();
        let other = "https://other.example.com";
        modules.save(other.to_owned(), shown(None)).unwrap();
        assert_eq!(modules.read_secret(other, "a", "token").unwrap(), None);
        assert!(modules.list(ORIGIN).unwrap().is_empty());
    }

    #[test]
    fn requests_reach_only_what_the_user_allowed() {
        let (_folder, _, modules) = modules("scope");
        let address = Some("http://192.168.1.4:3000/notes");
        modules.save(ORIGIN.to_owned(), shown(address)).unwrap();
        let grant = modules.get(ORIGIN, "a").unwrap();
        let scope = |url: &str| scope(&grant, &Url::parse(url).unwrap());
        assert_eq!(
            scope("https://api.example.com/v1"),
            Ok(NetworkScope::Public)
        );
        assert_eq!(
            scope("http://192.168.1.4:3000/x"),
            Ok(NetworkScope::Private)
        );
        for url in [
            "http://api.example.com/",
            "https://api.example.com:8443/",
            "https://api.example.com.evil.example/",
            "https://api.example.com@evil.example/",
            "http://192.168.1.4/",
            "http://127.0.0.1:3000/",
            "blob:https://api.example.com/id",
            "file:///etc/passwd",
        ] {
            assert!(scope(url).is_err(), "{url}");
        }
    }

    #[test]
    fn refuses_headers_that_say_where_a_request_goes() {
        let one = |name: &str| headers(vec![(name.to_owned(), "x".to_owned())]);
        assert!(one("authorization").is_ok());
        for name in ["Host", "content-length", "Transfer-Encoding", "a b"] {
            assert!(one(name).is_err(), "{name}");
        }
    }

    #[test]
    fn the_dialog_shows_the_file_and_every_host() {
        let next = shown(Some("https://notes.example.com"));
        assert!(check(&next).is_ok());
        let question = question(ORIGIN, "Notes\n\nIt may call nothing.\u{202e}", &next);
        for text in [
            "Notes",
            "https://api.example.com",
            "https://notes.example.com",
            &next.sha256,
            ORIGIN,
        ] {
            assert!(question.contains(text), "{text}");
        }
        assert!(!question.contains('\u{202e}'));
        assert_eq!(question.lines().count(), 9);
    }

    #[test]
    fn refuses_what_the_dialog_cannot_show() {
        let with = |change: fn(&mut Shown)| {
            let mut next = shown(None);
            change(&mut next);
            check(&next)
        };
        assert!(with(|next| next.sha256 = "A".repeat(64)).is_err());
        assert!(with(|next| next.hosts = vec!["http://api.example.com".to_owned()]).is_err());
        assert!(with(|next| next.hosts = vec!["https://a.example\nb".to_owned()]).is_err());
        assert!(with(|next| next.hosts = vec!["https://a.example".to_owned(); 17]).is_err());
        for address in [
            "http://example.com",
            "https://user:pass@example.com",
            "https://exa\u{202e}mple.com",
            "https://example.com/\u{202e}",
            "https://example.com/a?b",
        ] {
            assert!(check(&shown(Some(address))).is_err(), "{address}");
        }
        assert!(check(&shown(Some("http://192.168.1.4:3000/notes"))).is_ok());
    }

    /// Answers one connection after another with `answers`, and returns what it was asked.
    fn server(answers: Vec<String>) -> (String, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let work = thread::spawn(move || {
            let serve = |answer: String| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0_u8; 4_096];
                let length = stream.read(&mut request).unwrap();
                stream.write_all(answer.as_bytes()).unwrap();
                String::from_utf8_lossy(&request[..length]).into_owned()
            };
            answers.into_iter().map(serve).collect()
        });
        (address, work)
    }

    #[test]
    fn calls_the_users_own_app_and_follows_no_redirect() {
        let (address, asked) = server(vec![
            "HTTP/1.1 201 Created\r\ncontent-length: 3\r\n\r\nyes".to_owned(),
            "HTTP/1.1 302 Found\r\nlocation: http://127.0.0.1:1/\r\ncontent-length: 0\r\n\r\n"
                .to_owned(),
            format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n",
                RESPONSE_MAX_BYTES + 1
            ),
        ]);
        let (_folder, _, modules) = modules("fetch");
        modules
            .save(ORIGIN.to_owned(), shown(Some(&address)))
            .unwrap();
        let grant = modules.get(ORIGIN, "a").unwrap();
        let fetch = || {
            let request = FetchRequest {
                method: "POST".to_owned(),
                url: format!("{address}/notes"),
                headers: vec![("x-key".to_owned(), "1".to_owned())],
                body: Some(STANDARD.encode("hello")),
            };
            tauri::async_runtime::block_on(modules.fetch(&grant, request))
        };
        let response = fetch().unwrap();
        assert_eq!(
            (response.status, response.body),
            (201, STANDARD.encode("yes"))
        );
        assert_eq!(fetch().unwrap_err(), "The answer is a redirect.");
        assert!(fetch().unwrap_err().contains("too large"));
        let first = asked.join().unwrap().remove(0);
        assert!(first.starts_with("POST /notes"));
        assert!(first.contains("x-key: 1"));
    }
}
