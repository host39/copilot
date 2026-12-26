use copilot_core::{
    Audience, BaseUrl, Catalog, CredentialMode, Listed, Location, Module, NetworkScope, Persona,
    PersonaRepository, Plugin, PluginId, PluginKind, PluginRepository, PluginSource,
    PluginSourceId, RemoteTool, Repository, Slug, SourceKind, ToolListing, ToolServer,
    ToolServerRepository, UserId,
};
use copilot_database::DbPool;

use crate::{at, store, user};

fn repository() -> Repository {
    Repository {
        url: "https://github.com/acme/tools".to_owned(),
        revision: None,
    }
}

fn plugin(owner: UserId, key: &str) -> Plugin {
    Plugin {
        id: PluginId::generate(),
        user_id: owner,
        repository: repository(),
        listed: Listed {
            key: key.to_owned(),
            kind: PluginKind::Skill,
            name: "Notes".to_owned(),
            description: "Takes notes".to_owned(),
            version: Some("1".to_owned()),
            location: "notes.md".to_owned(),
            module: None,
        },
        content: "Take notes.".to_owned(),
        tool_server_id: None,
        enabled: true,
        created_at: at(1),
        updated_at: at(1),
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn sources_are_their_owners(pool: DbPool) {
    let store = store(pool).await;
    let plugins: &dyn PluginRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let source = PluginSource {
        id: PluginSourceId::generate(),
        user_id: owner,
        kind: SourceKind::Repository,
        repository: repository(),
        name: "Acme".to_owned(),
        catalogs: vec![Catalog {
            repository: repository(),
            name: "Acme".to_owned(),
            plugins: vec![plugin(owner, "notes").listed],
            errors: vec!["Plugin 2: id is missing.".to_owned()],
        }],
        error: None,
        created_at: at(1),
        updated_at: at(1),
    };
    plugins.save_source(&source).await.unwrap();
    assert_eq!(
        plugins.sources(owner).await.unwrap(),
        std::slice::from_ref(&source)
    );
    assert!(plugins.sources(other).await.unwrap().is_empty());

    let changed = PluginSource {
        name: "Tools".to_owned(),
        catalogs: Vec::new(),
        error: Some("Gone.".to_owned()),
        updated_at: at(2),
        ..source.clone()
    };
    plugins.save_source(&changed).await.unwrap();
    let stolen = PluginSource {
        user_id: other,
        name: "Stolen".to_owned(),
        ..changed.clone()
    };
    let _ = plugins.save_source(&stolen).await;
    assert_eq!(plugins.sources(owner).await.unwrap(), [changed]);
    let twice = PluginSource {
        id: PluginSourceId::generate(),
        ..source.clone()
    };
    assert!(plugins.save_source(&twice).await.is_err(), "the same link");
    assert!(!plugins.delete_source(other, source.id).await.unwrap());
    assert!(plugins.delete_source(owner, source.id).await.unwrap());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn plugins_follow_their_owner_and_their_personas_choice(pool: DbPool) {
    let store = store(pool).await;
    let plugins: &dyn PluginRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let persona = Persona::create(owner, "Health", at(0)).unwrap();
    PersonaRepository::insert(&store, &persona).await.unwrap();
    let notes = plugin(owner, "notes");
    plugins.save_plugin(&notes).await.unwrap();
    assert!(plugins.save_plugin(&plugin(owner, "notes")).await.is_err());
    plugins.save_plugin(&plugin(other, "notes")).await.unwrap();

    let changed = Plugin {
        content: "Take better notes.".to_owned(),
        enabled: false,
        updated_at: at(3),
        ..notes
    };
    plugins.save_plugin(&changed).await.unwrap();
    let choice = async |persona| {
        let found = plugins.plugins(owner, persona).await.unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].plugin, changed);
        found[0].choice
    };
    let set = async |user, choice| {
        plugins
            .choose(user, persona.id(), changed.id, choice)
            .await
            .is_ok()
    };
    assert_eq!(choice(Some(persona.id())).await, None);
    assert!(set(owner, Some(false)).await && set(owner, Some(true)).await);
    let _ = set(other, Some(false)).await;
    let _ = set(other, None).await;
    assert_eq!(
        choice(Some(persona.id())).await,
        Some(true),
        "only the owner chooses"
    );
    assert_eq!(choice(None).await, None);
    assert!(set(owner, None).await);
    assert_eq!(choice(Some(persona.id())).await, None);

    assert!(!plugins.delete_plugin(other, changed.id).await.unwrap());
    assert!(plugins.delete_plugin(owner, changed.id).await.unwrap());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn an_mcp_plugin_goes_with_its_server(pool: DbPool) {
    let store = store(pool).await;
    let plugins: &dyn PluginRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let url = BaseUrl::parse("https://mcp.example.com", NetworkScope::Public).unwrap();
    let slug = Slug::parse("home").unwrap();
    let server = ToolServer::create(owner, "Home", slug, url, at(1)).unwrap();
    ToolServerRepository::insert(&store, &server).await.unwrap();
    let mut home = plugin(owner, "home");
    home.listed.kind = PluginKind::Mcp;
    assert!(
        plugins.save_plugin(&home).await.is_err(),
        "needs its server"
    );
    home.tool_server_id = Some(server.id());
    let foreign = Plugin {
        id: PluginId::generate(),
        user_id: other,
        ..home.clone()
    };
    assert!(plugins.save_plugin(&foreign).await.is_err());
    plugins.save_plugin(&home).await.unwrap();

    // The server moves to another administrator, who then keeps it to themselves.
    let everyone = Some(Audience::Everyone);
    ToolServerRepository::share(&store, server.id(), everyone, CredentialMode::PerUser)
        .await
        .unwrap();
    let shared = ToolServerRepository::get_shared(&store, other, server.id()).await;
    let moved = shared.unwrap().unwrap().with_owner(other, None, None, None);
    assert!(
        ToolServerRepository::take(&store, &moved, owner)
            .await
            .unwrap()
    );
    let replacement = moved.clone().with_name("New name").unwrap();
    assert!(
        !plugins
            .update_plugin(&home, home.updated_at, Some(&replacement), None)
            .await
            .unwrap(),
        "a plugin update does not edit a server now owned by another administrator"
    );
    let kept = ToolServerRepository::get_shared(&store, other, server.id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kept.name(), moved.name());
    assert_eq!(plugins.plugins(owner, None).await.unwrap()[0].plugin, home);
    ToolServerRepository::share(&store, server.id(), None, CredentialMode::PerUser)
        .await
        .unwrap();
    assert!(plugins.plugins(owner, None).await.unwrap().is_empty());

    let home = Plugin {
        user_id: other,
        ..home
    };
    plugins.save_plugin(&home).await.unwrap();
    ToolServerRepository::delete(&store, other, server.id())
        .await
        .unwrap();
    assert!(plugins.plugins(other, None).await.unwrap().is_empty());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_module_is_its_owners_and_goes_with_its_plugin(pool: DbPool) {
    let store = store(pool.clone()).await;
    let plugins: &dyn PluginRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let tool = RemoteTool {
        name: "find".to_owned(),
        title: None,
        description: "Finds".to_owned(),
        // Another order and number format than `jsonb` keeps.
        input_schema: serde_json::from_str(r#"{"type":"object","b":1.50,"a":1e2}"#).unwrap(),
        read_only: true,
    };
    let slug = Slug::parse("tasks").unwrap();
    let tools = vec![tool.clone()];
    let server = ToolServer::create_plugin(owner, "Tasks", slug, tools, at(1)).unwrap();
    ToolServerRepository::insert(&store, &server).await.unwrap();
    let stored = ToolServerRepository::get(&store, owner, server.id()).await;
    assert_eq!(stored.unwrap().unwrap().location(), &Location::Plugin);

    let mut tasks = plugin(owner, "tasks");
    tasks.listed.kind = PluginKind::Wasm;
    tasks.tool_server_id = Some(server.id());
    assert!(
        plugins.save_plugin(&tasks).await.is_err(),
        "needs its module"
    );
    tasks.listed.module = Some(Module {
        sha256: "0a".repeat(32),
        size: 100,
        hosts: vec!["https://api.example.com".to_owned()],
        address: None,
        secrets: Vec::new(),
        tools: vec![tool],
    });
    plugins.save_plugin(&tasks).await.unwrap();
    let found = plugins.plugins(owner, None).await.unwrap().remove(0).plugin;
    assert_eq!(found, tasks);
    assert_eq!(found.digest(), tasks.digest());

    plugins
        .save_module(other, tasks.id, b"theirs")
        .await
        .unwrap();
    assert_eq!(plugins.module(owner, tasks.id).await.unwrap(), None);
    for file in [b"first", b"other"] {
        plugins.save_module(owner, tasks.id, file).await.unwrap();
        let found = plugins.module(owner, tasks.id).await.unwrap();
        assert_eq!(found.as_deref(), Some(file.as_slice()));
    }
    assert_eq!(plugins.module(other, tasks.id).await.unwrap(), None);

    let mut changed = tasks.clone();
    changed.updated_at = at(2);
    changed.listed.version = Some("2".into());
    let module = changed.listed.module.as_mut().unwrap();
    module.tools[0].name = "search".into();
    let listing = ToolListing {
        tools: module.tools.clone(),
        protocol_version: "test".into(),
        ttl: Some(std::time::Duration::ZERO),
    };
    let next = server
        .clone()
        .with_listing(&listing, false, at(2))
        .touched(at(2));
    let update = async || {
        plugins
            .update_plugin(&changed, tasks.updated_at, Some(&next), Some(b"next"))
            .await
    };
    let read = async || {
        ToolServerRepository::get(&store, owner, server.id())
            .await
            .unwrap()
            .unwrap()
    };
    sqlx::query("ALTER TABLE plugins ADD CONSTRAINT refuse_update CHECK (version <> '2')")
        .execute(&pool)
        .await
        .unwrap();
    assert!(update().await.is_err());
    assert_eq!(read().await.cache(), server.cache());
    assert_eq!(plugins.plugins(owner, None).await.unwrap()[0].plugin, tasks);
    assert_eq!(
        plugins.module(owner, tasks.id).await.unwrap().unwrap(),
        b"other"
    );

    sqlx::query("ALTER TABLE plugins DROP CONSTRAINT refuse_update")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE tool_servers SET tools_review_required = true WHERE id = $1")
        .bind(server.id().uuid())
        .execute(&pool)
        .await
        .unwrap();
    assert!(update().await.unwrap());
    assert!(
        !update().await.unwrap(),
        "a stale update cannot overwrite a newer one"
    );
    let stored = read().await;
    assert!(!stored.review_required());
    assert_eq!(stored.cache(), next.cache());
    assert_eq!(
        plugins.plugins(owner, None).await.unwrap()[0].plugin,
        changed
    );
    assert_eq!(
        plugins.module(owner, tasks.id).await.unwrap().unwrap(),
        b"next"
    );

    ToolServerRepository::delete(&store, owner, server.id())
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM plugin_modules")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}
