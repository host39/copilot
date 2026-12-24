//! Personal settings use cases.

use std::sync::Arc;

use crate::domains::settings::entities::{Switches, UserSettings};
use crate::domains::settings::ports::SettingsRepository;
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::errors::DomainResult;

/// Input of [`SettingsService::update`]; `None` keeps a setting.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SettingsUpdate {
    pub instructions: Option<String>,
    pub message_tokens: Option<u32>,
    pub memories: Option<bool>,
    pub propose_memories: Option<bool>,
    pub search: Option<bool>,
    pub documents: Option<bool>,
    pub specialists: Option<bool>,
    pub plugins: Option<bool>,
    pub statistics: Option<bool>,
}

/// The caller's personal settings. Account, session, and user administration operations are
/// rsauth's `AuthService` and `AdminService`.
#[derive(Clone)]
pub struct SettingsService {
    settings: Arc<dyn SettingsRepository>,
    clock: Arc<dyn Clock>,
}

impl SettingsService {
    pub fn new(settings: Arc<dyn SettingsRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { settings, clock }
    }

    /// The caller's settings; empty instructions when no row exists yet.
    pub async fn get(&self, actor: &Actor) -> DomainResult<UserSettings> {
        let stored = self.settings.get(actor.user_id).await?;
        Ok(stored.unwrap_or_else(|| UserSettings::empty(actor.user_id, self.clock.now())))
    }

    /// Changes the given settings (upsert). The first save creates the row, so registration in
    /// rsauth needs no hook into Copilot.
    pub async fn update(
        &self,
        actor: &Actor,
        changes: SettingsUpdate,
    ) -> DomainResult<UserSettings> {
        let mut settings = self.get(actor).await?;
        if changes == SettingsUpdate::default() {
            return Ok(settings);
        }
        let now = self.clock.now();
        if let Some(instructions) = &changes.instructions {
            settings = settings.with_instructions(instructions, now);
        }
        if let Some(tokens) = changes.message_tokens {
            settings = settings.with_message_tokens(tokens, now)?;
        }
        let saved = settings.switches();
        settings = settings.with_switches(
            Switches {
                memories: changes.memories.unwrap_or(saved.memories),
                propose_memories: changes.propose_memories.unwrap_or(saved.propose_memories),
                search: changes.search.unwrap_or(saved.search),
                documents: changes.documents.unwrap_or(saved.documents),
                specialists: changes.specialists.unwrap_or(saved.specialists),
                plugins: changes.plugins.unwrap_or(saved.plugins),
                statistics: changes.statistics.unwrap_or(saved.statistics),
            },
            now,
        );
        self.settings.save(&settings).await?;
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;
    use crate::shared::errors::DomainError;
    use crate::testing::{FixedClock, MemoryStore, actor};

    fn instructions(text: &str) -> SettingsUpdate {
        SettingsUpdate {
            instructions: Some(text.to_owned()),
            ..SettingsUpdate::default()
        }
    }

    fn service() -> (SettingsService, Arc<MemoryStore>, Arc<FixedClock>) {
        let clock = Arc::new(FixedClock::default());
        let store = Arc::new(MemoryStore::new(clock.clone()));
        (
            SettingsService::new(store.clone(), clock.clone()),
            store,
            clock,
        )
    }

    #[tokio::test]
    async fn reads_empty_instructions_without_a_row() {
        let (service, store, clock) = service();
        let caller = actor();
        let settings = service.get(&caller).await.unwrap();
        assert_eq!(settings.instructions(), "");
        assert_eq!(settings.user_id(), caller.user_id);
        assert_eq!(settings.created_at(), clock.now());
        let stored = SettingsRepository::get(store.as_ref(), caller.user_id)
            .await
            .unwrap();
        assert!(stored.is_none(), "reading never writes a row");
    }

    #[tokio::test]
    async fn each_change_keeps_the_other_settings() {
        let (service, store, _clock) = service();
        let caller = actor();
        let empty = service
            .update(&caller, SettingsUpdate::default())
            .await
            .unwrap();
        assert!(empty.switches().memories, "on until turned off");
        assert!(
            SettingsRepository::get(store.as_ref(), caller.user_id)
                .await
                .unwrap()
                .is_none(),
            "an empty change writes no row"
        );
        service
            .update(&caller, instructions("Be brief."))
            .await
            .unwrap();
        let off = SettingsUpdate {
            memories: Some(false),
            ..SettingsUpdate::default()
        };
        let saved = service.update(&caller, off).await.unwrap();
        assert_eq!(saved.instructions(), "Be brief.");
        assert!(!saved.switches().memories);
        let more = SettingsUpdate {
            message_tokens: Some(100_000),
            ..SettingsUpdate::default()
        };
        let saved = service.update(&caller, more).await.unwrap();
        assert_eq!(saved.message_tokens(), 100_000);
        assert!(!saved.switches().memories);
        for tokens in [0, 9_999, 1_000_001] {
            let wrong = SettingsUpdate {
                message_tokens: Some(tokens),
                ..SettingsUpdate::default()
            };
            let refused = service.update(&caller, wrong).await.unwrap_err();
            assert!(matches!(refused, DomainError::Validation { .. }));
        }
    }

    #[tokio::test]
    async fn creates_the_row_on_first_update_and_keeps_created_at() {
        let (service, _store, clock) = service();
        let caller = actor();
        let created = clock.now();
        service
            .update(&caller, instructions("  Answer in French.  "))
            .await
            .unwrap();

        clock.advance(Duration::minutes(5));
        let updated = service
            .update(&caller, instructions("Answer in German."))
            .await
            .unwrap();
        assert_eq!(updated.instructions(), "Answer in German.");
        assert_eq!(updated.created_at(), created);
        assert_eq!(updated.updated_at(), clock.now());

        let read = service.get(&caller).await.unwrap();
        assert_eq!(read, updated);
    }

    #[tokio::test]
    async fn keeps_users_apart() {
        let (service, _store, _clock) = service();
        let alice = actor();
        let bob = actor();
        service
            .update(&alice, instructions("Alice's rules"))
            .await
            .unwrap();
        assert_eq!(service.get(&bob).await.unwrap().instructions(), "");
        assert_eq!(
            service.get(&alice).await.unwrap().instructions(),
            "Alice's rules"
        );
    }
}
