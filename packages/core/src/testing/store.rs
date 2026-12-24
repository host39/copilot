//! One in-memory store behind every repository port.
//!
//! [`MemoryStore`] implements each repository trait (one file per domain next to this one), so a
//! test passes the same `Arc<MemoryStore>` as every `Arc<dyn ...Repository>` a service needs.
//! Sharing one store lets the fakes follow the database's cross-table rules (cascades, `SET
//! NULL`, usage counts). Reads are scoped by `UserId` exactly like the SQL repositories.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use bytes::Bytes;
use chrono::{DateTime, Utc};

use crate::domains::access::Audience;
use crate::domains::chat::{Chat, HistorySummary, Message, TurnContext};
use crate::domains::file::{DocumentPage, FileOwner, StoredFile};
use crate::domains::note::Note;
use crate::domains::persona::Persona;
use crate::domains::provider::Model;
use crate::domains::schedule::Schedule;
use crate::domains::settings::UserSettings;
use crate::domains::tool::{SignInFlow, ToolServer};
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::errors::DomainError;
use crate::shared::ids::{
    ChatId, FileId, ModelId, NoteId, PersonaId, ProviderId, ScheduleId, ToolServerId, UserId,
};

#[cfg(feature = "rag")]
pub(crate) type NoteVector = (Option<DateTime<Utc>>, Option<Vec<f32>>);

pub struct MemoryStore {
    clock: Arc<dyn Clock>,
    tables: Mutex<Tables>,
}

/// The stored rows, keyed by id. `BTreeMap` keeps iteration in id order, which for v7 ids is
/// creation order.
#[derive(Default)]
pub(crate) struct Tables {
    pub(crate) settings: HashMap<UserId, UserSettings>,
    pub(crate) providers: BTreeMap<ProviderId, ProviderRow>,
    pub(crate) models: BTreeMap<ModelId, Model>,
    /// Keyed by connection and deployment id.
    pub(crate) deployments: BTreeMap<(ProviderId, String), String>,
    pub(crate) personas: BTreeMap<PersonaId, Persona>,
    pub(crate) files: BTreeMap<FileId, (StoredFile, Bytes)>,
    pub(crate) tool_servers: BTreeMap<ToolServerId, ToolServer>,
    pub(crate) sign_in_flows: BTreeMap<uuid::Uuid, SignInFlow>,
    /// What each `catch_up` brings from another copy of the data.
    pub(crate) arriving: VecDeque<Option<ToolServer>>,
    pub(crate) schedules: BTreeMap<ScheduleId, Schedule>,
    pub(crate) chats: BTreeMap<ChatId, Chat>,
    /// Keyed by `seq`, so iteration is message order.
    pub(crate) messages: BTreeMap<u64, Message>,
    pub(crate) next_seq: u64,
    #[cfg(feature = "memory")]
    pub(crate) memories: BTreeMap<crate::shared::ids::MemoryId, crate::domains::memory::Memory>,
    /// `chat_memories`: memories turned off in a chat.
    #[cfg(feature = "memory")]
    pub(crate) memories_off: BTreeSet<(ChatId, crate::shared::ids::MemoryId)>,
    #[cfg(feature = "retrieval")]
    pub(crate) chat_access:
        BTreeMap<crate::domains::retrieval::Reader, crate::domains::retrieval::ChatAccess>,
    #[cfg(feature = "plugins")]
    pub(crate) plugin_sources:
        BTreeMap<crate::shared::ids::PluginSourceId, crate::domains::plugin::PluginSource>,
    #[cfg(feature = "plugins")]
    pub(crate) plugins: BTreeMap<crate::shared::ids::PluginId, crate::domains::plugin::Plugin>,
    #[cfg(feature = "plugins")]
    pub(crate) plugin_modules: BTreeMap<crate::shared::ids::PluginId, Vec<u8>>,
    /// `persona_plugins`: a persona's own choices.
    #[cfg(feature = "plugins")]
    pub(crate) persona_plugins: BTreeMap<(PersonaId, crate::shared::ids::PluginId), bool>,
    #[cfg(feature = "retrieval")]
    pub(crate) file_chunks: BTreeMap<FileId, Vec<crate::domains::retrieval::Piece>>,
    /// `vectors.models`: the one in use.
    #[cfg(feature = "rag")]
    pub(crate) vector_model: Option<crate::domains::document::ModelTag>,
    #[cfg(feature = "rag")]
    pub(crate) vectors: BTreeMap<(FileId, u32), Option<Vec<f32>>>,
    /// `vectors.files`.
    #[cfg(feature = "rag")]
    pub(crate) vector_files: BTreeSet<FileId>,
    /// `vectors.notes`: when the note it was given for was corrected, and the vector.
    #[cfg(feature = "rag")]
    pub(crate) note_vectors: BTreeMap<NoteId, NoteVector>,
    pub(crate) document_pages: BTreeMap<FileId, Vec<DocumentPage>>,
    pub(crate) chat_summaries: HashMap<ChatId, HistorySummary>,
    /// `notes`, and whether the user deleted them.
    pub(crate) notes: BTreeMap<NoteId, (Note, bool)>,
    pub(crate) turn_contexts: BTreeMap<(ChatId, [u8; 32]), (UserId, TurnContext)>,
    /// The two `auth.users` columns Copilot reads (`ScheduleRepository::due`).
    pub(crate) users: HashMap<UserId, Owner>,
    /// `model_grants`.
    pub(crate) model_grants: BTreeSet<(ModelId, UserId)>,
    /// `tool_server_grants`.
    pub(crate) server_grants: BTreeSet<(ToolServerId, UserId)>,
    /// `tool_server_credentials`: own headers and sign-in, by server and user.
    pub(crate) credentials: BTreeMap<(ToolServerId, UserId), Credentials>,
}

/// `providers`: whether the connection is in the providers file, and who may use it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ProviderRow {
    pub(crate) in_use: bool,
    pub(crate) audience: Option<Audience>,
}

/// A user's own credentials for a shared tool server.
#[derive(Clone, Debug, Default)]
pub(crate) struct Credentials {
    pub(crate) headers: Option<Vec<u8>>,
    pub(crate) sign_in: Option<crate::domains::tool::SignIn>,
}

/// A rsauth user as `ScheduleRepository::due` sees it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Owner {
    pub(crate) is_admin: bool,
    pub(crate) disabled: bool,
}

impl MemoryStore {
    /// `clock` stamps rows that the repositories create themselves (model sync).
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            tables: Mutex::new(Tables::default()),
        }
    }

    /// Records a rsauth user's role for `ScheduleRepository::due`. Owners never added count
    /// as active plain users.
    pub fn add_user(&self, actor: &Actor) {
        self.tables().users.insert(
            actor.user_id,
            Owner {
                is_admin: actor.is_admin,
                disabled: false,
            },
        );
    }

    /// Sets `auth.users.disabled_at`: the scheduler skips the user's schedules.
    pub fn disable_user(&self, user: UserId) {
        self.tables().users.entry(user).or_default().disabled = true;
    }

    pub(crate) fn tables(&self) -> MutexGuard<'_, Tables> {
        self.tables.lock().expect("memory store lock")
    }

    pub(crate) fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }
}

impl Tables {
    /// Whether `user` may use `model`: its connection is for everyone, or it was granted to them.
    pub(crate) fn usable_model(&self, user: UserId, model: &Model) -> bool {
        match self
            .providers
            .get(&model.provider_id())
            .and_then(|row| row.audience)
        {
            Some(Audience::Everyone) => true,
            Some(Audience::Selected) => self.model_grants.contains(&(model.id(), user)),
            None => false,
        }
    }

    /// Whether `user` may use `server`: their own, or a shared one granted to them.
    pub(crate) fn usable_server(&self, user: UserId, server: &ToolServer) -> bool {
        server.user_id() == user
            || match server.audience() {
                Some(Audience::Everyone) => true,
                Some(Audience::Selected) => self.server_grants.contains(&(server.id(), user)),
                None => false,
            }
    }

    /// The composite keys of a reference: a server of `user`'s own or a shared one.
    pub(crate) fn referable_server(&self, user: UserId, id: ToolServerId) -> bool {
        self.tool_servers
            .get(&id)
            .is_some_and(|server| server.user_id() == user || server.shared())
    }

    /// Deletes a persona and what cascades with it: its chats (with their messages and
    /// attachments), files, and schedules.
    pub(crate) fn delete_persona(&mut self, id: PersonaId) {
        self.personas.remove(&id);
        let own: Vec<PersonaId> = self
            .personas
            .values()
            .filter(|persona| persona.role().parent_id == Some(id))
            .map(Persona::id)
            .collect();
        for agent in own {
            self.delete_persona(agent);
        }
        let chats: Vec<ChatId> = self
            .chats
            .values()
            .filter(|chat| chat.persona_id() == id)
            .map(Chat::id)
            .collect();
        for chat in chats {
            self.delete_chat(chat);
        }
        self.files
            .retain(|_, (file, _)| file.owner() != FileOwner::Persona(id));
        let schedules: Vec<ScheduleId> = self
            .schedules
            .values()
            .filter(|schedule| schedule.persona_id() == id)
            .map(Schedule::id)
            .collect();
        for schedule in schedules {
            self.delete_schedule(schedule);
        }
    }
}

/// The error a primary key collision gives.
pub(crate) fn duplicate(table: &str) -> DomainError {
    DomainError::Internal {
        key: format!("testing.{table}.insert.duplicate"),
        source: None,
    }
}
