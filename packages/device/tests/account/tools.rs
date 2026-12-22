//! A tool server with a sign-in. Its refresh tokens work once.

use std::sync::{Arc, Mutex};

use axum::extract::{Form, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use url::Url;

#[derive(Clone)]
pub struct Tools {
    pub address: String,
    issued: Arc<Mutex<Issued>>,
}

#[derive(Default)]
struct Issued {
    /// The number in the only access and refresh token that work.
    current: usize,
    refreshes: usize,
    revoked: bool,
}

#[derive(serde::Deserialize)]
struct TokenForm {
    grant_type: String,
    refresh_token: Option<String>,
}

impl Tools {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let address = listener.local_addr().expect("an address");
        let tools = Self {
            address: format!("http://{address}"),
            issued: Arc::default(),
        };
        let router = Router::new()
            .route("/mcp", post(mcp))
            .route("/resource", get(resource))
            .route("/.well-known/oauth-authorization-server", get(metadata))
            .route(
                "/register",
                post(|| async { (StatusCode::CREATED, Json(json!({ "client_id": "app" }))) }),
            )
            .route("/token", post(token))
            .with_state(tools.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        tools
    }

    /// The access token stops working before its time.
    pub fn revoke(&self) {
        self.issued.lock().expect("issued").revoked = true;
    }

    pub fn refreshes(&self) -> usize {
        self.issued.lock().expect("issued").refreshes
    }

    /// Where the browser goes after the person agreed on the page at `url`.
    pub fn agree(&self, url: &str) -> Url {
        let url = Url::parse(url).expect("an address");
        let value = |name: &str| {
            let mut pairs = url.query_pairs();
            let found = pairs.find(|(key, _)| key == name);
            found.expect("a parameter").1.into_owned()
        };
        let mut back = Url::parse(&value("redirect_uri")).expect("an address");
        back.query_pairs_mut()
            .append_pair("state", &value("state"))
            .append_pair("code", "the-code")
            .append_pair("iss", &self.address);
        back
    }
}

async fn resource(State(tools): State<Tools>) -> Json<Value> {
    Json(json!({
        "resource": format!("{}/mcp", tools.address),
        "authorization_servers": [tools.address],
    }))
}

async fn metadata(State(Tools { address, .. }): State<Tools>) -> Json<Value> {
    Json(json!({
        "issuer": address,
        "authorization_endpoint": format!("{address}/authorize"),
        "token_endpoint": format!("{address}/token"),
        "registration_endpoint": format!("{address}/register"),
        "code_challenge_methods_supported": ["S256"],
        "authorization_response_iss_parameter_supported": true,
    }))
}

async fn token(State(tools): State<Tools>, Form(form): Form<TokenForm>) -> Response {
    let mut issued = tools.issued.lock().expect("issued");
    if form.grant_type == "refresh_token" {
        if form.refresh_token != Some(format!("refresh-{}", issued.current)) {
            let error = json!({ "error": "invalid_grant" });
            return (StatusCode::BAD_REQUEST, Json(error)).into_response();
        }
        issued.refreshes += 1;
    }
    issued.current += 1;
    issued.revoked = false;
    let number = issued.current;
    Json(json!({
        "access_token": format!("access-{number}"), "token_type": "Bearer", "expires_in": 3600,
        "refresh_token": format!("refresh-{number}"),
    }))
    .into_response()
}

async fn mcp(
    State(tools): State<Tools>,
    headers: HeaderMap,
    Json(message): Json<Value>,
) -> Response {
    let is_known = {
        let issued = tools.issued.lock().expect("issued");
        let current = format!("Bearer access-{}", issued.current);
        let given = headers.get("authorization").map(|value| value.as_bytes());
        !issued.revoked && given == Some(current.as_bytes())
    };
    if !is_known {
        let challenge = format!("Bearer resource_metadata=\"{}/resource\"", tools.address);
        return (StatusCode::UNAUTHORIZED, [("www-authenticate", challenge)]).into_response();
    }
    let Some(id) = message.get("id") else {
        return StatusCode::ACCEPTED.into_response();
    };
    let result = match message["method"].as_str() {
        Some("initialize") => json!({
            "protocolVersion": "2025-06-18",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "tickets", "version": "1" },
        }),
        Some("tools/list") => json!({
            "tools": [{ "name": "search", "inputSchema": { "type": "object" } }],
        }),
        _ => {
            let error = json!({ "code": -32601, "message": "Method not found" });
            return Json(json!({ "jsonrpc": "2.0", "id": id, "error": error })).into_response();
        }
    };
    Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
}
