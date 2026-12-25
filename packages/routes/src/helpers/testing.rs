//! Helpers for colocated route tests: the app on a lazy pool and rsauth's in-memory fakes,
//! so route tests need no Postgres.

use std::convert::Infallible;
use std::future::ready;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use copilot_core::{
    Audience, Connections, Environment, FileLimits, LogLevel, NetworkScope, NewProvider, Preset,
    PrivateNetwork, Provider,
};
use copilot_database::{DbConfig, DbPool, DbSsl};
use copilot_security::SecretKey;
use futures_util::{StreamExt, stream};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

use crate::config::{AppConfig, Features, Providers};
use crate::helpers::auth::Identity;
use crate::helpers::auth::testing::{
    Registering, SETUP_TOKEN, SigningIn, config as identity_config, identity,
};
use crate::helpers::bootstrap::{setup, state};
use crate::helpers::services::Adapters;
use crate::{App, AppDependencies, assemble, create_app};

/// Local config whose database is unreachable (port 1), so readiness reports `down`.
pub fn config() -> AppConfig {
    AppConfig {
        environment: Environment::Local,
        host: "127.0.0.1".to_owned(),
        port: 3000,
        log_level: LogLevel::Error,
        cors_allowed_origins: Vec::new(),
        db: DbConfig {
            host: "127.0.0.1".to_owned(),
            port: 1,
            database: "test".to_owned(),
            username: "postgres".to_owned(),
            password: "postgres".to_owned(),
            ssl: DbSsl::Disabled,
            pool_max: 1,
            connection_timeout: Duration::from_millis(500),
        },
        providers: Providers::default(),
        secret_key: SecretKey::new(&[7; 32]),
        private_network: PrivateNetwork::Admins,
        files: FileLimits::default(),
        web_dir: None,
        public_url: None,
        client_metadata: true,
        stdio_enabled: false,
        stdio_dir: None,
        features: Features::default(),
        identity: identity_config(),
    }
}

/// The app on `db` with `config`, rsauth on fakes, and the unavailable adapters.
pub async fn app_with(config: AppConfig, db: DbPool) -> Router {
    app_on_identity(config, db, identity().await)
}

/// The app with a given rsauth (for example one started on a migrated test database).
pub fn app_on_identity(config: AppConfig, db: DbPool, identity: Identity) -> Router {
    create_app(AppDependencies {
        config,
        db,
        identity,
        adapters: Adapters::unavailable(),
        shutdown: CancellationToken::new(),
    })
}

/// The OpenAPI document of every route.
pub async fn document() -> Value {
    let identity = identity().await;
    let config = config();
    let state = state(AppDependencies {
        db: copilot_database::create_pool(&config.db),
        config,
        identity: identity.clone(),
        adapters: Adapters::unavailable(),
        shutdown: CancellationToken::new(),
    });
    let mut router = crate::routes::router(&identity, &state);
    serde_json::to_value(router.to_openapi()).expect("the document is JSON")
}

pub async fn app() -> Router {
    let config = config();
    let db = copilot_database::create_pool(&config.db);
    app_with(config, db).await
}

/// The app on an existing pool, for `#[sqlx::test]` tests that get a throwaway database.
pub async fn app_on(db: DbPool) -> Router {
    app_with(config(), db).await
}

/// The whole app on a throwaway database (`#[sqlx::test]`): migrated, rsauth on Postgres, and
/// the real provider and MCP adapters on the hardened clients.
pub async fn live_app(db: DbPool) -> Router {
    live_app_with(db, config()).await
}

/// [`live_app`] with another config (for example smaller file limits).
pub async fn live_app_with(db: DbPool, config: AppConfig) -> Router {
    live(db, config).await.router
}

/// [`live_app`] with its shared state, for tests that drain the runs or recover a restart. Each
/// call is a new process on the same database: its own run registry and shutdown token. The
/// models of the config's connections are read once, as at startup.
pub async fn live(db: DbPool, config: AppConfig) -> App {
    let adapters = Adapters::create(&setup(&config)).expect("the outbound clients build");
    live_with(db, config, adapters).await
}

/// [`live`] with these adapters, and the vector tables when the config has an embedding model.
pub async fn live_with(db: DbPool, config: AppConfig, adapters: Adapters) -> App {
    copilot_database::operations::migrate::run(&db)
        .await
        .expect("migrated");
    let identity = Identity::start(db.clone(), &identity_config())
        .await
        .expect("rsauth on Postgres");
    #[cfg(feature = "rag")]
    if config.providers.embedding.is_some() {
        let made = copilot_database::operations::migrate::vectors(&db).await;
        assert!(made.expect("migrated"), "the test server has pgvector");
    }
    let app = assemble(AppDependencies {
        config,
        db,
        identity,
        adapters,
        shutdown: CancellationToken::new(),
    });
    app.state.providers.register().await.expect("registered");
    app.state.providers.refresh().await;
    app
}

pub struct TestResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Value,
}

pub async fn send(app: Router, request: Request<Body>) -> TestResponse {
    let (status, headers, bytes) = read(app, request).await;
    TestResponse {
        status,
        headers,
        body: serde_json::from_slice(bytes.as_bytes()).unwrap_or(Value::Null),
    }
}

/// Sends a request of an account [`other_user`] made and signs out while only half of the body
/// arrived, which has to be refused. Answers with a new session.
pub async fn sign_out_during(app: &Router, username: &str, sent: Request<Body>) -> String {
    let logout = Request::post("/api/auth/logout")
        .header("authorization", sent.headers()["authorization"].clone())
        .body(Body::empty())
        .expect("a request");
    let (parts, body) = sent.into_parts();
    let mut first = body.collect().await.expect("a body").to_bytes();
    let rest = first.split_off(first.len() / 2);
    let signing_out = app.clone();
    let rest = async move {
        let signed_out = send(signing_out, logout).await;
        assert!(signed_out.status.is_success(), "{}", signed_out.body);
        Ok::<_, Infallible>(rest)
    };
    let body = stream::once(ready(Ok(first))).chain(stream::once(rest));
    let sent = Request::from_parts(parts, Body::from_stream(body));
    let refused = send(app.clone(), sent).await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED, "{}", refused.body);
    login(app, username).await
}

/// The status, headers, and whole body as text (an event stream ends when its run is done).
pub async fn read(app: Router, request: Request<Body>) -> (StatusCode, HeaderMap, String) {
    let response = app.oneshot(request).await.expect("infallible router");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let text = String::from_utf8(bytes.to_vec()).expect("a UTF-8 body");
    (status, headers, text)
}

/// A server-sent event stream read one event at a time; dropping it disconnects.
pub struct Events {
    body: axum::body::BodyDataStream,
    buffer: String,
}

impl Events {
    /// The `data` of the next event, `None` once the stream ended. Fails after 10 seconds.
    pub async fn next(&mut self) -> Option<Value> {
        loop {
            if let Some(end) = self.buffer.find("\n\n") {
                let frame: String = self.buffer.drain(..end + 2).collect();
                let data: Vec<&str> = frame
                    .lines()
                    .filter_map(|line| line.strip_prefix("data: "))
                    .collect();
                if data.is_empty() {
                    continue; // a keep-alive comment
                }
                return Some(serde_json::from_str(&data.join("\n")).expect("JSON event data"));
            }
            let chunk = tokio::time::timeout(Duration::from_secs(10), self.body.next())
                .await
                .expect("an event within 10 seconds")?
                .expect("a body chunk");
            self.buffer
                .push_str(std::str::from_utf8(&chunk).expect("UTF-8 events"));
        }
    }

    /// Events up to and including the first of type `kind`.
    pub async fn until(&mut self, kind: &str) -> Vec<Value> {
        let mut events = Vec::new();
        while let Some(event) = self.next().await {
            let found = event["type"] == kind;
            events.push(event);
            if found {
                return events;
            }
        }
        panic!("the stream ended before a {kind} event: {events:?}");
    }

    /// Every event left, up to the end of the stream.
    pub async fn rest(&mut self) -> Vec<Value> {
        let mut events = Vec::new();
        while let Some(event) = self.next().await {
            events.push(event);
        }
        events
    }
}

/// Sends `request` and opens its answer as an event stream (any other answer: the status and
/// the body read as JSON, in the `Err`).
pub async fn open(app: Router, request: Request<Body>) -> Result<Events, Box<TestResponse>> {
    let response = app.oneshot(request).await.expect("infallible router");
    let status = response.status();
    let headers = response.headers().clone();
    let is_stream = headers
        .get("content-type")
        .is_some_and(|value| value == "text/event-stream");
    if status == StatusCode::OK && is_stream {
        return Ok(Events {
            body: response.into_body().into_data_stream(),
            buffer: String::new(),
        });
    }
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    Err(Box::new(TestResponse {
        status,
        headers,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    }))
}

pub async fn get(app: Router, uri: &str) -> TestResponse {
    let request = Request::builder()
        .uri(uri)
        .body(Body::empty())
        .expect("request");
    send(app, request).await
}

/// A request with an optional bearer token and JSON body.
pub fn request(
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    match body {
        Some(body) => builder
            .header("content-type", "application/json")
            .body(Body::from(body.to_string())),
        None => builder.body(Body::empty()),
    }
    .expect("request")
}

/// Posts `body` to `uri`, expects `status`, and returns the answer's `data`.
async fn post(
    app: &Router,
    uri: &str,
    token: Option<&str>,
    body: Value,
    status: StatusCode,
) -> Value {
    let mut response = send(app.clone(), request(Method::POST, uri, token, Some(body))).await;
    assert_eq!(response.status, status, "{uri}: {}", response.body);
    response.body["data"].take()
}

fn field(data: &Value, name: &str) -> String {
    data[name].as_str().expect(name).to_owned()
}

/// Registers the first account (the administrator) through rsauth's routes and returns its
/// session token.
pub async fn register(app: &Router, username: &str) -> String {
    let (client, sent) = Registering::start("correct horse battery staple");
    let body = json!({ "username": username, "registrationRequest": sent });
    let uri = "/api/auth/opaque/register/start";
    let started = post(app, uri, None, body, StatusCode::OK).await;
    let body = json!({
        "registration": started["registration"],
        "displayName": username,
        "setupToken": SETUP_TOKEN,
        "registrationRecord": client.finish(&field(&started, "registrationResponse")),
    });
    let uri = "/api/auth/opaque/register/finish";
    let session = post(app, uri, None, body, StatusCode::CREATED).await;
    field(&session, "token")
}

const OTHER_PASSWORD: &str = "another horse battery staple";

/// A second account (role `user`), invited by the administrator whose token is `admin`, with the
/// password it set from its enrollment, and its session token.
pub async fn other_user(app: &Router, admin: &str, username: &str) -> String {
    let body = json!({ "username": username, "displayName": username, "role": "user" });
    let uri = "/api/admin/users/invite";
    let invited = post(app, uri, Some(admin), body, StatusCode::CREATED).await;

    let (client, sent) = Registering::start(OTHER_PASSWORD);
    let body = json!({ "enrollment": invited["enrollment"], "registrationRequest": sent });
    let uri = "/api/auth/opaque/enroll/start";
    let started = post(app, uri, None, body, StatusCode::OK).await;
    let body = json!({
        "registration": started["registration"],
        "registrationRecord": client.finish(&field(&started, "registrationResponse")),
    });
    let uri = "/api/auth/opaque/enroll/finish";
    post(app, uri, None, body, StatusCode::OK).await;
    login(app, username).await
}

/// A new session for an account [`other_user`] made.
pub async fn login(app: &Router, username: &str) -> String {
    let (client, sent) = SigningIn::start(OTHER_PASSWORD);
    let body = json!({ "username": username, "credentialRequest": sent });
    let uri = "/api/auth/opaque/login/start";
    let started = post(app, uri, None, body, StatusCode::OK).await;
    let (finalization, proof) = client.finish(&field(&started, "credentialResponse"));
    let body = json!({
        "login": started["login"],
        "credentialFinalization": finalization,
        "serverProof": proof,
    });
    let uri = "/api/auth/opaque/login/finish";
    let session = post(app, uri, None, body, StatusCode::OK).await;
    field(&session, "token")
}

/// A provider that lists the model `mock-1` (the chat completions route is the caller's).
pub async fn provider() -> wiremock::MockServer {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "object": "list",
            "data": [{ "id": "mock-1", "object": "model", "created": 1, "owned_by": "test" }],
        })))
        .mount(&server)
        .await;
    server
}

/// The connection `mock` for everyone, to a provider at `base_url` (ending in `/v1`).
pub fn mock(base_url: &str) -> NewProvider {
    NewProvider {
        name: Some("Mock".to_owned()),
        base_url: Some(base_url.to_owned()),
        ..NewProvider::new("mock", Preset::Custom)
    }
}

/// [`config`] with these connections. They reach loopback, as an operator's may.
pub fn config_with(connections: Vec<NewProvider>) -> AppConfig {
    let connections = connections
        .into_iter()
        .map(|input| Provider::define(input, NetworkScope::Private).expect("a connection"))
        .collect();
    let mut config = config();
    config.providers.connections = Connections::new(connections, None).expect("connections");
    config
}

/// [`live_app`] with the connection [`mock`] to `server`.
pub async fn app_for(db: DbPool, server: &wiremock::MockServer) -> Router {
    live_app_with(db, config_with(vec![mock(&format!("{}/v1", server.uri()))])).await
}

/// [`app_for`] with a `selected` connection: its models need a grant ([`granted_model`]).
pub async fn app_for_selected(db: DbPool, server: &wiremock::MockServer) -> Router {
    let connection = NewProvider {
        audience: Audience::Selected,
        ..mock(&format!("{}/v1", server.uri()))
    };
    live_app_with(db, config_with(vec![connection])).await
}

/// The id of the first model `token`'s user may use.
pub async fn model(app: &Router, token: &str) -> String {
    let models = send(
        app.clone(),
        request(Method::GET, "/api/models", Some(token), None),
    )
    .await;
    models.body["items"][0]["id"]
        .as_str()
        .expect("a model")
        .to_owned()
}

/// Grants the administrator whose token is `admin` the first model of the first connection
/// ([`app_for_selected`]); the model's id.
pub async fn granted_model(app: &Router, admin: &str) -> String {
    let call = async |method, uri: &str, body| {
        let response = send(app.clone(), request(method, uri, Some(admin), body)).await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.body);
        response.body
    };
    let me = call(Method::GET, "/api/auth/me", None).await;
    let providers = call(Method::GET, "/api/providers", None).await;
    let connection = &providers["items"][0];
    let model = connection["models"][0]["id"].as_str().expect("a model");
    let uri = format!(
        "/api/providers/{}/access",
        connection["id"].as_str().expect("an id")
    );
    let grants = json!({ "grants": [{ "userId": me["data"]["id"], "modelIds": [model] }] });
    call(Method::PUT, &uri, Some(grants)).await;
    model.to_owned()
}

/// A tool server of `user` written with SQL, without credentials or tools; its id. Its host is
/// under `.invalid`, so a turn that lists it fails at once and never reaches the network.
pub async fn tool_server(db: &DbPool, user: &str, slug: &str) -> String {
    let id = uuid::Uuid::now_v7();
    sqlx::query(
        "INSERT INTO tool_servers (created_at, updated_at, id, user_id, name, slug, url) \
         SELECT now(), now(), $1, id, 'Docs', $2, 'https://mcp.example.invalid' \
         FROM auth.users WHERE username = $3",
    )
    .bind(id)
    .bind(slug)
    .bind(user)
    .execute(db)
    .await
    .expect("tool server inserted");
    id.to_string()
}

/// A `multipart/form-data` request with one part per `(field, file name, bytes)`.
pub fn multipart(uri: &str, token: &str, parts: &[(&str, &str, &[u8])]) -> Request<Body> {
    const BOUNDARY: &str = "copilot-test-boundary";
    let mut body = Vec::new();
    for (field, file_name, bytes) in parts {
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{field}\"; \
                 filename=\"{file_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .header(
            "content-type",
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(Body::from(body))
        .expect("request")
}
