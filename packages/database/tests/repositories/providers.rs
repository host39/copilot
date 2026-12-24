use copilot_core::{
    Audience, Chat, ChatRepository, Deployment, DeploymentRepository, GrantRepository, Model,
    ModelRepository, PersonaId, ProviderId, ProviderRepository, UserGrants,
};
use copilot_database::{DbPool, PgStore};

use crate::{NOW, at, connection, offered, store, user};

fn remote_ids(models: &[Model]) -> Vec<&str> {
    models.iter().map(Model::remote_id).collect()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_connection_keeps_its_models_while_the_file_leaves_it_out(pool: DbPool) {
    let store = store(pool).await;
    let person = user(&store).await;
    let first = connection("first", Audience::Everyone);
    let second = connection("second", Audience::Everyone);
    store
        .register(&[first.clone(), second.clone()])
        .await
        .unwrap();
    store
        .sync(first.id(), vec![offered("a", None)])
        .await
        .unwrap();
    store
        .sync(second.id(), vec![offered("b", None)])
        .await
        .unwrap();
    let models = ModelRepository::list(&store, person).await.unwrap();
    assert_eq!(remote_ids(&models), ["a", "b"]);

    store.register(std::slice::from_ref(&second)).await.unwrap();
    let left = ModelRepository::list(&store, person).await.unwrap();
    assert_eq!(remote_ids(&left), ["b"]);
    let gone = ModelRepository::get(&store, person, models[0].id())
        .await
        .unwrap()
        .expect("the row stays");
    assert!(!gone.available());

    store.register(&[first, second]).await.unwrap();
    let back = ModelRepository::list(&store, person).await.unwrap();
    assert_eq!(back, models, "with the same ids");
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn models_for_selected_users_need_a_grant(pool: DbPool) {
    let store = store(pool).await;
    let person = user(&store).await;
    let other = user(&store).await;
    let team = connection("team", Audience::Selected);
    store.register(std::slice::from_ref(&team)).await.unwrap();
    store
        .sync(team.id(), vec![offered("a", None), offered("b", None)])
        .await
        .unwrap();
    let all = ModelRepository::all(&store).await.unwrap();
    assert_eq!(remote_ids(&all), ["a", "b"]);
    assert!(
        ModelRepository::list(&store, person)
            .await
            .unwrap()
            .is_empty()
    );

    let grants = UserGrants {
        models: vec![all[0].id()],
        servers: Vec::new(),
    };
    store.set_user(person, &grants).await.unwrap();
    assert_eq!(GrantRepository::user(&store, person).await.unwrap(), grants);
    assert_eq!(
        GrantRepository::provider(&store, team.id()).await.unwrap(),
        [(person, all[0].id())]
    );
    let mine = ModelRepository::list(&store, person).await.unwrap();
    assert_eq!(mine, all[..1]);
    for (caller, model, found) in [
        (person, all[0].id(), true),
        (person, all[1].id(), false),
        (other, all[0].id(), false),
    ] {
        let read = ModelRepository::get(&store, caller, model).await.unwrap();
        assert_eq!(read.is_some(), found);
    }

    // The file opens the connection to everyone.
    let open = connection("team", Audience::Everyone);
    store.register(&[open]).await.unwrap();
    let theirs = ModelRepository::list(&store, other).await.unwrap();
    assert_eq!(theirs, all);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_refresh_updates_models_and_drops_the_ones_nothing_names(pool: DbPool) {
    let store = store(pool).await;
    let person = user(&store).await;
    let gateway = connection("gateway", Audience::Everyone);
    store
        .register(std::slice::from_ref(&gateway))
        .await
        .unwrap();
    let listed = ["granted", "kept", "named", "spare"].map(|id| offered(id, Some(8_000)));
    store.sync(gateway.id(), listed.to_vec()).await.unwrap();
    let before = ModelRepository::list(&store, person).await.unwrap();
    assert_eq!(remote_ids(&before), ["granted", "kept", "named", "spare"]);
    let (granted, kept, named) = (&before[0], &before[1], &before[2]);
    assert_eq!(kept.display_name(), "KEPT");
    assert_eq!(kept.created_at(), at(NOW), "from the store's clock");
    assert_eq!(kept.capabilities(), &offered("kept", None).capabilities);
    let chat = Chat::create(person, PersonaId::first(person), at(0)).with_model(Some(named.id()));
    ChatRepository::insert(&store, &chat).await.unwrap();
    store
        .set_provider(gateway.id(), &[(person, granted.id())])
        .await
        .unwrap();

    let mut renamed = offered("kept", None);
    renamed.display_name = "Renamed".to_owned();
    renamed.max_output_tokens = Some(500);
    store
        .sync(gateway.id(), vec![renamed, offered("new", None)])
        .await
        .unwrap();
    let after = ModelRepository::list(&store, person).await.unwrap();
    assert_eq!(remote_ids(&after), ["new", "kept"]);
    assert_eq!(after[1].id(), kept.id());
    assert_eq!(after[1].display_name(), "Renamed");
    assert_eq!(after[1].context_window(), None);
    assert_eq!(after[1].max_output_tokens(), Some(500));
    let all = ModelRepository::all(&store).await.unwrap();
    assert_eq!(remote_ids(&all), ["granted", "named", "new", "kept"]);
    assert!(!all[0].available() && !all[1].available());
    let chat = ChatRepository::get(&store, person, chat.id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(chat.model_id(), Some(named.id()));

    let unknown = ProviderId::of_key("unknown");
    assert!(store.sync(unknown, Vec::new()).await.is_err());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_refresh_writes_a_long_list(pool: DbPool) {
    let store = store(pool).await;
    let person = user(&store).await;
    let gateway = connection("gateway", Audience::Everyone);
    store
        .register(std::slice::from_ref(&gateway))
        .await
        .unwrap();
    let listed: Vec<_> = (0..1_500)
        .map(|index| offered(&format!("m{index}"), (index % 2 == 0).then_some(8_000)))
        .collect();
    for _ in 0..2 {
        store.sync(gateway.id(), listed.clone()).await.unwrap();
    }
    let models = ModelRepository::list(&store, person).await.unwrap();
    assert_eq!(models.len(), 1_500);
    let window = |id: &str| {
        let model = models.iter().find(|model| model.remote_id() == id);
        model.unwrap().context_window()
    };
    assert_eq!(window("m2"), Some(8_000));
    assert_eq!(window("m3"), None);
}

fn deployment(id: &str, name: &str) -> Deployment {
    Deployment {
        id: id.to_owned(),
        name: name.to_owned(),
    }
}

async fn name_of(store: &PgStore, connection: ProviderId, id: &str) -> Option<String> {
    DeploymentRepository::name(store, connection, id)
        .await
        .unwrap()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn deployment_names_are_replaced_as_a_list(pool: DbPool) {
    let store = store(pool).await;
    let gateway = connection("gateway", Audience::Everyone);
    let other = connection("other", Audience::Everyone);
    store
        .register(&[gateway.clone(), other.clone()])
        .await
        .unwrap();
    let id = gateway.id();
    let names = vec![
        deployment("a", "GPT OSS 120B (AWS)"),
        deployment("b", "Gemma 3"),
    ];
    store.replace(id, names).await.unwrap();
    assert_eq!(
        name_of(&store, id, "a").await.as_deref(),
        Some("GPT OSS 120B (AWS)")
    );
    assert_eq!(name_of(&store, other.id(), "a").await, None);

    // A later list renames what it keeps and drops what it no longer lists.
    let names = vec![deployment("a", "Renamed"), deployment("c", "New")];
    store.replace(id, names).await.unwrap();
    assert_eq!(name_of(&store, id, "a").await.as_deref(), Some("Renamed"));
    assert_eq!(name_of(&store, id, "b").await, None);
    assert_eq!(name_of(&store, id, "c").await.as_deref(), Some("New"));
    store.replace(id, Vec::new()).await.unwrap();
    assert_eq!(name_of(&store, id, "a").await, None);
}
