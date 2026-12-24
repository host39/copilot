//! In-memory `PersonaRepository`.

use std::cmp::Reverse;

use async_trait::async_trait;

use crate::domains::chat::{Chat, ChatParts};
use crate::domains::persona::{Persona, PersonaRepository};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{PersonaId, UserId};
use crate::testing::store::{MemoryStore, Tables, duplicate};

#[async_trait]
impl PersonaRepository for MemoryStore {
    async fn list(&self, user: UserId) -> DomainResult<Vec<Persona>> {
        let tables = self.tables();
        let mut personas: Vec<Persona> = tables
            .personas
            .values()
            .filter(|persona| persona.user_id() == user)
            .cloned()
            .collect();
        personas.sort_by_key(|persona| Reverse((persona.updated_at(), persona.id())));
        Ok(personas)
    }

    async fn get(&self, user: UserId, id: PersonaId) -> DomainResult<Option<Persona>> {
        let tables = self.tables();
        Ok(tables
            .personas
            .get(&id)
            .filter(|persona| persona.user_id() == user)
            .cloned())
    }

    async fn insert(&self, persona: &Persona) -> DomainResult<()> {
        let mut tables = self.tables();
        if tables.personas.contains_key(&persona.id()) {
            return Err(duplicate("personas"));
        }
        tables.check_references(persona)?;
        tables.personas.insert(persona.id(), persona.clone());
        Ok(())
    }

    async fn insert_first(&self, persona: &Persona) -> DomainResult<()> {
        let mut tables = self.tables();
        tables
            .personas
            .entry(persona.id())
            .or_insert_with(|| persona.clone());
        Ok(())
    }

    async fn update(&self, persona: &Persona) -> DomainResult<()> {
        let mut tables = self.tables();
        tables.check_references(persona)?;
        if let Some(stored) = tables.personas.get_mut(&persona.id())
            && stored.user_id() == persona.user_id()
        {
            *stored = persona.clone();
            let main = Chat::main(persona, persona.updated_at()).id();
            if let Some(chat) = tables.chats.get_mut(&main) {
                *chat = Chat::restore(ChatParts {
                    title: persona.name().to_owned(),
                    ..chat.to_parts()
                });
            }
        }
        Ok(())
    }

    async fn delete(&self, user: UserId, id: PersonaId) -> DomainResult<bool> {
        let mut tables = self.tables();
        if !tables
            .personas
            .get(&id)
            .is_some_and(|persona| persona.user_id() == user)
        {
            return Ok(false);
        }
        tables.delete_persona(id);
        Ok(true)
    }
}

impl Tables {
    /// The foreign keys of `default_model_id` and `tool_server_id`: the user's own model and
    /// servers, or shared ones.
    fn check_references(&self, persona: &Persona) -> DomainResult<()> {
        let user = persona.user_id();
        let model_ok = persona
            .default_model_id()
            .is_none_or(|model| self.models.contains_key(&model));
        if !model_ok {
            return Err(foreign_key("default-model"));
        }
        let servers_ok = persona
            .tool_server_ids()
            .iter()
            .all(|server| self.referable_server(user, *server));
        if !servers_ok {
            return Err(foreign_key("tool-server"));
        }
        Ok(())
    }
}

fn foreign_key(reference: &str) -> DomainError {
    DomainError::Internal {
        key: format!("testing.personas.foreign-key.{reference}"),
        source: None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::ports::clock::Clock;
    use crate::shared::ids::ModelId;
    use crate::testing::{FixedClock, actor};

    #[tokio::test]
    async fn rejects_a_default_model_the_owner_does_not_have_like_the_foreign_key() {
        let clock = Arc::new(FixedClock::default());
        let store = MemoryStore::new(clock.clone());
        let persona = Persona::create(actor().user_id, "Work", clock.now())
            .unwrap()
            .with_default_model(Some(ModelId::generate()));
        let error = PersonaRepository::insert(&store, &persona)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "INTERNAL_ERROR");
        let stored = PersonaRepository::get(&store, persona.user_id(), persona.id())
            .await
            .unwrap();
        assert!(stored.is_none());
    }
}
