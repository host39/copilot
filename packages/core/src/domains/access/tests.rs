//! The sharing rules across the services: who sees, uses, and changes a shared connection or
//! tool server, whose rights it runs on, and whose credentials it carries.

use std::collections::BTreeMap;
use std::sync::Arc;

use url::Url;

use crate::domains::access::{
    Access, AccessService, Audience, CredentialMode, Owners, ServerAccess, UserGrants,
};
use crate::domains::chat::{ChatRepositories, ChatService, NewChat, TurnInput};
use crate::domains::provider::{
    Connections, ModelService, NewProvider, OpenAiApi, Preset, ProviderService,
};
use crate::domains::tool::{
    AuthMode, CredentialChange, NewToolServer, ServerOverride, SignIn, SignInConfig, ToolSelection,
    ToolServerRepository, ToolServerUpdate, ToolService,
};
use crate::ports::secret_cipher::SecretCipher;
use crate::ports::tool_auth::SIGN_IN_REQUIRED;
use crate::shared::actor::Actor;
use crate::shared::errors::DomainError;
use crate::shared::ids::{ChatId, ModelId, ProviderId, ToolServerId};
use crate::shared::net::PrivateNetwork;
use crate::testing::{
    FakeCipher, FixedClock, MemoryStore, ScriptedAuth, ScriptedGateway, ScriptedToolHost, actor,
    admin, connect, define, remote_model, remote_tool,
};

struct Fixture {
    access: AccessService,
    providers: ProviderService,
    models: ModelService,
    tools: ToolService,
    chats: ChatService,
    connections: Connections,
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
    let gateway = |key: &str, audience: Audience| {
        define(NewProvider {
            api: Some(OpenAiApi::ChatCompletions),
            base_url: Some("http://10.0.0.5:4000/v1".to_owned()),
            api_key: Some("sk-shared".to_owned()),
            tags: vec!["team-a".to_owned()],
            audience,
            ..NewProvider::new(key, Preset::Custom)
        })
    };
    let connections = Connections::new(
        vec![
            gateway("open", Audience::Everyone),
            gateway("team", Audience::Selected),
        ],
        None,
    )
    .unwrap();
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
            connections.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            owners,
        ),
        providers: ProviderService::new(
            store.clone(),
            store.clone(),
            Arc::new(ScriptedGateway::new()),
            clock.clone(),
            connections.clone(),
        ),
        models: ModelService::new(store.clone(), connections.clone()),
        chats: ChatService::new(
            ChatRepositories::shared(store.clone()),
            tools.clone(),
            clock,
            connections.clone(),
        ),
        tools,
        connections,
        host,
        cipher,
        store,
        owner,
        other,
        viewer,
        stranger,
    }
}

/// The connection for selected users with two models, the first granted to the viewer.
async fn shared(f: &Fixture) -> (ProviderId, Vec<ModelId>) {
    let listed = [remote_model("alpha"), remote_model("beta")];
    let (provider, models) = connect(&f.store, &f.connections, "team", &listed).await;
    f.access
        .set_provider(&f.owner, provider, vec![(f.viewer.user_id, models[0])])
        .await
        .unwrap();
    (provider, models)
}

/// A new chat of the viewer on `model`.
async fn chat_on(f: &Fixture, model: ModelId) -> ChatId {
    let input = NewChat {
        model_id: Some(model),
        ..NewChat::default()
    };
    f.chats.create(&f.viewer, input).await.unwrap().id()
}

async fn picker(f: &Fixture, caller: &Actor) -> Vec<ModelId> {
    let mut ids: Vec<ModelId> = f
        .models
        .list(caller)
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
async fn only_administrators_grant_and_manage() {
    let f = fixture();
    let (provider, models) = shared(&f).await;
    let grants = UserGrants {
        models: models.clone(),
        servers: Vec::new(),
    };
    for error in [
        f.access
            .set_provider(&f.viewer, provider, Vec::new())
            .await
            .unwrap_err(),
        f.access
            .set_user(&f.viewer, f.stranger.user_id, grants)
            .await
            .unwrap_err(),
        f.access.provider(&f.viewer, provider).await.unwrap_err(),
        f.providers.list(&f.viewer).await.unwrap_err(),
    ] {
        assert!(forbidden(&error), "{error:?}");
    }
    let access = f.access.provider(&f.other, provider).await.unwrap();
    assert_eq!(access.audience, Audience::Selected);
    assert_eq!(access.grants, [(f.viewer.user_id, models[0])]);
    let listed = f.providers.list(&f.other).await.unwrap();
    assert_eq!(listed.len(), 2, "every administrator sees every connection");
}

#[tokio::test]
async fn users_use_exactly_their_granted_models() {
    let f = fixture();
    let (provider, models) = shared(&f).await;
    assert_eq!(picker(&f, &f.viewer).await, [models[0]]);
    assert!(picker(&f, &f.stranger).await.is_empty());
    assert!(
        picker(&f, &f.owner).await.is_empty(),
        "administrators need a grant too"
    );
    for error in [
        f.models.get(&f.stranger, models[0]).await.unwrap_err(),
        f.models.get(&f.viewer, models[1]).await.unwrap_err(),
    ] {
        assert!(missing(&error), "{error:?}");
    }

    let chat = chat_on(&f, models[0]).await;
    let turn = f.chats.prepare(&f.viewer, chat, send()).await.unwrap();
    assert_eq!(turn.model.id(), models[0]);
    assert_eq!(turn.target.tags.to_vec(), ["team-a"], "the default tags");

    // A revoke takes the model away like a deleted one.
    f.access
        .set_provider(&f.owner, provider, Vec::new())
        .await
        .unwrap();
    assert!(picker(&f, &f.viewer).await.is_empty());
    let error = f.chats.prepare(&f.viewer, chat, send()).await.unwrap_err();
    assert_eq!(error.to_string(), "Choose a model for this chat.");
}

#[tokio::test]
async fn everyone_uses_an_open_connection_without_grants() {
    let f = fixture();
    let listed = [remote_model("alpha")];
    let (provider, models) = connect(&f.store, &f.connections, "open", &listed).await;
    for user in [&f.owner, &f.viewer, &f.stranger] {
        assert_eq!(picker(&f, user).await, models);
    }
    let access = f.access.provider(&f.owner, provider).await.unwrap();
    assert_eq!(access.audience, Audience::Everyone);
    let error = f
        .access
        .set_provider(&f.owner, provider, vec![(f.viewer.user_id, models[0])])
        .await
        .unwrap_err();
    assert_eq!(field(&error), Some("grants"));
}

#[tokio::test]
async fn grants_name_models_of_the_connection_and_active_users() {
    let f = fixture();
    let (provider, _) = shared(&f).await;
    let error = f
        .access
        .set_provider(
            &f.owner,
            provider,
            vec![(f.viewer.user_id, ModelId::generate())],
        )
        .await
        .unwrap_err();
    assert_eq!(field(&error), Some("grants"));
    let (_, granted) = f.access.provider(&f.owner, provider).await.unwrap().grants[0];
    f.store.disable_user(f.stranger.user_id);
    let error = f
        .access
        .set_provider(&f.owner, provider, vec![(f.stranger.user_id, granted)])
        .await
        .unwrap_err();
    assert_eq!(field(&error), Some("users"));
    let unknown = ProviderId::of_key("unknown");
    let error = f.access.provider(&f.owner, unknown).await.unwrap_err();
    assert!(missing(&error), "{error:?}");
}

fn send() -> TurnInput {
    TurnInput::Send {
        text: "Hello".to_owned(),
        file_ids: Vec::new(),
        edit_from: None,
    }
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
        persona: Vec::new(),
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
