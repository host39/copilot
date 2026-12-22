//! HTTP adapter: builds the axum app from its dependencies.
//!
//! The one entrypoint is `src/bin/server.rs`, a long-running process (Copilot runs exactly one API
//! process per install). It gets its dependencies from [`helpers::bootstrap::ApiContext::create`],
//! the composition root. Route handlers never wire services themselves.
//!
//! Routing: `/health` and `/health/ready` at the root for probes; every other route under `/api`
//! (rsauth's `/api/auth/*` and `/api/admin/users*`, Copilot's routes behind its guard, and
//! in a `docs` build in `local`, `/api/doc` and `/api/ui`); with `WEB_DIR` set, the web bundle for any other `GET`.

pub mod config;
pub mod helpers;
pub mod routes;
pub mod wire;

use std::sync::Arc;

use axum::Router;
use axum::extract::Request;
use axum::middleware::from_fn;
use copilot_database::DbPool;
use copilot_middleware::{
    CorsOptions, catch_panics, cors, method_not_allowed, not_found, request_id, request_logger,
    security_headers,
};
use tokio_util::sync::CancellationToken;

pub use crate::config::{AppConfig, AppState};
use crate::helpers::auth::Identity;
use crate::helpers::bootstrap::{Adapters, wire};
use crate::helpers::gate::Gate;

pub struct AppDependencies {
    pub config: AppConfig,
    pub db: DbPool,
    pub identity: Identity,
    pub adapters: Adapters,
    pub shutdown: CancellationToken,
}

/// The app and the state its handlers share (the composition root recovers interrupted answers
/// and drains the run registry through it).
pub struct App {
    pub router: Router,
    pub state: AppState,
}

/// Builds the app: every service wired once, rsauth's routes and guard, Copilot's routes, the
/// OpenAPI document, and the web bundle.
pub fn create_app(dependencies: AppDependencies) -> Router {
    assemble(dependencies).router
}

/// [`create_app`], keeping the shared state.
pub fn assemble(dependencies: AppDependencies) -> App {
    let AppDependencies {
        config,
        db,
        identity,
        adapters,
        shutdown,
    } = dependencies;

    let cors_options = CorsOptions {
        allow_localhost: config.environment.is_local(),
        allowed_origins: config.cors_allowed_origins.clone(),
    };
    let web_dir = config.web_dir.clone();
    #[cfg(feature = "docs")]
    let local = config.environment.is_local();
    let gate = Gate::new(identity.vault());
    let state = wire(
        Arc::new(config),
        db,
        adapters,
        identity.directory(),
        gate.clone(),
        shutdown,
    );
    let shared = state.clone();

    let (router, openapi) = routes::router(&identity, gate).split_for_parts();
    #[cfg(feature = "docs")]
    let router = if local {
        router.merge(routes::docs::router(openapi))
    } else {
        router
    };
    #[cfg(not(feature = "docs"))]
    drop(openapi);
    let router = match web_dir {
        Some(dir) => {
            let files = routes::web::files(&dir);
            router.fallback(move |request: Request| routes::web::serve(files.clone(), request))
        }
        None => router.fallback(not_found),
    }
    .method_not_allowed_fallback(method_not_allowed);

    // `layer` wraps everything added before it, so the last layer is the outermost. The request
    // id runs outside rsauth's router and guard, so their error bodies echo it too.
    let router = router
        .layer(catch_panics())
        .layer(from_fn(security_headers))
        .layer(from_fn(request_logger))
        .layer(from_fn(request_id))
        .layer(cors(cors_options))
        .with_state(state);
    App {
        router,
        state: shared,
    }
}
