use copilot_core::{
    BuiltinTool, Chat, ChatQuery, ChatRepository, Persona, PersonaId, PersonaKind, PersonaParts,
    PersonaRepository, PersonaRole, ReasoningLevel, ToolServerId, UserId,
};
use copilot_database::{DbPool, PgStore};
use uuid::Uuid;

use crate::schedules::schedule_text;
use crate::{at, file_in, model, server, store, user};

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_persona_is_read_with_its_tool_servers_by_its_owner_only(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let default_model = model(&store).await;
    let server = Uuid::now_v7();
    let research = Persona::create(owner, "Research", at(0))
        .unwrap()
        .with_icon("🔬")
        .unwrap()
        .with_instructions("Cite sources.")
        .with_default_model(Some(default_model.id()))
        .with_reasoning(Some(ReasoningLevel::High))
        .with_builtin_tools(vec![BuiltinTool::Schedules])
        .with_tool_servers(vec![ToolServerId::new(server)])
        .with_pinned(true)
        .touched(at(5));
    sqlx::query(
        "INSERT INTO tool_servers (created_at, updated_at, id, user_id, name, slug, url, \
         headers_sealed) VALUES ($1, $1, $2, $3, 'Docs', 'docs', 'https://mcp.example.com', NULL)",
    )
    .bind(at(0))
    .bind(server)
    .bind(owner.uuid())
    .execute(store.pool())
    .await
    .unwrap();
    PersonaRepository::insert(&store, &research).await.unwrap();
    let persona = research.id().uuid();

    let read = PersonaRepository::get(&store, owner, PersonaId::new(persona))
        .await
        .unwrap()
        .expect("the owner reads it");
    assert_eq!(read.id(), PersonaId::new(persona));
    assert_eq!(read.user_id(), owner);
    assert_eq!(read.name(), "Research");
    assert_eq!(read.icon(), "🔬");
    assert_eq!(read.instructions(), "Cite sources.");
    assert_eq!(read.default_model_id(), Some(default_model.id()));
    assert_eq!(read.reasoning(), Some(ReasoningLevel::High));
    assert_eq!(read.builtin_tools(), [BuiltinTool::Schedules]);
    assert_eq!(read.tool_server_ids(), [ToolServerId::new(server)]);
    assert!(read.pinned());
    assert_eq!(read.created_at(), at(0));
    assert_eq!(read.updated_at(), at(5));

    assert_eq!(
        PersonaRepository::get(&store, other, PersonaId::new(persona))
            .await
            .unwrap(),
        None,
        "another user's persona reads as missing"
    );
    assert_eq!(
        PersonaRepository::get(&store, owner, PersonaId::generate())
            .await
            .unwrap(),
        None
    );
}

/// A persona of `owner` with `servers`, saved through the repository.
async fn saved(
    store: &PgStore,
    owner: UserId,
    name: &str,
    updated: i64,
    servers: Vec<ToolServerId>,
) -> Persona {
    let persona = Persona::create(owner, name, at(0))
        .unwrap()
        .with_tool_servers(servers)
        .touched(at(updated));
    PersonaRepository::insert(store, &persona).await.unwrap();
    persona
}

/// How many rows of `table` name the persona in `column`.
async fn rows(store: &PgStore, table: &str, column: &str, persona: PersonaId) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM {table} WHERE {column} = $1"
    )))
    .bind(persona.uuid())
    .fetch_one(store.pool())
    .await
    .unwrap()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn personas_are_inserted_listed_and_updated_with_their_tool_servers(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let default_model = model(&store).await;
    let docs = server(&store, owner, "docs").await.id();
    let web = server(&store, owner, "web").await.id();
    let mail = server(&store, owner, "mail").await.id();

    let research = Persona::create(owner, "Research", at(0))
        .unwrap()
        .with_icon("🔬")
        .unwrap()
        .with_instructions("Cite sources.")
        .with_default_model(Some(default_model.id()))
        .with_reasoning(Some(ReasoningLevel::High))
        .with_builtin_tools(vec![BuiltinTool::Schedules])
        .with_tool_servers(vec![docs, web])
        .with_pinned(true);
    PersonaRepository::insert(&store, &research).await.unwrap();
    let read = PersonaRepository::get(&store, owner, research.id())
        .await
        .unwrap()
        .expect("inserted");
    assert_eq!(read.name(), "Research");
    assert_eq!(read.icon(), "🔬");
    assert_eq!(read.instructions(), "Cite sources.");
    assert_eq!(read.default_model_id(), Some(default_model.id()));
    assert_eq!(read.reasoning(), Some(ReasoningLevel::High));
    assert_eq!(read.builtin_tools(), [BuiltinTool::Schedules]);
    assert!(read.pinned());
    let mut expected = vec![docs, web];
    expected.sort();
    assert_eq!(read.tool_server_ids(), expected.as_slice());

    let older = saved(&store, owner, "Older", 1, Vec::new()).await;
    let newer = saved(&store, owner, "Newer", 9, Vec::new()).await;
    saved(&store, other, "Theirs", 20, Vec::new()).await;
    let names = |personas: Vec<Persona>| {
        personas
            .iter()
            .map(|persona| persona.name().to_owned())
            .collect::<Vec<_>>()
    };
    let all = PersonaRepository::list(&store, owner).await.unwrap();
    assert_eq!(
        names(all),
        ["Newer", "Older", "Research", "Copilot"],
        "most recently updated first, the owner's only"
    );

    let changed = read
        .clone()
        .with_name("Renamed")
        .unwrap()
        .with_default_model(None)
        .with_reasoning(None)
        .with_builtin_tools(Vec::new())
        .with_tool_servers(vec![web, mail])
        .with_pinned(false)
        .touched(at(30));
    PersonaRepository::update(&store, &changed).await.unwrap();
    let read = PersonaRepository::get(&store, owner, research.id())
        .await
        .unwrap()
        .expect("updated");
    let mut expected = vec![web, mail];
    expected.sort();
    assert_eq!(read.tool_server_ids(), expected.as_slice(), "rows replaced");
    assert_eq!(read.name(), "Renamed");
    assert_eq!(read.default_model_id(), None);
    assert_eq!(read.reasoning(), None);
    assert!(read.builtin_tools().is_empty());
    assert!(!read.pinned());
    assert_eq!(read.created_at(), at(0));
    assert_eq!(read.updated_at(), at(30));
    assert_eq!(
        names(PersonaRepository::list(&store, owner).await.unwrap()),
        ["Renamed", "Newer", "Older", "Copilot"]
    );
    assert_eq!(older.user_id(), newer.user_id());

    let cleared = read.clone().with_tool_servers(Vec::new()).touched(at(31));
    PersonaRepository::update(&store, &cleared).await.unwrap();
    assert_eq!(
        rows(&store, "persona_tool_servers", "persona_id", research.id()).await,
        0
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn persona_writes_never_reach_another_users_rows(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let theirs = server(&store, other, "theirs").await.id();

    let with_server = Persona::create(owner, "Borrowed", at(0))
        .unwrap()
        .with_tool_servers(vec![theirs]);
    assert!(
        PersonaRepository::insert(&store, &with_server)
            .await
            .is_err(),
        "the composite key refuses another user's tool server"
    );
    assert_eq!(
        PersonaRepository::get(&store, owner, with_server.id())
            .await
            .unwrap(),
        None,
        "the persona row rolled back with its tool server rows"
    );
    let persona = saved(&store, owner, "Mine", 1, Vec::new()).await;
    let forged = Persona::restore(PersonaParts {
        id: persona.id(),
        user_id: other,
        name: "Taken".to_owned(),
        icon: String::new(),
        instructions: String::new(),
        default_model_id: None,
        reasoning: None,
        builtin_tools: Vec::new(),
        tool_server_ids: vec![theirs],
        pinned: true,
        role: PersonaRole::default(),
        created_at: at(0),
        updated_at: at(5),
    });
    PersonaRepository::update(&store, &forged).await.unwrap();
    let read = PersonaRepository::get(&store, owner, persona.id())
        .await
        .unwrap()
        .expect("still there");
    assert_eq!(read.name(), "Mine", "another user's update changes nothing");
    assert!(read.tool_server_ids().is_empty());
    assert!(
        !PersonaRepository::delete(&store, other, persona.id())
            .await
            .unwrap(),
        "another user cannot delete it"
    );
    assert!(
        PersonaRepository::get(&store, owner, persona.id())
            .await
            .unwrap()
            .is_some()
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn deleting_a_persona_removes_its_chats_files_and_schedules(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let docs = server(&store, owner, "docs").await.id();
    let persona = saved(&store, owner, "Doomed", 1, vec![docs]).await;
    let kept = saved(&store, owner, "Kept", 1, vec![docs]).await;
    for target in [persona.id(), kept.id()] {
        let chat = Chat::create(owner, target, at(0));
        ChatRepository::insert(&store, &chat).await.unwrap();
        file_in(&store, owner, Some(target), None).await;
        let schedule = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO schedules (created_at, updated_at, id, user_id, persona_id, enabled, \
             name, cron, timezone, prompt, created_by) \
             VALUES ($1, $1, $2, $3, $4, false, $5, $6, $7, $8, 'user')",
        )
        .bind(at(0))
        .bind(schedule)
        .bind(owner.uuid())
        .bind(target.uuid())
        .bind(schedule_text(owner, schedule, "name", "Daily"))
        .bind(schedule_text(owner, schedule, "cron", "0 9 * * *"))
        .bind(schedule_text(owner, schedule, "timezone", "UTC"))
        .bind(schedule_text(owner, schedule, "prompt", "Go."))
        .execute(store.pool())
        .await
        .unwrap();
    }

    assert!(
        PersonaRepository::delete(&store, owner, persona.id())
            .await
            .unwrap()
    );
    for (table, column) in [
        ("personas", "id"),
        ("persona_tool_servers", "persona_id"),
        ("chats", "persona_id"),
        ("files", "persona_id"),
        ("schedules", "persona_id"),
    ] {
        assert_eq!(
            rows(&store, table, column, persona.id()).await,
            0,
            "{table}"
        );
        assert_eq!(rows(&store, table, column, kept.id()).await, 1, "{table}");
    }
    assert!(
        !PersonaRepository::delete(&store, owner, persona.id())
            .await
            .unwrap(),
        "already gone"
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn roles_round_trip_and_an_agent_goes_with_its_assistant(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let first = PersonaRepository::get(&store, owner, PersonaId::first(owner)).await;
    let first = first.unwrap().expect("the first assistant");
    assert_eq!(first, Persona::first(owner, at(0)));
    let renamed = first.with_name("Luna").unwrap();
    PersonaRepository::update(&store, &renamed).await.unwrap();
    let again = Persona::first(owner, at(9));
    PersonaRepository::insert_first(&store, &again)
        .await
        .unwrap();
    let kept = PersonaRepository::get(&store, owner, again.id()).await;
    assert_eq!(kept.unwrap(), Some(renamed), "it is made only once");

    let role = |kind, parent_id| PersonaRole {
        kind,
        privileged: false,
        parent_id,
        purpose: "Knows things".to_owned(),
    };
    let insert = async |owner: UserId, name: &str, role: PersonaRole| {
        let persona = Persona::create(owner, name, at(0)).unwrap();
        let persona = persona.with_role(role).unwrap();
        let inserted = PersonaRepository::insert(&store, &persona).await;
        inserted.map(|()| persona)
    };
    let health = insert(owner, "Health", role(PersonaKind::Assistant, None)).await;
    let health = health.unwrap();
    let own = role(PersonaKind::Agent, Some(health.id()));
    let meals = insert(owner, "Meals", own.clone()).await.unwrap();
    assert!(
        insert(other, "Meals", own).await.is_err(),
        "another user's assistant"
    );
    let stored = PersonaRepository::get(&store, owner, meals.id()).await;
    assert_eq!(stored.unwrap(), Some(meals.clone()));

    let shared = meals
        .clone()
        .with_role(role(PersonaKind::Agent, None))
        .unwrap();
    PersonaRepository::update(&store, &shared).await.unwrap();
    let stored = PersonaRepository::get(&store, owner, meals.id()).await;
    assert_eq!(stored.unwrap(), Some(shared));
    PersonaRepository::update(&store, &meals).await.unwrap();
    PersonaRepository::delete(&store, owner, health.id())
        .await
        .unwrap();
    let gone = PersonaRepository::get(&store, owner, meals.id()).await;
    assert_eq!(gone.unwrap(), None);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_specialists_chat_names_the_one_that_asked(pool: DbPool) {
    let store = store(pool).await;
    let chats: &dyn ChatRepository = &store;
    let owner = user(&store).await;
    let health = saved(&store, owner, "Health", 0, Vec::new()).await;
    let asking = Chat::create(owner, PersonaId::first(owner), at(1));
    let asked = asking.delegated(&health, "What did I eat?", at(2));
    chats.insert(&asking).await.unwrap();
    chats.insert(&asked).await.unwrap();
    let stored = chats.get(owner, asked.id()).await.unwrap().unwrap();
    assert_eq!(stored, asked);
    assert_eq!(stored.caller_chat_id(), Some(asking.id()));

    let recent = ChatQuery {
        scheduled: Some(false),
        ..ChatQuery::default()
    };
    let recent = chats.list(owner, recent).await.unwrap().items;
    assert_eq!(recent.len(), 1, "only the chat the user started");
    assert_eq!(recent[0].chat.id(), asking.id());

    let activity = async |delegated| {
        let query = ChatQuery {
            delegated: Some(delegated),
            ..ChatQuery::default()
        };
        let page = chats.list(owner, query).await.unwrap();
        page.items
            .iter()
            .map(|item| item.chat.id())
            .collect::<Vec<_>>()
    };
    assert_eq!(activity(true).await, vec![asked.id()]);
    assert_eq!(activity(false).await, vec![asking.id()]);

    chats.delete(owner, asking.id()).await.unwrap();
    let left = chats.get(owner, asked.id()).await.unwrap().unwrap();
    assert_eq!(left.caller_chat_id(), None);
}
