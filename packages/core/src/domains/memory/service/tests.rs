use serde_json::json;

use super::*;
use crate::domains::chat::RunMode;
use crate::domains::conversation::{Extension, ExtensionTurn, Offer};
use crate::domains::memory::{MEMORY_NOTE, MemorySource, PROPOSE_MEMORY};
use crate::domains::persona::{Persona, PersonaService};
use crate::domains::schedule::OnAsk;
use crate::domains::settings::{Switches, UserSettings};
use crate::shared::constants::MEMORY_MAX_CHARS;
use crate::testing::{FixedClock, MemoryStore, actor};

struct Fixture {
    memories: MemoryService,
    store: Arc<MemoryStore>,
    clock: Arc<FixedClock>,
    user: Actor,
}

fn fixture() -> Fixture {
    let clock = Arc::new(FixedClock::default());
    let store = Arc::new(MemoryStore::new(clock.clone()));
    Fixture {
        memories: MemoryService::new(store.clone(), store.clone(), store.clone(), clock.clone()),
        store,
        clock,
        user: actor(),
    }
}

impl Fixture {
    async fn persona(&self) -> Persona {
        let store = self.store.clone();
        let personas = PersonaService::new(store.clone(), store.clone(), store, self.clock.clone());
        let input = crate::domains::persona::NewPersona {
            name: "Garden".to_owned(),
            ..Default::default()
        };
        personas.create(&self.user, input).await.unwrap()
    }

    async fn chat(&self, persona: Option<PersonaId>) -> Chat {
        let chat = Chat::create(
            self.user.user_id,
            persona.unwrap_or(PersonaId::first(self.user.user_id)),
            self.clock.now(),
        );
        ChatRepository::insert(&*self.store, &chat).await.unwrap();
        chat
    }

    async fn remember(&self, content: &str, persona_id: Option<PersonaId>) -> Memory {
        let input = NewMemory {
            content: content.to_owned(),
            persona_id,
        };
        self.memories.create(&self.user, input).await.unwrap()
    }

    async fn offer(&self, chat: &Chat, switches: Switches, mode: RunMode) -> Offer {
        let settings = self.settings(switches);
        let turn = turn(&self.user, chat, &settings, mode);
        self.memories.offer(&turn).await.unwrap()
    }

    fn settings(&self, switches: Switches) -> UserSettings {
        let now = self.clock.now();
        UserSettings::empty(self.user.user_id, now).with_switches(switches, now)
    }
}

fn turn<'a>(
    actor: &'a Actor,
    chat: &'a Chat,
    settings: &'a UserSettings,
    mode: RunMode,
) -> ExtensionTurn<'a> {
    ExtensionTurn {
        actor,
        chat,
        settings,
        tools: true,
        mode,
        runs: None,
    }
}

fn proposing() -> Switches {
    Switches {
        propose_memories: true,
        ..Switches::default()
    }
}

#[tokio::test]
async fn a_chat_gets_its_users_and_its_personas_memories_only() {
    let f = fixture();
    let persona = f.persona().await;
    let other = f.persona().await;
    let mine = f.remember("  Eats\nno meat. ", None).await;
    assert_eq!(mine.content(), "Eats no meat.", "one line");
    let here = f.remember("The soil is clay.", Some(persona.id())).await;
    f.remember("Another persona.", Some(other.id())).await;
    let off = f.remember("Turned off.", None).await;
    let changes = MemoryUpdate {
        enabled: Some(false),
        ..MemoryUpdate::default()
    };
    f.memories.update(&f.user, off.id(), changes).await.unwrap();

    let chat = f.chat(Some(persona.id())).await;
    let offer = f
        .offer(&chat, Switches::default(), RunMode::Interactive)
        .await;
    assert_eq!(offer.memories, [mine.id(), here.id()]);
    assert_eq!(
        offer.notes,
        [format!(
            "{MEMORY_NOTE}\n- Eats no meat.\n- The soil is clay."
        )]
    );
    assert!(offer.tools.is_empty(), "proposals are off by default");

    let other = f.chat(None).await;
    let offer = f
        .offer(&other, Switches::default(), RunMode::Interactive)
        .await;
    assert_eq!(offer.memories, [mine.id()]);

    let none = Switches {
        memories: false,
        ..proposing()
    };
    let offer = f.offer(&chat, none, RunMode::Interactive).await;
    assert_eq!(offer, Offer::default(), "the user turned memories off");
}

#[tokio::test]
async fn a_memory_is_turned_off_for_one_chat() {
    let f = fixture();
    let memory = f.remember("Eats no meat.", None).await;
    let (one, two) = (f.chat(None).await, f.chat(None).await);
    let left = f
        .memories
        .set_for_chat(&f.user, one.id(), memory.id(), false)
        .await
        .unwrap();
    assert!(!left[0].enabled);
    let switches = Switches::default();
    let offer = f.offer(&one, switches, RunMode::Interactive).await;
    assert_eq!(offer, Offer::default());
    let offer = f.offer(&two, switches, RunMode::Interactive).await;
    assert_eq!(offer.memories, [memory.id()]);

    let stranger = f
        .memories
        .set_for_chat(&actor(), one.id(), memory.id(), true)
        .await;
    assert!(matches!(stranger, Err(DomainError::EntityNotFound { .. })));
}

#[tokio::test]
async fn a_proposal_waits_for_the_user() {
    let f = fixture();
    let chat = f.chat(None).await;
    let offer = f.offer(&chat, proposing(), RunMode::Interactive).await;
    assert_eq!(offer.tools[0].alias.as_str(), PROPOSE_MEMORY);

    let settings = f.settings(proposing());
    let live = turn(&f.user, &chat, &settings, RunMode::Interactive);
    let arguments = json!({"content": "Runs on Sundays."});
    f.memories
        .call(&live, PROPOSE_MEMORY, &arguments)
        .await
        .unwrap()
        .unwrap();
    assert!(f.memories.call(&live, "other", &arguments).await.is_none());
    let offer = f.offer(&chat, proposing(), RunMode::Interactive).await;
    assert!(offer.memories.is_empty(), "not in effect yet");

    let waiting = MemoryQuery {
        accepted: Some(false),
        ..MemoryQuery::default()
    };
    let proposal = f.memories.list(&f.user, &waiting).await.unwrap().remove(0);
    assert_eq!(proposal.parts().source, MemorySource::Model);
    assert_eq!(proposal.parts().chat_id, Some(chat.id()));
    let accept = MemoryUpdate {
        accept: true,
        ..MemoryUpdate::default()
    };
    f.memories
        .update(&f.user, proposal.id(), accept)
        .await
        .unwrap();
    let offer = f.offer(&chat, proposing(), RunMode::Interactive).await;
    assert_eq!(offer.memories, [proposal.id()]);

    let in_persona = json!({"content": "Clay.", "scope": "assistant"});
    let proposed = f.memories.call(&live, PROPOSE_MEMORY, &in_persona).await;
    assert!(proposed.unwrap().is_ok());
    let clay = f.memories.list(&f.user, &waiting).await.unwrap().remove(0);
    assert_eq!(clay.parts().persona_id, Some(chat.persona_id()));
    let alone = RunMode::Unattended {
        on_ask: OnAsk::Deny,
    };
    assert!(f.offer(&chat, proposing(), alone).await.tools.is_empty());
    let unattended = turn(&f.user, &chat, &settings, alone);
    let refused = f
        .memories
        .call(&unattended, PROPOSE_MEMORY, &arguments)
        .await;
    assert!(refused.unwrap().is_err());
}

#[tokio::test]
async fn length_count_and_owner_are_checked() {
    let f = fixture();
    for content in [" ".to_owned(), "x".repeat(MEMORY_MAX_CHARS + 1)] {
        let input = NewMemory {
            content,
            persona_id: None,
        };
        assert!(f.memories.create(&f.user, input).await.is_err());
    }
    let foreign = NewMemory {
        content: "Clay.".to_owned(),
        persona_id: Some(f.persona().await.id()),
    };
    assert!(f.memories.create(&actor(), foreign).await.is_err());

    let mut last = None;
    for number in 0..MEMORIES_PER_LEVEL {
        last = Some(f.remember(&format!("Fact {number}."), None).await);
    }
    let more = NewMemory {
        content: "One more.".to_owned(),
        persona_id: None,
    };
    let refused = f.memories.create(&f.user, more).await.unwrap_err();
    assert_eq!(refused.code(), MEMORY_LIMIT);

    let id = last.unwrap().id();
    let rewrite = MemoryUpdate {
        content: Some("Changed.".to_owned()),
        ..MemoryUpdate::default()
    };
    let changed = f.memories.update(&f.user, id, rewrite.clone()).await;
    assert_eq!(changed.unwrap().content(), "Changed.");
    assert!(f.memories.update(&actor(), id, rewrite).await.is_err());
    assert!(f.memories.delete(&actor(), id).await.is_err());
    f.memories.delete(&f.user, id).await.unwrap();
}
