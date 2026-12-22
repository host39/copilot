//! One in-memory store behind every repository port.
//!
//! [`MemoryStore`] implements each repository trait (one file per domain next to this one), so a
//! test passes the same `Arc<MemoryStore>` as every `Arc<dyn ...Repository>` a service needs.
//! Sharing one store lets the fakes follow the database's cross-table rules (cascades, `SET
//! NULL`, usage counts). Reads are scoped by `UserId` exactly like the SQL repositories.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

use bytes::Bytes;
use chrono::{DateTime, Utc};

use crate::domains::access::Audience;
use crate::domains::chat::{Chat, HistorySummary, Message, MessageParts, TurnContext};
use crate::domains::file::{FileOwner, StoredFile};
use crate::domains::project::Project;
use crate::domains::provider::{Model, Provider, ProviderUsage};
use crate::domains::schedule::Schedule;
use crate::domains::settings::UserSettings;
use crate::domains::tool::{SignInFlow, ToolServer};
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::errors::DomainError;
use crate::shared::ids::{
    ChatId, FileId, ModelId, ProjectId, ProviderId, ScheduleId, ToolServerId, UserId,
};

pub struct MemoryStore {
    clock: Arc<dyn Clock>,
    tables: Mutex<Tables>,
}

/// The stored rows, keyed by id. `BTreeMap` keeps iteration in id order, which for v7 ids is
/// creation order.
#[derive(Default)]
pub(crate) struct Tables {
    pub(crate) settings: HashMap<UserId, UserSettings>,
    pub(crate) providers: BTreeMap<ProviderId, Provider>,
    pub(crate) models: BTreeMap<ModelId, Model>,
    /// Keyed by owner, connection, and deployment id.
    pub(crate) deployments: BTreeMap<(UserId, ProviderId, String), String>,
    pub(crate) projects: BTreeMap<ProjectId, Project>,
    pub(crate) files: BTreeMap<FileId, (StoredFile, Bytes)>,
    pub(crate) tool_servers: BTreeMap<ToolServerId, ToolServer>,
    pub(crate) sign_in_flows: BTreeMap<uuid::Uuid, SignInFlow>,
    pub(crate) schedules: BTreeMap<ScheduleId, Schedule>,
    pub(crate) chats: BTreeMap<ChatId, Chat>,
    /// Keyed by `seq`, so iteration is message order.
    pub(crate) messages: BTreeMap<u64, Message>,
    pub(crate) next_seq: u64,
    pub(crate) chat_summaries: HashMap<ChatId, HistorySummary>,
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
    /// Whether `user` may use `model`: their own, or a shared one granted to them (every model
    /// of a connection shared with everyone).
    pub(crate) fn usable_model(&self, user: UserId, model: &Model) -> bool {
        model.user_id() == user
            || match model.audience() {
                Some(Audience::Everyone) => true,
                Some(Audience::Selected) => self.model_grants.contains(&(model.id(), user)),
                None => false,
            }
    }

    /// Whether `user` may see `provider`: their own, or a shared one with a model they may use.
    pub(crate) fn visible_provider(&self, user: UserId, provider: &Provider) -> bool {
        provider.user_id() == user
            || match provider.audience() {
                Some(Audience::Everyone) => true,
                Some(Audience::Selected) => self.models.values().any(|model| {
                    model.provider_id() == provider.id()
                        && self.model_grants.contains(&(model.id(), user))
                }),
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

    /// The composite keys of a reference: a model of `user`'s own or a shared one.
    pub(crate) fn referable_model(&self, user: UserId, id: ModelId) -> bool {
        self.models
            .get(&id)
            .is_some_and(|model| model.user_id() == user || model.audience().is_some())
    }

    /// The composite keys of a reference: a server of `user`'s own or a shared one.
    pub(crate) fn referable_server(&self, user: UserId, id: ToolServerId) -> bool {
        self.tool_servers
            .get(&id)
            .is_some_and(|server| server.user_id() == user || server.shared())
    }

    /// Nulls every reference to a deleted model (`ON DELETE SET NULL (model_id)`).
    pub(crate) fn clear_model_references(&mut self, model: ModelId) {
        for project in self.projects.values_mut() {
            if project.default_model_id() == Some(model) {
                *project = project.clone().with_default_model(None);
            }
        }
        for schedule in self.schedules.values_mut() {
            if schedule.model_id() == Some(model) {
                *schedule = schedule.clone().with_model(None);
            }
        }
        for chat in self.chats.values_mut() {
            if chat.model_id() == Some(model) {
                *chat = chat.clone().with_model(None);
            }
        }
        for message in self.messages.values_mut() {
            if message.model_id() == Some(model) {
                *message = Message::restore(MessageParts {
                    model_id: None,
                    ..message.to_parts()
                });
            }
        }
    }

    /// Nulls every message reference to a deleted provider (`ON DELETE SET NULL (provider_id)`).
    pub(crate) fn clear_provider_references(&mut self, provider: ProviderId) {
        for message in self.messages.values_mut() {
            if message.provider_id() == Some(provider) {
                *message = Message::restore(MessageParts {
                    provider_id: None,
                    ..message.to_parts()
                });
            }
        }
    }

    /// Rows that reference one of `models`: their owner's, or any user's of shared ones.
    pub(crate) fn model_usage(&self, models: &[ModelId]) -> ProviderUsage {
        let uses = |model: Option<ModelId>| model.is_some_and(|model| models.contains(&model));
        ProviderUsage {
            chats: self
                .chats
                .values()
                .filter(|chat| uses(chat.model_id()))
                .count() as u64,
            projects: self
                .projects
                .values()
                .filter(|project| uses(project.default_model_id()))
                .count() as u64,
            schedules: self
                .schedules
                .values()
                .filter(|schedule| uses(schedule.model_id()))
                .count() as u64,
        }
    }

    /// Deletes a project and what cascades with it: its chats (with their messages and
    /// attachments), files, and schedules.
    pub(crate) fn delete_project(&mut self, id: ProjectId) {
        self.projects.remove(&id);
        let chats: Vec<ChatId> = self
            .chats
            .values()
            .filter(|chat| chat.project_id() == Some(id))
            .map(Chat::id)
            .collect();
        for chat in chats {
            self.delete_chat(chat);
        }
        self.files
            .retain(|_, (file, _)| file.owner() != FileOwner::Project(id));
        let schedules: Vec<ScheduleId> = self
            .schedules
            .values()
            .filter(|schedule| schedule.project_id() == Some(id))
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
