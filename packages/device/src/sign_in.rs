//! Where the browser comes back to after signing in to a tool server from an encrypted account: an
//! address of this device (RFC 8252, 7.3), open only while a sign-in is on its way.
//!
//! The server's own callback cannot be used, because the server must not see the tokens. No code
//! has to be typed as in `packages/routes/src/routes/oauth.rs`: only this device knows the
//! `state`, so a link that somebody else sends ends as expired here. Another program on the
//! device that takes the port first gets a code that is useless without the PKCE verifier.

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, REFERRER_POLICY};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use copilot_core::{
    Actor, Callback, DomainError, DomainResult, SIGN_IN_FLOW_SECS, Secret, SignInConfig,
    SignInOutcome, SignInResult, ToolService,
};
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use url::Url;

/// Registered clients name their address, also those a person registered by hand, so it is the
/// same on every device and at every start.
const PORT: u16 = 47_823;
const PATH: &str = "/oauth/callback";
/// How long the last page may take to reach the browser.
const FAREWELL: Duration = Duration::from_secs(2);
const POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'";

pub fn config() -> DomainResult<SignInConfig> {
    let callback = Url::parse(&format!("http://{}:{PORT}{PATH}", Ipv4Addr::LOCALHOST))
        .map_err(|error| DomainError::internal("device.sign-in.address.invalid", error))?;
    Ok(SignInConfig {
        callback,
        // Such a document would have to be on the web.
        client_metadata: None,
    })
}

pub struct SignIns {
    tools: Arc<ToolService>,
    owner: Actor,
    listener: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Clone)]
struct Arrival {
    tools: Arc<ToolService>,
    owner: Actor,
    done: CancellationToken,
}

impl SignIns {
    pub fn new(tools: Arc<ToolService>, owner: Actor) -> Self {
        Self {
            tools,
            owner,
            listener: Mutex::default(),
        }
    }

    /// Listens until a sign-in has come back or would have expired.
    pub async fn expect(&self) -> DomainResult<()> {
        let mut current = self.listener.lock().await;
        if let Some(before) = current.take() {
            before.abort();
            let _ = before.await;
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)).await;
        let listener = listener.map_err(|error| {
            tracing::warn!(error = %error, "device.sign-in.listen.failed");
            DomainError::business_rule(
                format!(
                    "Copilot cannot wait for the sign-in, because another program uses port {PORT} of this device. Close it and try again."
                ),
                "SIGN_IN_PORT",
            )
        })?;
        let arrival = Arrival {
            tools: Arc::clone(&self.tools),
            owner: self.owner,
            done: CancellationToken::new(),
        };
        *current = Some(tokio::spawn(listen(listener, arrival)));
        Ok(())
    }
}

impl Drop for SignIns {
    fn drop(&mut self) {
        if let Some(listener) = self.listener.get_mut().take() {
            listener.abort();
        }
    }
}

async fn listen(listener: TcpListener, arrival: Arrival) {
    let done = arrival.done.clone();
    let router = Router::new()
        .route(PATH, get(untagged))
        .route(&format!("{PATH}/{{tag}}"), get(tagged))
        .with_state(arrival);
    let serve = axum::serve(listener, router)
        .with_graceful_shutdown(done.clone().cancelled_owned())
        .into_future();
    let ended = async {
        let lifetime = Duration::from_secs(SIGN_IN_FLOW_SECS.unsigned_abs());
        let _ = tokio::time::timeout(lifetime, done.cancelled()).await;
        tokio::time::sleep(FAREWELL).await;
    };
    tokio::select! {
        result = serve => {
            if let Err(error) = result {
                tracing::warn!(error = %error, "device.sign-in.serve.failed");
            }
        }
        () = ended => {}
    }
}

async fn untagged(State(arrival): State<Arrival>, RawQuery(query): RawQuery) -> Response {
    arrival.finish(None, query).await
}

async fn tagged(
    State(arrival): State<Arrival>,
    Path(tag): Path<String>,
    RawQuery(query): RawQuery,
) -> Response {
    arrival.finish(Some(&tag), query).await
}

impl Arrival {
    async fn finish(&self, tag: Option<&str>, query: Option<String>) -> Response {
        let callback = Callback::parse(tag, query.as_deref().unwrap_or_default());
        let outcome = self.tools.complete(&callback).await;
        // Anything on this device can ask for this page. Only the real return ends the wait.
        if outcome.server_id.is_some() {
            self.done.cancel();
        }
        page(self.confirmed(outcome).await)
    }

    async fn confirmed(&self, outcome: SignInOutcome) -> SignInResult {
        let code = outcome.confirmation.as_ref().and_then(Secret::text);
        let (Some(server), Some(code)) = (outcome.server_id, code) else {
            return outcome.result;
        };
        match self.tools.confirm(&self.owner, server, code).await {
            Ok(_) => SignInResult::SignedIn,
            Err(error) => {
                tracing::warn!(server = %server, error = %error, "device.sign-in.confirm.failed");
                SignInResult::Failed
            }
        }
    }
}

fn page(result: SignInResult) -> Response {
    let (status, title, text) = match result {
        SignInResult::SignedIn => (
            StatusCode::OK,
            "Signed In",
            "Copilot is signed in to the tool server. You can close this page and go back to Copilot.",
        ),
        SignInResult::Denied => (
            StatusCode::OK,
            "Sign-In Cancelled",
            "The sign-in page did not grant access. Start again in Copilot to try once more.",
        ),
        SignInResult::Expired => (
            StatusCode::BAD_REQUEST,
            "Sign-In Expired",
            "This sign-in took too long or was used already. Start it again in Copilot.",
        ),
        SignInResult::Confirm | SignInResult::Failed => (
            StatusCode::BAD_REQUEST,
            "Sign-In Failed",
            "The sign-in did not finish. Start it again in Copilot.",
        ),
    };
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\"><title>{title} · Copilot</title>\
         <style>:root{{color-scheme:light dark}}\
         body{{font:1rem/1.5 system-ui,sans-serif;max-width:28rem;margin:20vh auto;padding:0 1.5rem}}\
         h1{{font-size:1.5rem}}</style></head>\
         <body><h1>{title}</h1><p>{text}</p></body></html>"
    );
    let headers = [
        (CACHE_CONTROL, "no-store"),
        (REFERRER_POLICY, "no-referrer"),
        (CONTENT_SECURITY_POLICY, POLICY),
    ];
    (status, headers, Html(html)).into_response()
}
