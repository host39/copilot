//! Persona use cases.

use std::sync::Arc;

use chrono::{DateTime, Utc};

use crate::domains::persona::entities::{Persona, PersonaKind, Role};
use crate::domains::persona::ports::PersonaRepository;
use crate::domains::provider::ModelRepository;
use crate::domains::tool::ToolServerRepository;
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::builtin_tool::BuiltinTool;
use crate::shared::constants::PERSONAS_MAX;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ModelId, PersonaId, ToolServerId, UserId};
use crate::shared::reasoning::ReasoningLevel;

/// The user's personas, the first assistant among them.
async fn all(
    personas: &dyn PersonaRepository,
    user: UserId,
    now: DateTime<Utc>,
) -> DomainResult<Vec<Persona>> {
    let all = personas.list(user).await?;
    if !all.is_empty() {
        return Ok(all);
    }
    personas.insert_first(&Persona::first(user, now)).await?;
    personas.list(user).await
}

/// Whom a new chat or schedule is with: the user's `picked` one, or the oldest privileged
/// assistant.
pub(crate) async fn with_persona(
    personas: &dyn PersonaRepository,
    user: UserId,
    picked: Option<PersonaId>,
    now: DateTime<Utc>,
) -> DomainResult<Persona> {
    if let Some(id) = picked {
        return personas.get(user, id).await?.ok_or_else(|| not_found(id));
    }
    all(personas, user, now)
        .await?
        .into_iter()
        .filter(Persona::privileged)
        .min_by_key(|persona| (persona.created_at(), persona.id()))
        .ok_or_else(|| DomainError::internal("core.personas.home.missing", "no assistant"))
}

/// Input of [`PersonaService::create`].
#[derive(Clone, Debug, Default)]
pub struct NewPersona {
    pub name: String,
    pub icon: String,
    pub instructions: String,
    pub default_model_id: Option<ModelId>,
    pub reasoning: Option<ReasoningLevel>,
    /// `None` starts with the ones that are on by default.
    pub builtin_tools: Option<Vec<BuiltinTool>>,
    pub tool_server_ids: Vec<ToolServerId>,
    pub pinned: bool,
    pub role: Role,
}

/// Input of [`PersonaService::update`]; `None` keeps a field, and the inner `Option` clears the
/// default model or the reasoning level.
#[derive(Clone, Debug, Default)]
pub struct PersonaUpdate {
    pub name: Option<String>,
    pub icon: Option<String>,
    pub instructions: Option<String>,
    pub default_model_id: Option<Option<ModelId>>,
    pub reasoning: Option<Option<ReasoningLevel>>,
    pub builtin_tools: Option<Vec<BuiltinTool>>,
    /// Replaces the persona's tool servers.
    pub tool_server_ids: Option<Vec<ToolServerId>>,
    pub pinned: Option<bool>,
    pub kind: Option<PersonaKind>,
    pub privileged: Option<bool>,
    pub parent_id: Option<Option<PersonaId>>,
    pub purpose: Option<String>,
}

#[derive(Clone)]
pub struct PersonaService {
    personas: Arc<dyn PersonaRepository>,
    models: Arc<dyn ModelRepository>,
    servers: Arc<dyn ToolServerRepository>,
    clock: Arc<dyn Clock>,
    /// Whether there is anything but privileged assistants.
    specialists: bool,
}

impl PersonaService {
    pub fn new(
        personas: Arc<dyn PersonaRepository>,
        models: Arc<dyn ModelRepository>,
        servers: Arc<dyn ToolServerRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            personas,
            models,
            servers,
            clock,
            specialists: true,
        }
    }

    /// Whether users may have assistants without privileges, and agents.
    #[must_use]
    pub fn with_specialists(mut self, on: bool) -> Self {
        self.specialists = on;
        self
    }

    /// The user's personas, most recently updated first. An account without any gets its first
    /// assistant, so there is always one to talk to.
    pub async fn list(&self, actor: &Actor) -> DomainResult<Vec<Persona>> {
        let mut all = self.all(actor).await?;
        all.retain(|persona| self.specialists || persona.privileged());
        Ok(all)
    }

    async fn all(&self, actor: &Actor) -> DomainResult<Vec<Persona>> {
        all(self.personas.as_ref(), actor.user_id, self.clock.now()).await
    }

    pub async fn get(&self, actor: &Actor, id: PersonaId) -> DomainResult<Persona> {
        self.personas
            .get(actor.user_id, id)
            .await?
            .ok_or_else(|| not_found(id))
    }

    pub async fn create(&self, actor: &Actor, input: NewPersona) -> DomainResult<Persona> {
        self.check_model(actor, input.default_model_id).await?;
        self.check_servers(actor, &input.tool_server_ids).await?;
        let all = self.all(actor).await?;
        if all.len() >= PERSONAS_MAX {
            return Err(DomainError::business_rule(
                format!("You can have at most {PERSONAS_MAX} assistants and agents."),
                "PERSONA_LIMIT",
            ));
        }
        let mut persona = Persona::create(actor.user_id, &input.name, self.clock.now())?
            .with_icon(&input.icon)?
            .with_instructions(&input.instructions)
            .with_default_model(input.default_model_id)
            .with_reasoning(input.reasoning)
            .with_tool_servers(input.tool_server_ids)
            .with_pinned(input.pinned)
            .with_role(input.role)?;
        if let Some(tools) = input.builtin_tools {
            persona = persona.with_builtin_tools(tools);
        }
        self.check_role(&all, &persona)?;
        self.personas.insert(&persona).await?;
        Ok(persona)
    }

    pub async fn update(
        &self,
        actor: &Actor,
        id: PersonaId,
        changes: PersonaUpdate,
    ) -> DomainResult<Persona> {
        let mut persona = self.get(actor, id).await?;
        if let Some(name) = &changes.name {
            persona = persona.with_name(name)?;
        }
        if let Some(icon) = &changes.icon {
            persona = persona.with_icon(icon)?;
        }
        if let Some(instructions) = &changes.instructions {
            persona = persona.with_instructions(instructions);
        }
        if let Some(model) = changes.default_model_id {
            self.check_model(actor, model).await?;
            persona = persona.with_default_model(model);
        }
        if let Some(reasoning) = changes.reasoning {
            persona = persona.with_reasoning(reasoning);
        }
        if let Some(tools) = changes.builtin_tools {
            persona = persona.with_builtin_tools(tools);
        }
        if let Some(servers) = changes.tool_server_ids {
            self.check_servers(actor, &servers).await?;
            persona = persona.with_tool_servers(servers);
        }
        if let Some(pinned) = changes.pinned {
            persona = persona.with_pinned(pinned);
        }
        let role = Role {
            kind: changes.kind.unwrap_or(persona.role().kind),
            privileged: changes.privileged.unwrap_or(persona.privileged()),
            parent_id: changes.parent_id.unwrap_or(persona.role().parent_id),
            purpose: changes
                .purpose
                .unwrap_or_else(|| persona.role().purpose.clone()),
        };
        if role != *persona.role() {
            persona = persona.with_role(role)?;
            self.check_role(&self.all(actor).await?, &persona)?;
        }
        let persona = persona.touched(self.clock.now());
        self.personas.update(&persona).await?;
        Ok(persona)
    }

    /// Deletes the persona with its chats, files, and schedules. The last privileged assistant
    /// stays, and so does one with agents of its own, which would go along.
    pub async fn delete(&self, actor: &Actor, id: PersonaId) -> DomainResult<()> {
        self.check_deletable(actor, id).await?;
        if self.personas.delete(actor.user_id, id).await? {
            Ok(())
        } else {
            Err(not_found(id))
        }
    }

    /// Whether [`PersonaService::delete`] would go through, before anything stops for it.
    pub async fn check_deletable(&self, actor: &Actor, id: PersonaId) -> DomainResult<()> {
        let persona = self.get(actor, id).await?;
        let all = self.all(actor).await?;
        if persona.privileged() {
            check_not_last(&all, id)?;
        }
        check_childless(&all, id)
    }

    /// Whether the role of `persona`, a new or a changed one, fits beside the user's others.
    fn check_role(&self, all: &[Persona], persona: &Persona) -> DomainResult<()> {
        let id = persona.id();
        let role = persona.role();
        let was_privileged = all
            .iter()
            .find(|other| other.id() == id)
            .map(Persona::privileged);
        if !role.privileged {
            if !self.specialists && was_privileged != Some(false) {
                return Err(
                    DomainError::validation("This server has only privileged assistants.")
                        .with_field("privileged"),
                );
            }
            if was_privileged == Some(true) {
                check_not_last(all, id)?;
            }
        }
        if let Some(parent) = role.parent_id
            && !all.iter().any(|other| {
                other.id() == parent
                    && parent != id
                    && other.role().kind == PersonaKind::Assistant
                    && !other.privileged()
            })
        {
            return Err(
                DomainError::validation("Pick one of your assistants without privileges.")
                    .with_field("parentId"),
            );
        }
        if role.privileged || role.kind == PersonaKind::Agent {
            check_childless(all, id)?;
        }
        Ok(())
    }

    /// A default model must be one of the caller's models.
    async fn check_model(&self, actor: &Actor, model: Option<ModelId>) -> DomainResult<()> {
        let Some(id) = model else {
            return Ok(());
        };
        match self.models.get(actor.user_id, id).await? {
            Some(_) => Ok(()),
            None => Err(DomainError::not_found("Model", id.to_string())),
        }
    }

    /// Every tool server must be one of the caller's servers.
    async fn check_servers(&self, actor: &Actor, ids: &[ToolServerId]) -> DomainResult<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let owned = self.servers.list(actor.user_id).await?;
        match ids
            .iter()
            .find(|id| !owned.iter().any(|server| server.id() == **id))
        {
            Some(id) => Err(DomainError::not_found("Tool server", id.to_string())),
            None => Ok(()),
        }
    }
}

fn check_not_last(all: &[Persona], id: PersonaId) -> DomainResult<()> {
    if all
        .iter()
        .any(|other| other.privileged() && other.id() != id)
    {
        Ok(())
    } else {
        Err(DomainError::business_rule(
            "Keep at least one privileged assistant.",
            "LAST_ASSISTANT",
        ))
    }
}

fn check_childless(all: &[Persona], id: PersonaId) -> DomainResult<()> {
    if all.iter().any(|other| other.role().parent_id == Some(id)) {
        Err(DomainError::business_rule(
            "This assistant has agents of its own. Move or delete them first.",
            "ASSISTANT_HAS_AGENTS",
        ))
    } else {
        Ok(())
    }
}

fn not_found(id: PersonaId) -> DomainError {
    DomainError::not_found("Assistant or agent", id.to_string())
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;
    use crate::domains::tool::{NewToolServer, ToolService};
    use crate::shared::net::PrivateNetwork;
    use crate::testing::{
        FakeCipher, FixedClock, MemoryStore, ScriptedToolHost, actor, connections, own_model,
        remote_model,
    };

    struct Fixture {
        service: PersonaService,
        tools: ToolService,
        store: Arc<MemoryStore>,
        clock: Arc<FixedClock>,
    }

    fn fixture() -> Fixture {
        let clock = Arc::new(FixedClock::default());
        let store = Arc::new(MemoryStore::new(clock.clone()));
        let tools = ToolService::new(
            store.clone(),
            Arc::new(ScriptedToolHost::new()),
            Arc::new(FakeCipher::new()),
            clock.clone(),
            PrivateNetwork::Admins,
        );
        Fixture {
            service: PersonaService::new(
                store.clone(),
                store.clone(),
                store.clone(),
                clock.clone(),
            ),
            tools,
            store,
            clock,
        }
    }

    async fn model(f: &Fixture, caller: &Actor) -> ModelId {
        own_model(
            &f.store,
            &connections(),
            caller,
            remote_model("gpt-5.6-terra"),
        )
        .await
    }

    async fn server(f: &Fixture, caller: &Actor) -> ToolServerId {
        let input = NewToolServer {
            name: "GitHub".to_owned(),
            url: "https://mcp.example.com/mcp".to_owned(),
            ..NewToolServer::default()
        };
        f.tools.create(caller, input).await.unwrap().id()
    }

    fn named(name: &str) -> NewPersona {
        NewPersona {
            name: name.to_owned(),
            ..NewPersona::default()
        }
    }

    #[tokio::test]
    async fn creates_a_persona_with_every_setting() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let server = server(&f, &caller).await;
        let input = NewPersona {
            name: " Contracts ".to_owned(),
            icon: "📄".to_owned(),
            instructions: " You review contracts. ".to_owned(),
            default_model_id: Some(model),
            reasoning: Some(ReasoningLevel::High),
            builtin_tools: Some(vec![BuiltinTool::Schedules, BuiltinTool::Schedules]),
            tool_server_ids: vec![server, server],
            pinned: true,
            role: Role::privileged(),
        };
        let persona = f.service.create(&caller, input).await.unwrap();
        assert_eq!(persona.name(), "Contracts");
        assert_eq!(persona.icon(), "📄");
        assert_eq!(persona.instructions(), "You review contracts.");
        assert_eq!(persona.default_model_id(), Some(model));
        assert_eq!(persona.reasoning(), Some(ReasoningLevel::High));
        assert_eq!(persona.builtin_tools(), [BuiltinTool::Schedules]);
        assert_eq!(persona.tool_server_ids(), [server]);
        assert!(persona.pinned());
        assert_eq!(f.service.get(&caller, persona.id()).await.unwrap(), persona);
    }

    #[tokio::test]
    async fn validates_name_and_icon() {
        let f = fixture();
        let error = f.service.create(&actor(), named("  ")).await.unwrap_err();
        assert_eq!(error.to_string(), "Name is required.");
        let input = NewPersona {
            icon: "folder".to_owned(),
            ..named("Work")
        };
        let error = f.service.create(&actor(), input).await.unwrap_err();
        assert_eq!(error.to_string(), "Choose one emoji as the icon.");
    }

    #[tokio::test]
    async fn rejects_another_users_model() {
        let f = fixture();
        let alice = actor();
        let bob = actor();
        let model = model(&f, &alice).await;
        let input = NewPersona {
            default_model_id: Some(model),
            ..named("Work")
        };
        let error = f.service.create(&bob, input).await.unwrap_err();
        assert!(
            matches!(error, DomainError::EntityNotFound { ref entity_name, .. } if entity_name == "Model")
        );

        let persona = f.service.create(&bob, named("Work")).await.unwrap();
        let changes = PersonaUpdate {
            default_model_id: Some(Some(model)),
            ..PersonaUpdate::default()
        };
        let error = f
            .service
            .update(&bob, persona.id(), changes)
            .await
            .unwrap_err();
        assert!(matches!(error, DomainError::EntityNotFound { .. }));
    }

    #[tokio::test]
    async fn rejects_another_users_tool_server() {
        let f = fixture();
        let alice = actor();
        let bob = actor();
        let server = server(&f, &alice).await;
        let input = NewPersona {
            tool_server_ids: vec![server],
            ..named("Work")
        };
        let error = f.service.create(&bob, input).await.unwrap_err();
        assert!(
            matches!(error, DomainError::EntityNotFound { ref entity_name, .. } if entity_name == "Tool server")
        );

        let persona = f.service.create(&bob, named("Work")).await.unwrap();
        let changes = PersonaUpdate {
            tool_server_ids: Some(vec![server]),
            ..PersonaUpdate::default()
        };
        let error = f
            .service
            .update(&bob, persona.id(), changes)
            .await
            .unwrap_err();
        assert!(matches!(error, DomainError::EntityNotFound { .. }));
        let unknown = PersonaUpdate {
            tool_server_ids: Some(vec![ToolServerId::generate()]),
            ..PersonaUpdate::default()
        };
        assert!(f.service.update(&bob, persona.id(), unknown).await.is_err());
    }

    #[tokio::test]
    async fn deleting_a_tool_server_removes_it_from_the_persona() {
        let f = fixture();
        let caller = actor();
        let kept = server(&f, &caller).await;
        let removed = server(&f, &caller).await;
        let input = NewPersona {
            tool_server_ids: vec![removed, kept],
            ..named("Work")
        };
        let persona = f.service.create(&caller, input).await.unwrap();
        f.tools.delete(&caller, removed).await.unwrap();
        let persona = f.service.get(&caller, persona.id()).await.unwrap();
        assert_eq!(persona.tool_server_ids(), [kept]);
    }

    #[tokio::test]
    async fn updates_fields_and_clears_options() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let input = NewPersona {
            default_model_id: Some(model),
            reasoning: Some(ReasoningLevel::Low),
            ..named("Work")
        };
        let persona = f.service.create(&caller, input).await.unwrap();
        f.clock.advance(Duration::minutes(1));
        let changes = PersonaUpdate {
            name: Some("Research".to_owned()),
            icon: Some("🔬".to_owned()),
            instructions: Some("Cite sources.".to_owned()),
            default_model_id: Some(None),
            reasoning: Some(None),
            builtin_tools: Some(vec![BuiltinTool::Schedules]),
            tool_server_ids: Some(vec![]),
            pinned: Some(true),
            ..PersonaUpdate::default()
        };
        let updated = f
            .service
            .update(&caller, persona.id(), changes)
            .await
            .unwrap();
        assert_eq!(updated.name(), "Research");
        assert_eq!(updated.icon(), "🔬");
        assert_eq!(updated.instructions(), "Cite sources.");
        assert_eq!(updated.default_model_id(), None);
        assert_eq!(updated.reasoning(), None);
        assert_eq!(updated.builtin_tools(), [BuiltinTool::Schedules]);
        assert!(updated.pinned());
        assert_eq!(updated.created_at(), persona.created_at());
        assert_eq!(updated.updated_at(), f.clock.now());
        assert_eq!(f.service.get(&caller, persona.id()).await.unwrap(), updated);
    }

    #[tokio::test]
    async fn an_account_starts_with_an_assistant_and_lists_recent_first() {
        let f = fixture();
        let caller = actor();
        let started = f.service.list(&caller).await.unwrap();
        assert_eq!(started, [Persona::first(caller.user_id, f.clock.now())]);
        assert!(started[0].privileged());
        f.clock.advance(Duration::minutes(1));
        let second = f.service.create(&caller, named("Second")).await.unwrap();
        let all = f.service.list(&caller).await.unwrap();
        assert_eq!(all, [second, started[0].clone()], "it is made once");

        let bob = f.service.list(&actor()).await.unwrap();
        assert_ne!(bob[0].id(), started[0].id());
    }

    #[tokio::test]
    async fn one_privileged_assistant_always_stays() {
        let f = fixture();
        let caller = actor();
        let first = f.service.list(&caller).await.unwrap().remove(0);
        let demote = PersonaUpdate {
            privileged: Some(false),
            ..PersonaUpdate::default()
        };
        let demoted = f.service.update(&caller, first.id(), demote.clone()).await;
        assert_eq!(demoted.unwrap_err().code(), "LAST_ASSISTANT");
        let deleted = f.service.delete(&caller, first.id()).await;
        assert_eq!(deleted.unwrap_err().code(), "LAST_ASSISTANT");

        let luna = NewPersona {
            role: Role::privileged(),
            ..named("Luna")
        };
        let luna = f.service.create(&caller, luna).await.unwrap();
        f.service.delete(&caller, first.id()).await.unwrap();
        let left = f.service.list(&caller).await.unwrap();
        assert_eq!(left, [luna], "the first one does not come back");
    }

    #[tokio::test]
    async fn roles_fit_together() {
        let f = fixture();
        let caller = actor();
        let first = f.service.list(&caller).await.unwrap().remove(0).id();
        let health = f.service.create(&caller, named("Health")).await.unwrap();
        let agent = |parent_id| NewPersona {
            role: Role {
                kind: PersonaKind::Agent,
                parent_id,
                ..Role::default()
            },
            ..named("Agent")
        };
        let own = agent(Some(health.id()));
        let meals = f.service.create(&caller, own).await.unwrap();
        for parent in [first, meals.id(), PersonaId::generate()] {
            let refused = f.service.create(&caller, agent(Some(parent))).await;
            assert!(matches!(refused, Err(DomainError::Validation { .. })));
        }
        let stranger = f.service.create(&actor(), agent(Some(health.id()))).await;
        assert!(matches!(stranger, Err(DomainError::Validation { .. })));

        let update = async |id, changes| f.service.update(&caller, id, changes).await;
        for changes in [
            PersonaUpdate {
                kind: Some(PersonaKind::Agent),
                ..PersonaUpdate::default()
            },
            PersonaUpdate {
                privileged: Some(true),
                ..PersonaUpdate::default()
            },
        ] {
            let refused = update(health.id(), changes).await.unwrap_err();
            assert_eq!(refused.code(), "ASSISTANT_HAS_AGENTS");
        }
        let refused = f.service.delete(&caller, health.id()).await.unwrap_err();
        assert_eq!(refused.code(), "ASSISTANT_HAS_AGENTS");
        let shared = PersonaUpdate {
            parent_id: Some(None),
            ..PersonaUpdate::default()
        };
        update(meals.id(), shared).await.unwrap();
        f.service.delete(&caller, health.id()).await.unwrap();
    }

    #[tokio::test]
    async fn without_specialists_there_are_only_privileged_assistants() {
        let f = fixture();
        let caller = actor();
        let health = f.service.create(&caller, named("Health")).await.unwrap();
        let off = f.service.clone().with_specialists(false);
        assert_eq!(
            off.list(&caller).await.unwrap().len(),
            1,
            "Health is hidden"
        );
        assert!(off.create(&caller, named("Money")).await.is_err());
        let rename = PersonaUpdate {
            name: Some("Fitness".to_owned()),
            ..PersonaUpdate::default()
        };
        assert!(off.update(&caller, health.id(), rename).await.is_ok());
        let luna = NewPersona {
            role: Role::privileged(),
            ..named("Luna")
        };
        assert!(off.create(&caller, luna).await.is_ok());
    }

    #[tokio::test]
    async fn the_number_of_personas_is_limited() {
        let f = fixture();
        let caller = actor();
        for _ in 1..PERSONAS_MAX {
            f.service.create(&caller, named("One")).await.unwrap();
        }
        let refused = f.service.create(&caller, named("Two")).await.unwrap_err();
        assert_eq!(refused.code(), "PERSONA_LIMIT");
    }

    #[tokio::test]
    async fn hides_other_users_personas() {
        let f = fixture();
        let alice = actor();
        let bob = actor();
        let persona = f.service.create(&alice, named("Work")).await.unwrap();
        assert_eq!(
            f.service.list(&bob).await.unwrap().len(),
            1,
            "only their own"
        );
        for error in [
            f.service.get(&bob, persona.id()).await.unwrap_err(),
            f.service
                .update(&bob, persona.id(), PersonaUpdate::default())
                .await
                .unwrap_err(),
            f.service.delete(&bob, persona.id()).await.unwrap_err(),
        ] {
            assert!(
                matches!(error, DomainError::EntityNotFound { .. }),
                "{error}"
            );
        }
        assert!(f.service.get(&alice, persona.id()).await.is_ok());
    }

    #[tokio::test]
    async fn deletes_a_persona() {
        let f = fixture();
        let caller = actor();
        let persona = f.service.create(&caller, named("Work")).await.unwrap();
        f.service.delete(&caller, persona.id()).await.unwrap();
        let error = f.service.get(&caller, persona.id()).await.unwrap_err();
        assert!(matches!(error, DomainError::EntityNotFound { .. }));
    }
}
