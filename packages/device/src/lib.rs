//! What the Linux and Android apps do outside their window
//! ([ADR-013](../../../docs/adr/013-encrypted-accounts.md)).
//!
//! The window shows the web app, and every request of it comes to [`Device::handle`]. Requests
//! under `/app` are answered here. For an encrypted account that is unlocked, those with the
//! person's own data are answered by Copilot's routes on the encrypted database of this device.
//! All others go to the server the person connected to.

mod connections;
mod encryption;
mod error;
mod local;
mod profile;
mod remote;
mod routes;
mod secrets;
mod sign_in;
pub mod store;

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{Request, Response};
use copilot_core::{BoxError, DocumentReader, SystemClock};
use copilot_middleware::{method_not_allowed, not_found};
use tokio::sync::RwLock;
use tower::ServiceExt;

use crate::encryption::Encryption;
pub use crate::error::DeviceError;
use crate::profile::{JsonFile, Profile, private_folder};
use crate::remote::Remote;
pub use crate::secrets::{MemoryStore, SecretStore};

/// A new vault format needs a separate folder and keyring entries even if the server reuses IDs.
const ACCOUNTS: &str = "accounts-v2";

/// What the app that runs this is.
#[derive(Clone)]
pub struct Options {
    /// The app's own folder. Nobody else may read it.
    pub folder: PathBuf,
    /// How the app names itself to the server.
    pub name: &'static str,
    /// Where the key of an encrypted account stays between two starts.
    pub secrets: Arc<dyn SecretStore>,
    /// Reads documents, in a process of its own.
    pub reader: Arc<dyn DocumentReader>,
}

#[derive(Clone)]
pub struct Device {
    state: Arc<State>,
    routes: Router,
}

struct State {
    remote: Arc<Remote>,
    encryption: Arc<Encryption>,
    file: JsonFile<Profile>,
    profile: RwLock<Profile>,
}

impl Device {
    pub fn open(options: Options) -> Result<Self, BoxError> {
        let accounts = options.folder.join(ACCOUNTS);
        private_folder(&options.folder)?;
        private_folder(&accounts)?;
        let file = JsonFile::new(options.folder.join("app.json"));
        let remote = Arc::new(Remote::new(options.name)?);
        let clock = Arc::new(SystemClock);
        let (secrets, reader) = (options.secrets, options.reader);
        let encryption = Encryption::new(Arc::clone(&remote), secrets, reader, accounts, clock);
        let state = Arc::new(State {
            remote,
            encryption: Arc::new(encryption),
            profile: RwLock::new(file.read()?),
            file,
        });
        let routes = Router::new()
            .nest("/app", routes::router())
            .method_not_allowed_fallback(method_not_allowed)
            .fallback(not_found)
            .with_state(Arc::clone(&state));
        Ok(Self { state, routes })
    }

    /// Answers a request of the window. The body of the answer may be a stream that goes on.
    pub async fn handle(&self, request: Request<Bytes>) -> Response<Body> {
        let path = request.uri().path();
        if path == "/app" || path.starts_with("/app/") {
            let Ok(response) = self.routes.clone().oneshot(request.map(Body::from)).await;
            return response;
        }
        self.state.answer(request).await
    }
}
