//! `/specialists` and `/projects/{id}/specialist`: the user's own assistants, and the projects that
//! chats hand work to. Served while the server has the `specialists` feature on
//! (`GET /capabilities`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum SpecialistTier {
    /// Talks to the user under a name and with a personality of its own.
    Assistant,
    /// Coordinates one domain, with experts of its own.
    Agent,
    /// Does one narrow job and asks nobody.
    Expert,
}

/// A project's role. Its instructions, model, tools, files, and access are the project's.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct SpecialistResponse {
    pub project_id: Uuid,
    /// The project's name.
    pub name: String,
    pub tier: SpecialistTier,
    /// The agent (by project) whose private expert this is; `null` for every other
    /// role, and for an expert everyone may ask.
    pub parent_id: Option<Uuid>,
    /// What it is for, which is how a model picks it. May be empty for an assistant.
    pub purpose: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// `PUT /projects/{id}/specialist`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct SpecialistRequest {
    pub tier: SpecialistTier,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Uuid>,
    /// One line, at most 300 characters. Only an assistant may leave it empty.
    pub purpose: String,
}
