//! `/api/plugin-sources`, `/api/plugins`, and `/api/projects/{id}/plugins`: marketplaces, and
//! the plugins a user installs from them (`PluginService`).

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::{CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::response::{IntoResponse, Response};
use copilot_contracts::{
    DetailsResponse, ErrorResponse, InstallPluginRequest, ListResponse, NewPluginSourceRequest,
    PluginCatalog, PluginListing, PluginModule, PluginRef, PluginResponse, PluginReviewResponse,
    PluginSecret, PluginSourceResponse, PluginSummary, ProjectPluginRequest, ProjectPluginResponse,
    ReviewPluginRequest, UpdatePluginRequest, UpdatePluginSourceRequest, UpgradePluginRequest,
};
use copilot_core::{
    Catalog, Listed, Module, NewSource, Plugin, PluginChoice, PluginId, PluginReview,
    PluginService, PluginSource, PluginSourceId, ProjectId, ProjectPlugin, Repository,
    ToolServerId,
};
use copilot_middleware::{HttpError, JsonBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::caller::Caller;
use crate::routes::feature_off;
use crate::routes::path::{Id, PluginIds};
use crate::wire::convert::{ToCore, ToDto};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_sources, add_source))
        .routes(routes!(rename_source, delete_source))
        .routes(routes!(refresh_source))
        .routes(routes!(review))
        .routes(routes!(list, install))
        .routes(routes!(get, update, uninstall))
        .routes(routes!(review_upgrade, upgrade))
        .routes(routes!(get_module))
        .routes(routes!(of_project))
        .routes(routes!(choose))
}

fn service(state: &AppState) -> Result<&PluginService, HttpError> {
    state
        .plugins
        .as_deref()
        .ok_or_else(|| feature_off("Plugins"))
}

fn items<T, U>(rows: Vec<T>, response: impl Fn(T) -> U) -> Json<ListResponse<U>> {
    let items: Vec<U> = rows.into_iter().map(response).collect();
    Json(ListResponse {
        total: items.len() as u64,
        items,
    })
}

fn repository(link: PluginRef) -> Repository {
    Repository {
        url: link.url,
        revision: link.revision,
    }
}

fn link(repository: Repository) -> PluginRef {
    PluginRef {
        url: repository.url,
        revision: repository.revision,
    }
}

fn listing(listed: Listed) -> PluginListing {
    PluginListing {
        key: listed.key,
        kind: listed.kind.to_dto(),
        name: listed.name,
        description: listed.description,
        version: listed.version,
        location: listed.location,
        module: listed.module.map(module),
    }
}

fn module(module: Module) -> PluginModule {
    PluginModule {
        sha256: module.sha256,
        size: u32::try_from(module.size).unwrap_or(u32::MAX),
        hosts: module.hosts,
        address: module.address,
        secrets: module
            .secrets
            .into_iter()
            .map(|secret| PluginSecret {
                name: secret.name,
                label: secret.label,
                optional: secret.optional,
            })
            .collect(),
        tools: module.tools.iter().map(ToDto::to_dto).collect(),
    }
}

fn catalog(catalog: Catalog) -> PluginCatalog {
    PluginCatalog {
        repository: link(catalog.repository),
        name: catalog.name,
        plugins: catalog.plugins.into_iter().map(listing).collect(),
        errors: catalog.errors,
    }
}

fn source(source: PluginSource) -> PluginSourceResponse {
    PluginSourceResponse {
        id: source.id.uuid(),
        kind: source.kind.to_dto(),
        link: link(source.repository),
        name: source.name,
        catalogs: source.catalogs.into_iter().map(catalog).collect(),
        error: source.error,
        created_at: source.created_at,
        updated_at: source.updated_at,
    }
}

fn reviewed(review: PluginReview) -> PluginReviewResponse {
    PluginReviewResponse {
        repository: link(review.repository),
        plugin: listing(review.listed),
        content: review.content,
        digest: review.digest,
    }
}

fn summary(plugin: Plugin) -> PluginSummary {
    PluginSummary {
        id: plugin.id.uuid(),
        repository: link(plugin.repository),
        plugin: listing(plugin.listed),
        tool_server_id: plugin.tool_server_id.map(ToolServerId::uuid),
        enabled: plugin.enabled,
        created_at: plugin.created_at,
        updated_at: plugin.updated_at,
    }
}

fn in_project(entry: ProjectPlugin) -> ProjectPluginResponse {
    ProjectPluginResponse {
        choice: entry.choice,
        enabled: entry.enabled(),
        plugin: summary(entry.plugin),
    }
}

#[utoipa::path(
    get,
    path = "/plugin-sources",
    operation_id = "plugin_sources_list",
    tag = "plugins",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "The caller's marketplaces and repositories, oldest first", body = ListResponse<PluginSourceResponse>),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn list_sources(
    State(state): State<AppState>,
    Caller(caller): Caller,
) -> Result<Json<ListResponse<PluginSourceResponse>>, HttpError> {
    let sources = service(&state)?.sources(&caller).await?;
    Ok(items(sources, source))
}

#[utoipa::path(
    post,
    path = "/plugin-sources",
    operation_id = "plugin_sources_create",
    tag = "plugins",
    security(("bearerAuth" = [])),
    request_body = NewPluginSourceRequest,
    responses(
        (status = CREATED, description = "The source, read now", body = DetailsResponse<PluginSourceResponse>),
        (status = BAD_REQUEST, description = "A value is not valid", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "The file cannot be read (`PLUGIN_FETCH`)", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The caller has too many sources (`PLUGIN_LIMIT`), or the link already. The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn add_source(
    State(state): State<AppState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<NewPluginSourceRequest>,
) -> Result<(StatusCode, Json<DetailsResponse<PluginSourceResponse>>), HttpError> {
    let input = NewSource {
        kind: body.kind.to_core(),
        repository: repository(body.link),
        name: body.name,
    };
    let added = service(&state)?.add_source(&caller, input).await?;
    let body = DetailsResponse {
        data: source(added),
    };
    Ok((StatusCode::CREATED, Json(body)))
}

#[utoipa::path(
    patch,
    path = "/plugin-sources/{id}",
    operation_id = "plugin_sources_update",
    tag = "plugins",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The source's id")),
    request_body = UpdatePluginSourceRequest,
    responses(
        (status = OK, description = "The source", body = DetailsResponse<PluginSourceResponse>),
        (status = BAD_REQUEST, description = "A value is not valid", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such source", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn rename_source(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<UpdatePluginSourceRequest>,
) -> Result<Json<DetailsResponse<PluginSourceResponse>>, HttpError> {
    let renamed = service(&state)?
        .rename_source(&caller, PluginSourceId::new(id), &body.name)
        .await?;
    Ok(Json(DetailsResponse {
        data: source(renamed),
    }))
}

#[utoipa::path(
    delete,
    path = "/plugin-sources/{id}",
    operation_id = "plugin_sources_delete",
    tag = "plugins",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The source's id")),
    responses(
        (status = NO_CONTENT, description = "Removed. Installed plugins stay"),
        (status = NOT_FOUND, description = "The caller has no such source", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn delete_source(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    service(&state)?
        .delete_source(&caller, PluginSourceId::new(id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/plugin-sources/{id}/refresh",
    operation_id = "plugin_sources_refresh",
    tag = "plugins",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The source's id")),
    responses(
        (status = OK, description = "The source as its files are now; `error` when its own file could not be read", body = DetailsResponse<PluginSourceResponse>),
        (status = NOT_FOUND, description = "The caller has no such source", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn refresh_source(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<Json<DetailsResponse<PluginSourceResponse>>, HttpError> {
    let refreshed = service(&state)?
        .refresh_source(&caller, PluginSourceId::new(id))
        .await?;
    Ok(Json(DetailsResponse {
        data: source(refreshed),
    }))
}

#[utoipa::path(
    post,
    path = "/plugins/review",
    operation_id = "plugins_review",
    tag = "plugins",
    security(("bearerAuth" = [])),
    request_body = ReviewPluginRequest,
    responses(
        (status = OK, description = "Everything installing the plugin adds, read now. Nothing is installed", body = DetailsResponse<PluginReviewResponse>),
        (status = NOT_FOUND, description = "The source, or the plugin in it, does not exist", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "The file cannot be read (`PLUGIN_FETCH`)", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn review(
    State(state): State<AppState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<ReviewPluginRequest>,
) -> Result<Json<DetailsResponse<PluginReviewResponse>>, HttpError> {
    let choice = PluginChoice {
        source: PluginSourceId::new(body.source_id),
        repository: repository(body.repository),
        key: body.key,
    };
    let review = service(&state)?.review(&caller, &choice).await?;
    Ok(Json(DetailsResponse {
        data: reviewed(review),
    }))
}

#[utoipa::path(
    get,
    path = "/plugins",
    operation_id = "plugins_list",
    tag = "plugins",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "The caller's installed plugins, oldest first", body = ListResponse<PluginSummary>),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Caller(caller): Caller,
) -> Result<Json<ListResponse<PluginSummary>>, HttpError> {
    let plugins = service(&state)?.list(&caller).await?;
    Ok(items(plugins, summary))
}

#[utoipa::path(
    post,
    path = "/plugins",
    operation_id = "plugins_install",
    tag = "plugins",
    security(("bearerAuth" = [])),
    request_body = InstallPluginRequest,
    responses(
        (status = CREATED, description = "Installed", body = DetailsResponse<PluginSummary>),
        (status = NOT_FOUND, description = "The source, or the plugin in it, does not exist", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "The file cannot be read (`PLUGIN_FETCH`)", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The plugin is not what the caller reviewed (`PLUGIN_CHANGED`), is installed already, or is one too many (`PLUGIN_LIMIT`). The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn install(
    State(state): State<AppState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<InstallPluginRequest>,
) -> Result<(StatusCode, Json<DetailsResponse<PluginSummary>>), HttpError> {
    let choice = PluginChoice {
        source: PluginSourceId::new(body.source_id),
        repository: repository(body.repository),
        key: body.key,
    };
    let installed = service(&state)?
        .install(&caller, &choice, &body.digest)
        .await?;
    let body = DetailsResponse {
        data: summary(installed),
    };
    Ok((StatusCode::CREATED, Json(body)))
}

#[utoipa::path(
    get,
    path = "/plugins/{id}",
    operation_id = "plugins_get",
    tag = "plugins",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The plugin's id")),
    responses(
        (status = OK, description = "The plugin with its text", body = DetailsResponse<PluginResponse>),
        (status = NOT_FOUND, description = "The caller has no such plugin", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<Json<DetailsResponse<PluginResponse>>, HttpError> {
    let plugin = service(&state)?.get(&caller, PluginId::new(id)).await?;
    Ok(Json(DetailsResponse {
        data: PluginResponse {
            digest: plugin.digest(),
            content: plugin.content.clone(),
            plugin: summary(plugin),
        },
    }))
}

#[utoipa::path(
    patch,
    path = "/plugins/{id}",
    operation_id = "plugins_update",
    tag = "plugins",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The plugin's id")),
    request_body = UpdatePluginRequest,
    responses(
        (status = OK, description = "The plugin", body = DetailsResponse<PluginSummary>),
        (status = NOT_FOUND, description = "The caller has no such plugin", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "An `mcp` or a `wasm` plugin has its tool server's switches. The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<UpdatePluginRequest>,
) -> Result<Json<DetailsResponse<PluginSummary>>, HttpError> {
    let plugin = service(&state)?
        .set_enabled(&caller, PluginId::new(id), body.enabled)
        .await?;
    Ok(Json(DetailsResponse {
        data: summary(plugin),
    }))
}

#[utoipa::path(
    delete,
    path = "/plugins/{id}",
    operation_id = "plugins_uninstall",
    tag = "plugins",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The plugin's id")),
    responses(
        (status = NO_CONTENT, description = "Removed, with the tool server of an `mcp` or a `wasm` plugin"),
        (status = NOT_FOUND, description = "The caller has no such plugin", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn uninstall(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    service(&state)?
        .uninstall(&caller, PluginId::new(id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/plugins/{id}/module",
    operation_id = "plugins_get_module",
    tag = "plugins",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The plugin's id")),
    responses(
        (status = OK, description = "The WebAssembly module the caller reviewed. The device compares its SHA-256 with the one the user allowed there", content_type = "application/wasm"),
        (status = BAD_REQUEST, description = "The plugin has no module, or its repository has another file by now", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such plugin", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "The file cannot be read (`PLUGIN_FETCH`)", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn get_module(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<Response, HttpError> {
    let _slot = state.downloads.acquire(caller.user_id).await;
    let file = service(&state)?.module(&caller, PluginId::new(id)).await?;
    let headers = [
        (CONTENT_TYPE, "application/wasm"),
        (X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    Ok((headers, file).into_response())
}

#[utoipa::path(
    get,
    path = "/plugins/{id}/upgrade",
    operation_id = "plugins_review_upgrade",
    tag = "plugins",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The plugin's id")),
    responses(
        (status = OK, description = "The plugin as its repository has it now. The same digest means nothing is new", body = DetailsResponse<PluginReviewResponse>),
        (status = NOT_FOUND, description = "The caller has no such plugin", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "The file cannot be read (`PLUGIN_FETCH`)", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The plugin has another type now (`PLUGIN_CHANGED`). The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn review_upgrade(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<Json<DetailsResponse<PluginReviewResponse>>, HttpError> {
    let review = service(&state)?
        .review_update(&caller, PluginId::new(id))
        .await?;
    Ok(Json(DetailsResponse {
        data: reviewed(review),
    }))
}

#[utoipa::path(
    post,
    path = "/plugins/{id}/upgrade",
    operation_id = "plugins_upgrade",
    tag = "plugins",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The plugin's id")),
    request_body = UpgradePluginRequest,
    responses(
        (status = OK, description = "Replaced by the reviewed version", body = DetailsResponse<PluginSummary>),
        (status = NOT_FOUND, description = "The caller has no such plugin", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "The file cannot be read (`PLUGIN_FETCH`)", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The plugin is not what the caller reviewed (`PLUGIN_CHANGED`). The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn upgrade(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<UpgradePluginRequest>,
) -> Result<Json<DetailsResponse<PluginSummary>>, HttpError> {
    let plugin = service(&state)?
        .update(&caller, PluginId::new(id), &body.digest)
        .await?;
    Ok(Json(DetailsResponse {
        data: summary(plugin),
    }))
}

#[utoipa::path(
    get,
    path = "/projects/{id}/plugins",
    operation_id = "projects_list_plugins",
    tag = "plugins",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The project's id")),
    responses(
        (status = OK, description = "The caller's plugins with the project's choices", body = ListResponse<ProjectPluginResponse>),
        (status = NOT_FOUND, description = "The caller has no such project or plugin", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn of_project(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<Json<ListResponse<ProjectPluginResponse>>, HttpError> {
    let plugins = service(&state)?
        .of_project(&caller, ProjectId::new(id))
        .await?;
    Ok(items(plugins, in_project))
}

#[utoipa::path(
    put,
    path = "/projects/{id}/plugins/{pluginId}",
    operation_id = "projects_choose_plugin",
    tag = "plugins",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The project's id"), ("pluginId" = Uuid, Path, description = "The plugin's id")),
    request_body = ProjectPluginRequest,
    responses(
        (status = OK, description = "The caller's plugins with the project's choices", body = ListResponse<ProjectPluginResponse>),
        (status = NOT_FOUND, description = "The caller has no such project or plugin", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "An `mcp` or a `wasm` plugin has its tool server's switches. The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn choose(
    State(state): State<AppState>,
    Caller(caller): Caller,
    ids: PluginIds,
    JsonBody(body): JsonBody<ProjectPluginRequest>,
) -> Result<Json<ListResponse<ProjectPluginResponse>>, HttpError> {
    let (project, plugin) = (ProjectId::new(ids.project), PluginId::new(ids.plugin));
    let plugins = service(&state)?
        .choose(&caller, project, plugin, body.choice)
        .await?;
    Ok(items(plugins, in_project))
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};
    use copilot_database::DbPool;
    use serde_json::{Value, json};
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use crate::helpers::testing::{live_app, other_user, register, request, send};

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn plugins_are_installed_as_reviewed_and_are_their_owners(pool: DbPool) {
        let app = live_app(pool).await;
        let alice = register(&app, "alice").await;
        let bob = other_user(&app, &alice, "bob").await;
        let call = async |method: Method, path: &str, token: &str, body: Option<Value>| {
            send(app.clone(), request(method, path, Some(token), body)).await
        };
        let files = MockServer::start().await;
        let serve = async |file: &str, body: String| {
            let answer = ResponseTemplate::new(200).set_body_string(body);
            let mock = Mock::given(path(file)).respond_with(answer);
            mock.mount(&files).await;
        };
        let manifest = json!({ "schemaVersion": 1, "name": "Acme", "plugins": [
            { "id": "notes", "type": "skill", "name": "notes", "description": "Takes notes",
              "path": "notes.md" },
        ]});
        serve("/copilot-plugins.json", manifest.to_string()).await;
        serve("/notes.md", "Take notes.".to_owned()).await;

        let link = json!({ "url": files.uri() });
        let body = Some(json!({ "kind": "repository", "link": link }));
        let added = call(Method::POST, "/api/plugin-sources", &alice, body).await;
        assert_eq!(added.status, StatusCode::CREATED, "{}", added.body);
        let source = &added.body["data"];
        let catalog = &source["catalogs"][0];
        assert_eq!(catalog["plugins"][0]["type"], "skill");
        let choice = json!({ "sourceId": source["id"], "repository": catalog["repository"],
            "key": "notes" });
        let foreign = call(
            Method::POST,
            "/api/plugins/review",
            &bob,
            Some(choice.clone()),
        )
        .await;
        assert_eq!(foreign.status, StatusCode::NOT_FOUND);
        let review = call(
            Method::POST,
            "/api/plugins/review",
            &alice,
            Some(choice.clone()),
        )
        .await;
        assert_eq!(review.body["data"]["content"], "Take notes.");

        let mut install = choice;
        install["digest"] = json!("something else");
        let refused = call(Method::POST, "/api/plugins", &alice, Some(install.clone())).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(refused.body["code"], "PLUGIN_CHANGED");
        install["digest"] = review.body["data"]["digest"].clone();
        let installed = call(Method::POST, "/api/plugins", &alice, Some(install)).await;
        assert_eq!(installed.status, StatusCode::CREATED, "{}", installed.body);
        let plugin = format!(
            "/api/plugins/{}",
            installed.body["data"]["id"].as_str().unwrap()
        );

        for method in [Method::GET, Method::DELETE] {
            let foreign = call(method, &plugin, &bob, None).await;
            assert_eq!(foreign.status, StatusCode::NOT_FOUND);
        }
        let upgrade = call(Method::GET, &format!("{plugin}/upgrade"), &alice, None).await;
        let shown = call(Method::GET, &plugin, &alice, None).await;
        assert_eq!(shown.body["data"]["digest"], upgrade.body["data"]["digest"]);

        let body = Some(json!({ "name": "Health" }));
        let project = call(Method::POST, "/api/projects", &alice, body).await;
        let project = project.body["data"]["id"].as_str().unwrap().to_owned();
        let plugins = format!("/api/projects/{project}/plugins");
        let one = plugin.replace("/api", &format!("/api/projects/{project}"));
        let off = Some(json!({ "choice": false }));
        let foreign = call(Method::PUT, &one, &bob, off.clone()).await;
        assert_eq!(foreign.status, StatusCode::NOT_FOUND);
        let chosen = call(Method::PUT, &one, &alice, off).await;
        assert_eq!(chosen.body["items"][0]["enabled"], false);
        let listed = call(Method::GET, &plugins, &alice, None).await;
        assert_eq!(listed.body, chosen.body);

        let gone = call(Method::DELETE, &plugin, &alice, None).await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT);
        let list = call(Method::GET, "/api/plugins", &alice, None).await;
        assert_eq!(list.body["total"], 0);
    }
}
