//! The sharing rules across the services: who sees, uses, and changes a shared connection or
//! tool server, whose rights it runs on, and whose credentials it carries.

use std::collections::BTreeMap;
use std::sync::Arc;

use url::Url;

use crate::domains::access::{
    Access, AccessService, Audience, CredentialMode, Owners, ProviderAccess, ServerAccess,
    UserGrants,
};
use crate::domains::chat::{ChatRepositories, ChatService, NewChat, TurnInput};
use crate::domains::provider::{
    ModelQuery, ModelService, ModelUpdate, NewProvider, Preset, ProviderKind, ProviderService,
    ProviderUpdate,
};
use crate::domains::tool::{
    AuthMode, CredentialChange, NewToolServer, ServerOverride, SignIn, SignInConfig, ToolSelection,
    ToolServerRepository, ToolServerUpdate, ToolService,
};
use crate::ports::secret_cipher::SecretCipher;
use crate::ports::tool_auth::SIGN_IN_REQUIRED;
use crate::shared::actor::Actor;
use crate::shared::errors::DomainError;
use crate::shared::ids::{ModelId, ProviderId, ToolServerId};
use crate::shared::net::{NetworkScope, PrivateNetwork};
use crate::testing::{
    FakeCipher, FixedClock, MemoryStore, ScriptedAuth, ScriptedGateway, ScriptedToolHost, actor,
    admin, remote_model, remote_tool,
};

struct Fixture {
    access: AccessService,
    providers: ProviderService,
    models: ModelService,
    tools: ToolService,
    chats: ChatService,
    gateway: Arc<ScriptedGateway>,
    host: Arc<ScriptedToolHost>,
    cipher: Arc<FakeCipher>,
    store: Arc<MemoryStore>,
    /// The administrator who shares.
    owner: Actor,
    /// Another administrator.
    other: Actor,
    /// A plain user the items are granted to.
    viewer: Actor,
    /// A plain user nothing is granted to.
    stranger: Actor,
}

fn fixture() -> Fixture {
    let clock = Arc::new(FixedClock::default());
    let store = Arc::new(MemoryStore::new(clock.clone()));
    let gateway = Arc::new(ScriptedGateway::new());
    let host = Arc::new(ScriptedToolHost::new());
    let cipher = Arc::new(FakeCipher::new());
    let network = PrivateNetwork::Admins;
    let owners = Owners::new(store.clone());
    let config = SignInConfig {
        callback: Url::parse("https://copilot.example.com/api/oauth/callback").unwrap(),
        client_metadata: None,
    };
    let tools = ToolService::new(
        store.clone(),
        host.clone(),
        cipher.clone(),
        clock.clone(),
        network,
    )
    .with_sign_in(Arc::new(ScriptedAuth::new()), store.clone(), config)
    .with_owners(owners.clone());
    let (owner, other, viewer, stranger) = (admin(), admin(), actor(), actor());
    for account in [owner, other, viewer, stranger] {
        store.add_user(&account);
    }
    Fixture {
        access: AccessService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            owners.clone(),
        ),
        providers: ProviderService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            gateway.clone(),
            cipher.clone(),
            clock.clone(),
            network,
        )
        .with_owners(owners.clone()),
        models: ModelService::new(store.clone(), store.clone(), store.clone(), clock.clone())
            .with_owners(owners.clone()),
        chats: ChatService::new(
            ChatRepositories::shared(store.clone()),
            tools.clone(),
            cipher.clone(),
            clock.clone(),
            network,
        )
        .with_owners(owners),
        tools,
        gateway,
        host,
        cipher,
        store,
        owner,
        other,
        viewer,
        stranger,
    }
}

/// A connection of `caller` with the models `ids`, all enabled.
async fn connection(f: &Fixture, caller: &Actor, ids: &[&str]) -> (ProviderId, Vec<ModelId>) {
    let provider = f
        .providers
        .create(
            caller,
            NewProvider {
                kind: ProviderKind::OpenAi,
                preset: Preset::Custom,
                api: Some(crate::domains::provider::OpenAiApi::ChatCompletions),
                name: "Gateway".to_owned(),
                // Administrators may name a private address (ALLOW_PRIVATE_NETWORK=admins).
                base_url: Some(if caller.is_admin {
                    "http://10.0.0.5:4000/v1".to_owned()
                } else {
                    "https://gateway.example.com/v1".to_owned()
                }),
                api_key: Some("sk-shared".to_owned()),
                headers: Default::default(),
                tags: vec!["team-a".to_owned()],
            },
        )
        .await
        .unwrap();
    f.gateway
        .push_models(ids.iter().map(|id| remote_model(id)).collect());
    f.providers.refresh(caller, provider.id()).await.unwrap();
    let mut models: Vec<ModelId> = f
        .models
        .list(caller, ModelQuery::provider(provider.id()))
        .await
        .unwrap()
        .iter()
        .map(|view| view.model.id())
        .collect();
    models.sort();
    (provider.id(), models)
}

/// The owner's connection with two models, shared with selected users, the first model granted
/// to the viewer.
async fn shared(f: &Fixture) -> (ProviderId, Vec<ModelId>) {
    let (provider, models) = connection(f, &f.owner, &["alpha", "beta"]).await;
    f.access
        .set_provider(
            &f.owner,
            provider,
            ProviderAccess {
                audience: Some(Audience::Selected),
                grants: vec![(f.viewer.user_id, models[0])],
            },
        )
        .await
        .unwrap();
    (provider, models)
}

async fn picker(f: &Fixture, caller: &Actor) -> Vec<ModelId> {
    let mut ids: Vec<ModelId> = f
        .models
        .list(caller, ModelQuery::picker())
        .await
        .unwrap()
        .iter()
        .map(|view| view.model.id())
        .collect();
    ids.sort();
    ids
}

fn forbidden(error: &DomainError) -> bool {
    matches!(error, DomainError::Forbidden { .. })
}

fn field(error: &DomainError) -> Option<&str> {
    match error {
        DomainError::Validation { field, .. } => field.as_deref(),
        _ => None,
    }
}

fn missing(error: &DomainError) -> bool {
    matches!(error, DomainError::EntityNotFound { .. })
}

#[tokio::test]
async fn only_administrators_share_and_grant() {
    let f = fixture();
    let (provider, models) = connection(&f, &f.viewer, &["alpha"]).await;
    let error = f
        .access
        .set_provider(
            &f.viewer,
            provider,
            ProviderAccess {
                audience: Some(Audience::Everyone),
                grants: Vec::new(),
            },
        )
        .await
        .unwrap_err();
    assert!(forbidden(&error), "{error:?}");
    let error = f
        .access
        .set_user(
            &f.viewer,
            f.stranger.user_id,
            UserGrants {
                models,
                servers: Vec::new(),
            },
        )
        .await
        .unwrap_err();
    assert!(forbidden(&error), "{error:?}");
    // An administrator cannot share another user's personal connection: it does not exist for
    // them.
    let error = f.access.provider(&f.owner, provider).await.unwrap_err();
    assert!(missing(&error), "{error:?}");
}

#[tokio::test]
async fn viewers_see_and_use_exactly_their_granted_models() {
    let f = fixture();
    let (provider, models) = shared(&f).await;

    assert_eq!(picker(&f, &f.viewer).await, [models[0]]);
    assert!(picker(&f, &f.stranger).await.is_empty());
    let mine = f.providers.shared_with(&f.viewer).await.unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].0.id(), provider);
    assert_eq!(
        mine[0].1.iter().map(|model| model.id()).collect::<Vec<_>>(),
        [models[0]]
    );
    assert!(
        f.providers
            .shared_with(&f.stranger)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        f.providers.list(&f.viewer).await.unwrap().is_empty(),
        "a viewer manages no shared connection"
    );

    // The settings, and every change, are the administrators'.
    for error in [
        f.providers.get(&f.viewer, provider).await.unwrap_err(),
        f.providers
            .update(&f.viewer, provider, ProviderUpdate::default())
            .await
            .unwrap_err(),
        f.providers.delete(&f.viewer, provider).await.unwrap_err(),
        f.providers.refresh(&f.viewer, provider).await.unwrap_err(),
        f.access.provider(&f.viewer, provider).await.unwrap_err(),
        f.models
            .update(
                &f.viewer,
                models[0],
                ModelUpdate {
                    enabled: Some(false),
                    ..ModelUpdate::default()
                },
            )
            .await
            .unwrap_err(),
    ] {
        assert!(forbidden(&error), "{error:?}");
    }
    // Without a grant it does not exist.
    for error in [
        f.providers.get(&f.stranger, provider).await.unwrap_err(),
        f.providers
            .update(&f.stranger, provider, ProviderUpdate::default())
            .await
            .unwrap_err(),
        f.models.get(&f.stranger, models[0]).await.unwrap_err(),
        f.models.get(&f.viewer, models[1]).await.unwrap_err(),
    ] {
        assert!(missing(&error), "{error:?}");
    }

    // The viewer chats with the granted model; a revoke takes it away like a deleted model.
    let chat = f
        .chats
        .create(
            &f.viewer,
            NewChat {
                model_id: Some(models[0]),
                ..NewChat::default()
            },
        )
        .await
        .unwrap();
    let turn = f.chats.prepare(&f.viewer, chat.id(), send()).await.unwrap();
    assert_eq!(turn.model.id(), models[0]);
    assert_eq!(
        turn.target.tags.to_vec(),
        ["team-a"],
        "the connection's default tags"
    );
    f.access
        .set_user(&f.owner, f.viewer.user_id, UserGrants::default())
        .await
        .unwrap();
    assert!(picker(&f, &f.viewer).await.is_empty());
    let error = f
        .chats
        .prepare(&f.viewer, chat.id(), send())
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "Choose a model for this chat.");

    // Everyone: every user, granted or not, gets every enabled model.
    f.access
        .set_provider(
            &f.owner,
            provider,
            ProviderAccess {
                audience: Some(Audience::Everyone),
                grants: Vec::new(),
            },
        )
        .await
        .unwrap();
    assert_eq!(picker(&f, &f.stranger).await, models);
    assert_eq!(picker(&f, &f.viewer).await, models);
}

fn send() -> TurnInput {
    TurnInput::Send {
        text: "Hello".to_owned(),
        file_ids: Vec::new(),
        edit_from: None,
    }
}

#[tokio::test]
async fn a_disabled_model_is_unavailable_to_everyone() {
    let f = fixture();
    let (_, models) = shared(&f).await;
    f.models
        .update(
            &f.owner,
            models[0],
            ModelUpdate {
                enabled: Some(false),
                ..ModelUpdate::default()
            },
        )
        .await
        .unwrap();
    assert!(picker(&f, &f.viewer).await.is_empty());
    assert!(f.providers.shared_with(&f.viewer).await.unwrap().is_empty());
}

#[tokio::test]
async fn every_administrator_manages_a_shared_connection() {
    let f = fixture();
    let (provider, models) = shared(&f).await;
    let listed: Vec<ProviderId> = f
        .providers
        .list(&f.other)
        .await
        .unwrap()
        .iter()
        .map(|provider| provider.id())
        .collect();
    assert_eq!(listed, [provider]);
    let details = f.providers.get(&f.other, provider).await.unwrap();
    assert_eq!(details.access, Access::Admin);
    assert_eq!(
        f.providers.get(&f.owner, provider).await.unwrap().access,
        Access::Owner
    );
    let renamed = f
        .providers
        .update(
            &f.other,
            provider,
            ProviderUpdate {
                name: Some("Team gateway".to_owned()),
                ..ProviderUpdate::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(renamed.name(), "Team gateway");
    assert_eq!(
        renamed.user_id(),
        f.owner.user_id,
        "an active owner keeps the connection"
    );
    let all = f
        .models
        .list(&f.other, ModelQuery::provider(provider))
        .await
        .unwrap();
    assert_eq!(all.len(), 2, "managers see every model");
    let access = f.access.provider(&f.other, provider).await.unwrap();
    assert_eq!(access.grants, [(f.viewer.user_id, models[0])]);
    f.access
        .set_provider(&f.other, provider, ProviderAccess::default())
        .await
        .unwrap();
    assert!(picker(&f, &f.viewer).await.is_empty(), "unshared");
    assert!(
        f.providers.list(&f.other).await.unwrap().is_empty(),
        "unshared, it is the owner's personal connection again"
    );
}

#[tokio::test]
async fn a_demoted_owners_connection_waits_for_another_administrator() {
    let f = fixture();
    let (provider, models) = shared(&f).await;
    // The owner loses the administrator role.
    let demoted = Actor::user(f.owner.user_id);
    f.store.add_user(&demoted);
    assert!(picker(&f, &f.viewer).await.is_empty());
    let chat = f
        .chats
        .create(
            &f.viewer,
            NewChat {
                model_id: Some(models[0]),
                ..NewChat::default()
            },
        )
        .await
        .unwrap();
    let error = f
        .chats
        .prepare(&f.viewer, chat.id(), send())
        .await
        .unwrap_err();
    assert_eq!(error.code(), crate::domains::chat::MODEL_UNAVAILABLE);
    // Nor can the demoted owner change it any more.
    let error = f
        .providers
        .update(&demoted, provider, ProviderUpdate::default())
        .await
        .unwrap_err();
    assert!(forbidden(&error), "{error:?}");

    // Another administrator saves it and takes it over, with its key sealed for them.
    let taken = f
        .providers
        .update(&f.other, provider, ProviderUpdate::default())
        .await
        .unwrap();
    assert_eq!(taken.user_id(), f.other.user_id);
    let details = f.providers.get(&f.other, provider).await.unwrap();
    assert_eq!(details.key, crate::domains::provider::KeyState::Set);
    assert_eq!(picker(&f, &f.viewer).await, [models[0]]);
    let turn = f.chats.prepare(&f.viewer, chat.id(), send()).await.unwrap();
    assert_eq!(
        turn.target
            .provider
            .api_key
            .as_ref()
            .and_then(|key| key.text()),
        Some("sk-shared")
    );
}

#[tokio::test]
async fn shared_connections_run_on_an_administrators_network_scope() {
    let f = fixture();
    let (_, models) = shared(&f).await;
    let chat = f
        .chats
        .create(
            &f.viewer,
            NewChat {
                model_id: Some(models[0]),
                ..NewChat::default()
            },
        )
        .await
        .unwrap();
    let turn = f.chats.prepare(&f.viewer, chat.id(), send()).await.unwrap();
    // ALLOW_PRIVATE_NETWORK=admins: the private address an administrator set is reachable for
    // the viewer's answers too.
    assert_eq!(turn.target.provider.network, NetworkScope::Private);
    let error = f
        .providers
        .create(
            &f.viewer,
            NewProvider {
                kind: ProviderKind::OpenAi,
                preset: Preset::Custom,
                api: None,
                name: "Mine".to_owned(),
                base_url: Some("http://10.0.0.6/v1".to_owned()),
                api_key: None,
                headers: Default::default(),
                tags: Vec::new(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(
        field(&error),
        Some("baseUrl"),
        "a viewer's own connection stays public"
    );
}

/// The owner's Streamable HTTP server with a bearer token, tested, shared with everyone.
async fn server(f: &Fixture, credentials: CredentialMode, auth: AuthMode) -> ToolServerId {
    let mut input = NewToolServer {
        name: "Docs".to_owned(),
        url: "https://mcp.example.com/mcp".to_owned(),
        ..NewToolServer::default()
    };
    if auth == AuthMode::Headers {
        input.bearer = Some("owner-token".to_owned());
    } else {
        input.auth = Some(auth);
    }
    let server = f.tools.create(&f.owner, input).await.unwrap();
    f.host.push_tools(vec![remote_tool("search")]);
    if auth != AuthMode::OAuth {
        f.tools.test(&f.owner, server.id()).await.unwrap();
    }
    f.access
        .set_server(
            &f.owner,
            server.id(),
            ServerAccess {
                audience: Some(Audience::Selected),
                credentials,
                users: vec![f.viewer.user_id],
            },
        )
        .await
        .unwrap();
    server.id()
}

fn bearer(f: &Fixture, endpoint: &crate::ports::tool_host::ToolEndpoint) -> Option<String> {
    let _ = f;
    endpoint
        .headers
        .as_ref()
        .and_then(|secret| secret.text())
        .map(str::to_owned)
}

#[tokio::test]
async fn per_user_credentials_never_cross_users() {
    let f = fixture();
    let id = server(&f, CredentialMode::PerUser, AuthMode::Headers).await;
    let owner_view = f.tools.get(&f.owner, id).await.unwrap();
    assert_eq!(
        owner_view.server.headers_sealed(),
        None,
        "per user: none of its own"
    );
    assert!(owner_view.server.headers_per_user());

    let viewer = f
        .tools
        .set_own_credentials(
            &f.viewer,
            id,
            CredentialChange::Set {
                bearer: Some("viewer-token".to_owned()),
                headers: BTreeMap::new(),
            },
        )
        .await
        .unwrap();
    let endpoint = f.tools.endpoint(&f.viewer, &viewer).unwrap();
    assert!(bearer(&f, &endpoint).is_some_and(|headers| headers.contains("viewer-token")));

    // Nobody else's view holds the viewer's token, not even the owner's.
    let owner = f.tools.shared_one(&f.owner, id).await.unwrap();
    assert_eq!(owner.own_headers(), None);
    let endpoint = f.tools.endpoint(&f.owner, &owner).unwrap();
    assert_eq!(bearer(&f, &endpoint), None);
    // The viewer's seal opens for the viewer only.
    let sealed = viewer.own_headers().unwrap();
    let theirs = owner.own_headers_context().unwrap();
    assert!(f.cipher.open(sealed, &theirs).is_err());

    // A stranger cannot store credentials for a server not granted to them.
    let error = f
        .tools
        .set_own_credentials(
            &f.stranger,
            id,
            CredentialChange::Set {
                bearer: Some("x".to_owned()),
                headers: BTreeMap::new(),
            },
        )
        .await
        .unwrap_err();
    assert!(missing(&error), "{error:?}");
    // Settings never take a bearer token for every user while it is per user.
    let error = f
        .tools
        .update(
            &f.owner,
            id,
            ToolServerUpdate {
                credentials: Some(CredentialChange::Set {
                    bearer: Some("for-everyone".to_owned()),
                    headers: BTreeMap::new(),
                }),
                ..ToolServerUpdate::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(field(&error), Some("credentials"));
}

#[tokio::test]
async fn shared_credentials_serve_every_granted_user() {
    let f = fixture();
    let id = server(&f, CredentialMode::Shared, AuthMode::Headers).await;
    let viewer = f.tools.shared_one(&f.viewer, id).await.unwrap();
    let endpoint = f.tools.endpoint(&f.viewer, &viewer).unwrap();
    assert!(bearer(&f, &endpoint).is_some_and(|headers| headers.contains("owner-token")));
    let error = f
        .tools
        .set_own_credentials(
            &f.viewer,
            id,
            CredentialChange::Set {
                bearer: Some("mine".to_owned()),
                headers: BTreeMap::new(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(field(&error), Some("credentials"));
}

#[tokio::test]
async fn oauth_sign_ins_are_per_user() {
    let f = fixture();
    let id = server(&f, CredentialMode::PerUser, AuthMode::OAuth).await;
    let viewer = f.tools.shared_one(&f.viewer, id).await.unwrap();
    let error = f.tools.endpoint(&f.viewer, &viewer).unwrap_err();
    assert_eq!(
        error.code(),
        SIGN_IN_REQUIRED,
        "no sign-in of their own yet"
    );

    // The viewer's own sign-in, sealed for them.
    let session = crate::domains::tool::Session {
        issuer: "https://auth.example.com".to_owned(),
        token_endpoint: Url::parse("https://auth.example.com/token").unwrap(),
        client: crate::ports::tool_auth::OAuthClient {
            id: "client".to_owned(),
            secret: None,
            auth: crate::ports::tool_auth::ClientAuth::None,
        },
        resource: "https://mcp.example.com/mcp".to_owned(),
        scope: None,
        access: crate::shared::secret::Secret::new("viewer-access"),
        refresh: None,
    };
    let sealed = f
        .cipher
        .seal(&session.to_json(), &viewer.sign_in_context())
        .unwrap();
    let url = viewer.url().unwrap().clone();
    assert!(
        ToolServerRepository::save_sign_in(
            f.store.as_ref(),
            f.viewer.user_id,
            id,
            &url,
            Some(&SignIn {
                sealed,
                expires_at: None,
                refreshable: false,
            }),
            None,
        )
        .await
        .unwrap()
    );
    let viewer = f.tools.shared_one(&f.viewer, id).await.unwrap();
    let endpoint = f.tools.endpoint(&f.viewer, &viewer).unwrap();
    let tokens = endpoint.tokens.expect("the viewer's own tokens");
    assert_eq!(
        tokens.0.current().await.unwrap().text(),
        Some("viewer-access")
    );
    // The owner's sign-in is not the viewer's.
    let owner = f.tools.shared_one(&f.owner, id).await.unwrap();
    assert_eq!(
        f.tools.endpoint(&f.owner, &owner).unwrap_err().code(),
        SIGN_IN_REQUIRED
    );
}

#[tokio::test]
async fn viewers_use_shared_tool_servers_and_never_change_them() {
    let f = fixture();
    let id = server(&f, CredentialMode::Shared, AuthMode::Headers).await;
    for error in [
        f.tools.get(&f.viewer, id).await.unwrap_err(),
        f.tools
            .update(&f.viewer, id, ToolServerUpdate::default())
            .await
            .unwrap_err(),
        f.tools.delete(&f.viewer, id).await.unwrap_err(),
        f.tools.test(&f.viewer, id).await.unwrap_err(),
        f.access.server(&f.viewer, id).await.unwrap_err(),
    ] {
        assert!(forbidden(&error), "{error:?}");
    }
    for error in [
        f.tools.get(&f.stranger, id).await.unwrap_err(),
        f.tools.shared_one(&f.stranger, id).await.unwrap_err(),
    ] {
        assert!(missing(&error), "{error:?}");
    }
    assert_eq!(
        f.tools.get(&f.other, id).await.unwrap().access,
        Access::Admin
    );

    let selection = ToolSelection {
        project: Vec::new(),
        overrides: vec![ServerOverride {
            server_id: id,
            enabled: true,
        }],
    };
    let tools = f
        .tools
        .effective_tools(&f.viewer, &selection)
        .await
        .unwrap();
    assert_eq!(tools.tools.len(), 1, "the owner's tool list and modes");
    // Revoked, its selection is ignored as if it were deleted.
    f.access
        .set_server(
            &f.owner,
            id,
            ServerAccess {
                audience: Some(Audience::Selected),
                credentials: CredentialMode::Shared,
                users: Vec::new(),
            },
        )
        .await
        .unwrap();
    let tools = f
        .tools
        .effective_tools(&f.viewer, &selection)
        .await
        .unwrap();
    assert!(tools.tools.is_empty() && tools.unavailable.is_empty());
    // A demoted owner's server serves nobody else until another administrator saves it.
    f.access
        .set_server(
            &f.owner,
            id,
            ServerAccess {
                audience: Some(Audience::Everyone),
                credentials: CredentialMode::Shared,
                users: Vec::new(),
            },
        )
        .await
        .unwrap();
    f.store.add_user(&Actor::user(f.owner.user_id));
    let tools = f
        .tools
        .effective_tools(&f.viewer, &selection)
        .await
        .unwrap();
    assert!(tools.tools.is_empty());
    assert_eq!(tools.unavailable.len(), 1);
    let taken = f
        .tools
        .update(&f.other, id, ToolServerUpdate::default())
        .await
        .unwrap();
    assert_eq!(taken.user_id(), f.other.user_id);
    let viewer = f.tools.shared_one(&f.viewer, id).await.unwrap();
    let endpoint = f.tools.endpoint(&f.viewer, &viewer).unwrap();
    assert!(
        bearer(&f, &endpoint).is_some_and(|headers| headers.contains("owner-token")),
        "its token, sealed again for the new owner, still opens"
    );
}

#[tokio::test]
async fn every_administrator_keeps_credentials_of_their_own() {
    let f = fixture();
    // Shared with the viewer only: the other administrator manages it without a grant.
    let id = server(&f, CredentialMode::PerUser, AuthMode::Headers).await;
    let theirs = f
        .tools
        .set_own_credentials(
            &f.other,
            id,
            CredentialChange::Set {
                bearer: Some("other-admin-token".to_owned()),
                headers: BTreeMap::new(),
            },
        )
        .await
        .unwrap();
    assert!(theirs.own_headers().is_some());
    let endpoint = f.tools.endpoint(&f.other, &theirs).unwrap();
    assert!(bearer(&f, &endpoint).is_some_and(|headers| headers.contains("other-admin-token")));
    let viewer = f.tools.shared_one(&f.viewer, id).await.unwrap();
    assert_eq!(viewer.own_headers(), None, "never the administrator's");

    // Settings never take a bearer token for every user while users enter their own, also when
    // the same update picks the headers mode.
    let error = f
        .tools
        .update(
            &f.other,
            id,
            ToolServerUpdate {
                auth: Some(AuthMode::Headers),
                credentials: Some(CredentialChange::Set {
                    bearer: Some("for-everyone".to_owned()),
                    headers: BTreeMap::new(),
                }),
                ..ToolServerUpdate::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(field(&error), Some("credentials"));
    let kept = f
        .tools
        .update(
            &f.other,
            id,
            ToolServerUpdate {
                auth: Some(AuthMode::Headers),
                ..ToolServerUpdate::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        kept.auth(),
        AuthMode::Headers,
        "no headers of its own needed"
    );
}

#[tokio::test]
async fn deleting_a_shared_connection_counts_and_pauses_every_users_rows() {
    let f = fixture();
    let (provider, models) = shared(&f).await;
    let viewer_chat = f
        .chats
        .create(
            &f.viewer,
            NewChat {
                model_id: Some(models[0]),
                ..NewChat::default()
            },
        )
        .await
        .unwrap();
    let details = f.providers.get(&f.owner, provider).await.unwrap();
    assert_eq!(details.usage.chats, 1, "the viewer's chat counts");
    f.providers.delete(&f.other, provider).await.unwrap();
    assert_eq!(
        f.chats
            .get(&f.viewer, viewer_chat.id())
            .await
            .unwrap()
            .model_id(),
        None
    );
}
