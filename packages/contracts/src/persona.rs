//! `/personas`: whom the user talks to. A persona is an assistant or an agent, with its
//! instructions, files, default model, reasoning and tools for all of its chats.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::file::Capacity;
use crate::shared::{BuiltinTool, ReasoningLevel};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum PersonaKind {
    /// Looks after an area, and may have agents of its own.
    Assistant,
    /// Does one narrow job and asks nobody.
    Agent,
}

/// A persona (lists, writes, and the base of [`PersonaDetailsResponse`]).
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PersonaResponse {
    pub id: Uuid,
    pub name: String,
    /// One emoji, or empty.
    pub icon: String,
    /// The persona's system prompt.
    pub instructions: String,
    pub default_model_id: Option<Uuid>,
    /// `null`: the model's default.
    pub reasoning: Option<ReasoningLevel>,
    pub builtin_tools: Vec<BuiltinTool>,
    /// Tool servers every chat of the persona uses (a chat can add or remove servers).
    pub tool_server_ids: Vec<Uuid>,
    pub pinned: bool,
    pub kind: PersonaKind,
    /// Only an assistant can be: it may ask every assistant without privileges and every shared
    /// agent, and set them up.
    pub privileged: bool,
    /// The assistant whose own agent this is; `null` for every assistant and shared agent.
    pub parent_id: Option<Uuid>,
    /// What it is for, which is how a model picks it. May be empty.
    pub purpose: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// `GET /personas/{id}`: the persona plus its capacity bar.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PersonaDetailsResponse {
    #[serde(flatten)]
    pub persona: PersonaResponse,
    pub capacity: Capacity,
}

/// `POST /personas`. Every field but `name` has a default (empty, none, or off, and `assistant`).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct CreatePersonaRequest {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<ReasoningLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builtin_tools: Option<Vec<BuiltinTool>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_server_ids: Option<Vec<Uuid>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<PersonaKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub privileged: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Uuid>,
    /// One line, at most 300 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

/// `PATCH /personas/{id}`: only the given fields change; `null` clears the nullable ones.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct UpdatePersonaRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::patch::nullable"
    )]
    pub default_model_id: Option<Option<Uuid>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::patch::nullable"
    )]
    pub reasoning: Option<Option<ReasoningLevel>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builtin_tools: Option<Vec<BuiltinTool>>,
    /// Replaces the persona's tool servers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_server_ids: Option<Vec<Uuid>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<PersonaKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub privileged: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::patch::nullable"
    )]
    pub parent_id: Option<Option<Uuid>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_needs_only_a_name() {
        let request: CreatePersonaRequest =
            serde_json::from_value(serde_json::json!({ "name": "Research" })).expect("valid body");
        assert_eq!(
            request,
            CreatePersonaRequest {
                name: "Research".to_owned(),
                ..CreatePersonaRequest::default()
            }
        );
        let missing = serde_json::from_value::<CreatePersonaRequest>(serde_json::json!({}));
        assert!(missing.is_err());
    }

    #[test]
    fn update_clears_the_default_model_with_null() {
        let request: UpdatePersonaRequest = serde_json::from_value(serde_json::json!({
            "defaultModelId": null,
            "reasoning": "high",
            "toolServerIds": [],
        }))
        .expect("valid body");
        assert_eq!(request.default_model_id, Some(None));
        assert_eq!(request.reasoning, Some(Some(ReasoningLevel::High)));
        assert_eq!(request.tool_server_ids, Some(Vec::new()));
        assert_eq!(request.name, None);
    }
}
