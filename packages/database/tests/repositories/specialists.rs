use copilot_core::{
    Chat, ChatQuery, ChatRepository, Project, ProjectRepository, Specialist, SpecialistRepository,
    Tier, UserId,
};
use copilot_database::{DbPool, PgStore};

use crate::{at, store, user};

async fn project(store: &PgStore, owner: UserId, name: &str) -> Project {
    let project = Project::create(owner, name, at(0)).unwrap();
    ProjectRepository::insert(store, &project).await.unwrap();
    project
}

fn role(project: &Project, tier: Tier, parent: Option<&Project>) -> Specialist {
    Specialist {
        project_id: project.id(),
        user_id: project.user_id(),
        name: project.name().to_owned(),
        tier,
        parent_id: parent.map(Project::id),
        purpose: "Knows things".to_owned(),
        created_at: at(1),
        updated_at: at(1),
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn roles_are_saved_and_go_with_their_agent(pool: DbPool) {
    let store = store(pool).await;
    let roles: &dyn SpecialistRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let health = project(&store, owner, "Health").await;
    let meals = project(&store, owner, "Meals").await;
    let research = project(&store, owner, "Research").await;
    let luna = project(&store, owner, "Luna").await;
    let agent = role(&health, Tier::Agent, None);
    let private = role(&meals, Tier::Expert, Some(&health));
    let general = role(&research, Tier::Expert, None);
    let assistant = Specialist {
        purpose: String::new(),
        ..role(&luna, Tier::Assistant, None)
    };
    for specialist in [&general, &agent, &private, &assistant] {
        roles.save(specialist).await.unwrap();
    }
    let all = roles.list(owner).await.unwrap();
    assert_eq!(
        all,
        [agent.clone(), assistant.clone(), private, general.clone()]
    );
    assert!(roles.list(other).await.unwrap().is_empty());

    let changed = Specialist {
        purpose: "Meals and workouts".to_owned(),
        created_at: at(5),
        updated_at: at(5),
        ..agent
    };
    roles.save(&changed).await.unwrap();
    let kept = roles.list(owner).await.unwrap().remove(0);
    assert_eq!(kept.purpose, "Meals and workouts");
    assert_eq!((kept.created_at, kept.updated_at), (at(1), at(5)));

    let fresh = project(&store, owner, "Fresh").await;
    let stolen = Specialist {
        user_id: other,
        ..role(&fresh, Tier::Agent, None)
    };
    assert!(roles.save(&stolen).await.is_err(), "another user's project");
    let stolen = Specialist {
        user_id: other,
        purpose: "Stolen".to_owned(),
        ..changed
    };
    let _ = roles.save(&stolen).await;
    assert!(roles.list(other).await.unwrap().is_empty());
    assert_eq!(roles.list(owner).await.unwrap()[0], kept);
    assert!(!roles.delete(other, health.id()).await.unwrap());
    assert!(roles.delete(owner, health.id()).await.unwrap());
    assert_eq!(roles.list(owner).await.unwrap(), [assistant, general]);
    let plain = ProjectRepository::get(&store, owner, meals.id()).await;
    assert!(plain.unwrap().is_some(), "the project stays");
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_specialists_chat_names_the_one_that_asked(pool: DbPool) {
    let store = store(pool).await;
    let chats: &dyn ChatRepository = &store;
    let owner = user(&store).await;
    let health = project(&store, owner, "Health").await;
    let asking = Chat::create(owner, at(1));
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
