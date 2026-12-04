//! Shared connections and tool servers: who reads them, grants, unsharing, taking over, and each
//! user's own credentials.

use copilot_core::{
    Audience, AuthMode, BaseUrl, Chat, ChatRepository, CredentialMode, GrantRepository, ModelQuery,
    ModelRepository, NetworkScope, ProviderRepository, ServerOverride, SignIn, SignInFlow,
    SignInRepository, ToolServerRepository, UserGrants,
};
use copilot_database::DbPool;
use uuid::Uuid;

use crate::{at, model, server, store, user};

#[sqlx::test(migrations = false)]
#[ignore = "runs in the Postgres step of make check"]
async fn shared_connections_reach_granted_users_only(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let viewer = user(&store).await;
    let stranger = user(&store).await;
    let shared = model(&store, owner).await;
    let provider = shared.provider_id();

    ProviderRepository::share(&store, provider, Some(Audience::Selected))
        .await
        .unwrap();
    assert_eq!(
        ProviderRepository::get(&store, viewer, provider)
            .await
            .unwrap(),
        None,
        "shared with selected users, nothing granted yet"
    );
    let grants = UserGrants {
        models: vec![shared.id()],
        servers: Vec::new(),
    };
    store.set_user(viewer, &grants).await.unwrap();
    assert_eq!(GrantRepository::user(&store, viewer).await.unwrap(), grants);
    assert_eq!(
        GrantRepository::provider(&store, provider).await.unwrap(),
        [(viewer, shared.id())]
    );

    let seen = ProviderRepository::get(&store, viewer, provider)
        .await
        .unwrap()
        .expect("granted");
    assert_eq!(seen.audience(), Some(Audience::Selected));
    assert_eq!(seen.user_id(), owner);
    assert_eq!(
        ProviderRepository::list(&store, viewer)
            .await
            .unwrap()
            .len(),
        1
    );
    let models = ModelRepository::list(&store, viewer, ModelQuery::picker())
        .await
        .unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].audience(), Some(Audience::Selected));
    assert!(
        ModelRepository::get(&store, viewer, shared.id())
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        ProviderRepository::get(&store, stranger, provider)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        ModelRepository::get(&store, stranger, shared.id())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(ProviderRepository::shared(&store).await.unwrap().len(), 1);
    assert!(
        ModelRepository::get_shared(&store, shared.id())
            .await
            .unwrap()
            .is_some()
    );

    // Everyone: no grant needed.
    ProviderRepository::share(&store, provider, Some(Audience::Everyone))
        .await
        .unwrap();
    assert!(
        ModelRepository::get(&store, stranger, shared.id())
            .await
            .unwrap()
            .is_some()
    );

    // The viewer's chat and the owner's own chat on the model.
    let theirs = Chat::create(viewer, at(0)).with_model(Some(shared.id()));
    ChatRepository::insert(&store, &theirs).await.unwrap();
    let own = Chat::create(owner, at(0)).with_model(Some(shared.id()));
    ChatRepository::insert(&store, &own).await.unwrap();

    // Taking over moves the owner of the connection, its models, and every reference.
    let other_admin = user(&store).await;
    let taken = seen.clone().with_owner(other_admin, Some(vec![4]), None);
    assert!(
        ProviderRepository::take(&store, &taken, owner)
            .await
            .unwrap()
    );
    assert!(
        !ProviderRepository::take(&store, &taken, owner)
            .await
            .unwrap(),
        "only from the owner it had"
    );
    let moved = ModelRepository::get_shared(&store, shared.id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(moved.user_id(), other_admin);

    // Unsharing clears every other user's reference and the grants, as a delete would.
    ProviderRepository::share(&store, provider, None)
        .await
        .unwrap();
    assert_eq!(
        ChatRepository::get(&store, viewer, theirs.id())
            .await
            .unwrap()
            .unwrap()
            .model_id(),
        None
    );
    assert_eq!(
        ChatRepository::get(&store, owner, own.id())
            .await
            .unwrap()
            .unwrap()
            .model_id(),
        None,
        "the former owner is another user now"
    );
    assert!(
        GrantRepository::user(&store, viewer)
            .await
            .unwrap()
            .models
            .is_empty()
    );
    assert!(ProviderRepository::shared(&store).await.unwrap().is_empty());
}

#[sqlx::test(migrations = false)]
#[ignore = "runs in the Postgres step of make check"]
async fn grants_name_shared_items_only(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let viewer = user(&store).await;
    let personal = model(&store, owner).await;
    let grants = UserGrants {
        models: vec![personal.id()],
        servers: Vec::new(),
    };
    assert!(store.set_user(viewer, &grants).await.is_err());
    let docs = server(&store, owner, "docs").await;
    assert!(store.set_server(docs.id(), &[viewer]).await.is_err());
}

#[sqlx::test(migrations = false)]
#[ignore = "runs in the Postgres step of make check"]
async fn shared_tool_servers_keep_each_users_own_credentials(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let viewer = user(&store).await;
    let stranger = user(&store).await;
    let saved = server(&store, owner, "docs").await;
    let headers = saved.with_headers(Some(vec![1, 1]));
    ToolServerRepository::update(&store, &headers)
        .await
        .unwrap();
    let id = headers.id();

    ToolServerRepository::share(
        &store,
        id,
        Some(Audience::Selected),
        CredentialMode::PerUser,
    )
    .await
    .unwrap();
    assert!(
        ToolServerRepository::get(&store, viewer, id)
            .await
            .unwrap()
            .is_none()
    );
    let personal = server(&store, owner, "web").await;
    assert!(
        !store
            .save_headers(viewer, personal.id(), Some(&[7]))
            .await
            .unwrap(),
        "a personal server takes nobody's own credentials"
    );
    store.set_server(id, &[viewer]).await.unwrap();
    assert_eq!(GrantRepository::server(&store, id).await.unwrap(), [viewer]);
    let view = ToolServerRepository::get(&store, viewer, id)
        .await
        .unwrap()
        .expect("granted");
    assert_eq!(view.viewer(), Some(viewer));
    assert_eq!(view.auth(), AuthMode::Headers);
    assert_eq!(view.credentials(), CredentialMode::PerUser);
    assert_eq!(
        view.headers_sealed(),
        None,
        "its own headers went with sharing"
    );
    assert!(view.headers_per_user());

    assert!(store.save_headers(viewer, id, Some(&[7])).await.unwrap());
    let view = ToolServerRepository::get(&store, viewer, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(view.own_headers(), Some([7_u8].as_slice()));
    let owner_view = ToolServerRepository::get(&store, owner, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(owner_view.own_headers(), None, "never the viewer's");
    assert!(
        ToolServerRepository::get(&store, stranger, id)
            .await
            .unwrap()
            .is_none()
    );
    let listed = ToolServerRepository::shared(&store, stranger)
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].own_headers(), None);

    // A new URL clears every user's own headers.
    let moved = owner_view
        .clone()
        .with_url(BaseUrl::parse("https://other.example.com", NetworkScope::Public).unwrap());
    ToolServerRepository::update(&store, &moved).await.unwrap();
    assert_eq!(
        ToolServerRepository::get(&store, viewer, id)
            .await
            .unwrap()
            .unwrap()
            .own_headers(),
        None
    );

    // The viewer's chat selects it; unsharing removes it from the chat with the credentials.
    let chat = Chat::create(viewer, at(0)).with_tool_overrides(vec![ServerOverride {
        server_id: id,
        enabled: true,
    }]);
    ChatRepository::insert(&store, &chat).await.unwrap();
    assert!(store.save_headers(viewer, id, Some(&[8])).await.unwrap());
    ToolServerRepository::share(&store, id, None, CredentialMode::PerUser)
        .await
        .unwrap();
    assert!(
        ChatRepository::get(&store, viewer, chat.id())
            .await
            .unwrap()
            .unwrap()
            .tool_overrides()
            .is_empty()
    );
    let personal = ToolServerRepository::get(&store, owner, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(personal.viewer(), None);
    assert_eq!(
        personal.auth(),
        AuthMode::None,
        "no headers of its own: no headers mode"
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "runs in the Postgres step of make check"]
async fn sign_ins_of_a_shared_server_are_per_user(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let viewer = user(&store).await;
    let saved = server(&store, owner, "docs")
        .await
        .with_auth(AuthMode::OAuth);
    ToolServerRepository::update(&store, &saved).await.unwrap();
    let id = saved.id();
    let url = saved.url().unwrap().clone();
    let owners = SignIn {
        sealed: vec![1],
        expires_at: Some(at(100)),
        refreshable: true,
    };
    assert!(
        ToolServerRepository::save_sign_in(&store, owner, id, &url, Some(&owners), None)
            .await
            .unwrap()
    );

    ToolServerRepository::share(
        &store,
        id,
        Some(Audience::Everyone),
        CredentialMode::PerUser,
    )
    .await
    .unwrap();
    let owner_view = ToolServerRepository::get(&store, owner, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        owner_view.sign_in(),
        None,
        "sharing ends the server's own sign-in"
    );

    // A sign-in in progress per user.
    let flow = SignInFlow {
        id: Uuid::now_v7(),
        user_id: viewer,
        server_id: id,
        state_hash: vec![3; 32],
        sealed: vec![3],
        confirm_hash: None,
        attempts: 0,
        created_at: at(0),
        expires_at: at(1_000_000),
    };
    SignInRepository::insert(&store, &flow).await.unwrap();
    SignInRepository::insert(
        &store,
        &SignInFlow {
            id: Uuid::now_v7(),
            user_id: owner,
            state_hash: vec![4; 32],
            ..flow.clone()
        },
    )
    .await
    .unwrap();
    assert!(
        SignInRepository::take(&store, &[3; 32])
            .await
            .unwrap()
            .is_some(),
        "the owner's flow did not replace the viewer's"
    );

    let viewers = SignIn {
        sealed: vec![2],
        expires_at: None,
        refreshable: false,
    };
    assert!(
        ToolServerRepository::save_sign_in(&store, viewer, id, &url, Some(&viewers), None)
            .await
            .unwrap()
    );
    let view = ToolServerRepository::get(&store, viewer, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(view.sign_in(), Some(&viewers));
    assert_eq!(
        ToolServerRepository::get(&store, owner, id)
            .await
            .unwrap()
            .unwrap()
            .sign_in(),
        None
    );
    // A refresh writes only over the sign-in it read.
    let next = SignIn {
        sealed: vec![5],
        ..viewers.clone()
    };
    assert!(
        !ToolServerRepository::save_sign_in(&store, viewer, id, &url, Some(&next), Some(&[9]))
            .await
            .unwrap()
    );
    assert!(
        ToolServerRepository::save_sign_in(&store, viewer, id, &url, Some(&next), Some(&[2]))
            .await
            .unwrap()
    );
    // Leaving OAuth ends every user's sign-in.
    let headers = view.with_auth(AuthMode::None);
    ToolServerRepository::update(&store, &headers)
        .await
        .unwrap();
    assert_eq!(
        ToolServerRepository::get(&store, viewer, id)
            .await
            .unwrap()
            .unwrap()
            .sign_in(),
        None
    );
}
