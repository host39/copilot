//! The real server on a throwaway database, which can lose requests, and the app of a person.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Json;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{Request as Received, State};
use axum::http::{Method, Request, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use copilot_core::{DocumentReader, DomainResult, ReadFailure};
use copilot_database::{DbPool, Env};
use copilot_device::{Device, MemoryStore, Options, SecretStore};
use copilot_routes::config::AppConfig;
use copilot_routes::helpers::auth::Identity;
use copilot_routes::helpers::bootstrap::setup;
use copilot_routes::helpers::services::Adapters;
use copilot_routes::{AppDependencies, assemble};
use rsauth::base64url::{decode, encode};
use rsauth::bind_to_server;
use rsauth::opaque::{Login, Registration};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const SETUP_TOKEN: &str = "test-setup-token-0123456789";
const PASSWORD: &str = "correct horse battery staple";

/// Reads a file that says its text itself, page by page, instead of in a process: that would be
/// this test again (`packages/documents` tests it).
struct Pages;

#[async_trait]
impl DocumentReader for Pages {
    async fn read(&self, bytes: Bytes) -> DomainResult<Result<Vec<String>, ReadFailure>> {
        let text = String::from_utf8_lossy(&bytes);
        let pages = text.split('\u{C}').skip(1).map(str::to_owned);
        Ok(Ok(pages.collect()))
    }

    async fn picture(&self, _bytes: Bytes, _page: u32) -> DomainResult<Option<Bytes>> {
        Ok(Some(Bytes::from_static(b"a picture")))
    }
}

/// Which request gets lost, counted from the last [`Server::lose`].
#[derive(Default)]
struct Losses {
    count: AtomicUsize,
    /// The number of the request whose answer gets lost, or of the one that never arrives.
    after: AtomicUsize,
    before: AtomicUsize,
    /// What the server got, as text.
    got: Mutex<String>,
    /// What it answers instead of the truth, by path, or by method and path.
    lies: Mutex<HashMap<String, (StatusCode, Value)>>,
}

pub struct Server {
    pub address: String,
    pub pool: DbPool,
    losses: Arc<Losses>,
}

/// Like a proxy that lost the server, only for what the device does by itself.
async fn lose(State(losses): State<Arc<Losses>>, request: Received, next: Next) -> Response {
    let lost = || StatusCode::BAD_GATEWAY.into_response();
    let (parts, body) = request.into_parts();
    let body = to_bytes(body, usize::MAX).await.expect("a body");
    let got = format!("{}\n{}\n", parts.uri, String::from_utf8_lossy(&body));
    losses.got.lock().expect("the lock").push_str(&got);
    let request = Received::from_parts(parts, Body::from(body));
    let path = request.uri().path();
    let one = format!("{} {path}", request.method());
    let lie = {
        let lies = losses.lies.lock().expect("the lock");
        lies.get(&one).or_else(|| lies.get(path)).cloned()
    };
    if let Some((status, body)) = lie {
        return (status, Json(body)).into_response();
    }
    if !path.starts_with("/api/encryption") && !path.starts_with("/api/auth/vault") {
        return next.run(request).await;
    }
    let number = losses.count.fetch_add(1, Ordering::SeqCst) + 1;
    if number == losses.before.load(Ordering::SeqCst) {
        return lost();
    }
    let response = next.run(request).await;
    if number == losses.after.load(Ordering::SeqCst) {
        return lost();
    }
    response
}

impl Server {
    /// `provider` is the address of the operator's one connection.
    pub async fn start(pool: DbPool, provider: Option<&str>) -> Self {
        copilot_database::operations::migrate::run(&pool)
            .await
            .expect("migrated");
        let opaque = copilot_routes::helpers::auth::opaque_setup();
        let folder = TempDir::new().expect("a folder");
        let providers = folder.path().join("providers.toml");
        let connection = provider.map(|address| {
            format!(
                "[[connection]]\nid = \"mock\"\npreset = \"custom\"\nbase_url = \"{address}/v1\"\n"
            )
        });
        std::fs::write(&providers, connection.unwrap_or_default()).expect("written");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let address = listener.local_addr().expect("an address");
        let address = format!("http://{address}");
        let env = Env::from([
            ("PROVIDERS_FILE", providers.to_str().expect("a path")),
            ("ALLOW_PRIVATE_NETWORK", "all"),
            ("ENVIRONMENT", "local"),
            ("DB_HOST", "127.0.0.1"),
            ("DB_PORT", "1"),
            ("DB_NAME", "unused"),
            ("DB_USER", "unused"),
            ("DB_PASSWORD", "unused"),
            ("SECRET_KEY", "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc="),
            ("AUTH_PUBLIC_URL", &address),
            ("AUTH_SETUP_TOKEN", SETUP_TOKEN),
            ("AUTH_OPAQUE_SETUP", &opaque),
            (
                "AUTH_ENCRYPTION_KEY",
                "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8",
            ),
        ]);
        let config = AppConfig::parse(&env).expect("a valid config");
        let identity = Identity::start(pool.clone(), &config.identity).await;
        let app = assemble(AppDependencies {
            adapters: Adapters::create(&setup(&config)).expect("the clients"),
            identity: identity.expect("rsauth"),
            config,
            db: pool.clone(),
            shutdown: CancellationToken::new(),
        });
        app.state.providers.register().await.expect("registered");
        app.state.providers.refresh().await;
        let losses = Arc::<Losses>::default();
        let router = app
            .router
            .layer(from_fn_with_state(Arc::clone(&losses), lose));
        tokio::spawn(async move { axum::serve(listener, router).await });
        Self {
            address,
            pool,
            losses,
        }
    }

    /// Loses the `number`th of the next requests about encryption, or its answer.
    pub fn lose(&self, number: usize, is_answer: bool) {
        self.losses.count.store(0, Ordering::SeqCst);
        let (before, after) = if is_answer { (0, number) } else { (number, 0) };
        self.losses.before.store(before, Ordering::SeqCst);
        self.losses.after.store(after, Ordering::SeqCst);
    }

    /// Answers requests for `path` (or only those of one method, as in `POST /api`) with `body` until [`tell_the_truth`](Self::tell_the_truth).
    pub fn lie(&self, path: &str, status: StatusCode, body: Value) {
        let mut lies = self.losses.lies.lock().expect("the lock");
        lies.insert(path.to_owned(), (status, body));
    }

    pub fn tell_the_truth(&self) {
        self.losses.lies.lock().expect("the lock").clear();
    }

    /// The paths and bodies of all requests until now.
    pub fn got(&self) -> String {
        self.losses.got.lock().expect("the lock").clone()
    }

    /// How many requests came since [`lose`](Self::lose).
    pub fn count(&self) -> usize {
        self.losses.count.load(Ordering::SeqCst)
    }
}

/// The app of a person, with its folder.
pub struct App {
    pub device: Device,
    /// The address of its server.
    server: String,
    pub token: String,
    pub folder: Arc<TempDir>,
    pub secrets: Arc<dyn SecretStore>,
}

impl App {
    /// A new app that is connected to `server` and signed out.
    pub async fn new(server: &Server) -> Self {
        let app = Self::open(
            Arc::new(TempDir::new().expect("a folder")),
            Arc::new(MemoryStore::default()),
            server.address.clone(),
            String::new(),
        );
        let connect = json!({ "server": server.address });
        app.done(Method::PUT, "/app", connect).await;
        app
    }

    fn open(
        folder: Arc<TempDir>,
        secrets: Arc<dyn SecretStore>,
        server: String,
        token: String,
    ) -> Self {
        let device = Device::open(Options {
            folder: folder.path().join("app"),
            name: "Copilot for Tests",
            secrets: Arc::clone(&secrets),
            reader: Arc::new(Pages),
        });
        Self {
            device: device.expect("the app opens"),
            server,
            token,
            folder,
            secrets,
        }
    }

    /// The same app after it was closed and started again.
    pub fn restart(self) -> Self {
        let Self {
            server,
            token,
            folder,
            secrets,
            device,
        } = self;
        drop(device);
        Self::open(folder, secrets, server, token)
    }

    /// Makes the first account.
    pub async fn register(mut self) -> Self {
        let (client, request) = Registration::start(PASSWORD).expect("a registration");
        let body = json!({ "username": "alice", "registrationRequest": encode(&request) });
        let start = "/api/auth/opaque/register/start";
        let started = self.done(Method::POST, start, body).await;
        let response = decode(started["registrationResponse"].as_str().expect("an answer"));
        let registered = client
            .finish(PASSWORD, &response.expect("base64url"))
            .expect("a record");
        let body = json!({
            "registration": started["registration"],
            "displayName": "Alice",
            "setupToken": SETUP_TOKEN,
            "registrationRecord": encode(&registered.upload),
        });
        let finish = "/api/auth/opaque/register/finish";
        let session = self.done(Method::POST, finish, body).await;
        self.token = session["token"].as_str().expect("a token").to_owned();
        self
    }

    /// Signs in, which gives the export key of the password too.
    pub async fn sign_in(&mut self) -> String {
        let (client, request) = Login::start(PASSWORD).expect("a sign-in");
        let body = json!({ "username": "alice", "credentialRequest": encode(&request) });
        let started = self
            .done(Method::POST, "/api/auth/opaque/login/start", body)
            .await;
        let response = decode(started["credentialResponse"].as_str().expect("an answer"));
        let signed = client
            .finish(PASSWORD, &response.expect("base64url"))
            .expect("the password");
        let proof = bind_to_server(&self.server, &encode(&signed.session_key));
        let body = json!({
            "login": started["login"],
            "credentialFinalization": encode(&signed.finalization),
            "serverProof": proof,
        });
        let session = self
            .done(Method::POST, "/api/auth/opaque/login/finish", body)
            .await;
        self.token = session["token"].as_str().expect("a token").to_owned();
        encode(&signed.export_key[..])
    }

    pub async fn send(&self, method: Method, path: &str, kind: &str, body: Bytes) -> Response {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::CONTENT_TYPE, kind);
        if !self.token.is_empty() {
            request = request.header(header::AUTHORIZATION, format!("Bearer {}", self.token));
        }
        let request = request.body(body).expect("a request");
        self.device.handle(request).await
    }

    pub async fn ask(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        let body = if body.is_null() {
            Bytes::new()
        } else {
            Bytes::from(body.to_string())
        };
        let response = self.send(method, path, "application/json", body).await;
        let status = response.status();
        let body = read(response).await;
        let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
        (status, body)
    }

    /// The `data` of an answer that has to be a success.
    pub async fn done(&self, method: Method, path: &str, body: Value) -> Value {
        let (status, mut answer) = self.ask(method.clone(), path, body).await;
        assert!(status.is_success(), "{method} {path}: {status} {answer}");
        match answer.get_mut("data") {
            Some(data) => data.take(),
            None => answer,
        }
    }

    pub async fn get(&self, path: &str) -> Value {
        self.done(Method::GET, path, Value::Null).await
    }

    pub async fn state(&self) -> Value {
        let (_, mut answer) = self.ask(Method::GET, "/app/encryption", Value::Null).await;
        answer["data"]["state"].take()
    }

    /// Waits until the encryption of the account is in `state`, and everything was sent.
    pub async fn wait(&self, state: &str) {
        let mut last = Value::Null;
        for _ in 0..400 {
            let (_, answer) = self.ask(Method::GET, "/app/encryption", Value::Null).await;
            last = answer;
            let data = &last["data"];
            if data["state"] == state && data["unsent"] == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never {state}: {last}");
    }
}

pub async fn read(response: Response<Body>) -> Bytes {
    let body = to_bytes(response.into_body(), usize::MAX).await;
    body.expect("the whole body")
}
