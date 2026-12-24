//! Messages of a chat (`GET /chats/{id}/messages`) and the values the stream events share with
//! them. Provider-opaque data (replay state, provider call ids, tool aliases) never leaves the
//! server.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

/// Who wrote a message. A `tool` message holds the results of one round of tool calls, in call
/// order.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
    Tool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum MessageStatus {
    /// Still being written by a live run.
    Streaming,
    Complete,
    /// Tool calls wait for the user's decision.
    AwaitingApproval,
    /// Stopped by the user or a shutdown; the partial answer is kept.
    Cancelled,
    /// The run failed; `error` says why.
    Error,
    /// The model declined; `error` holds its explanation.
    Refused,
}

/// Why an answer ended.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    Stop,
    ToolCalls,
    /// The output limit: the UI offers Continue.
    Length,
    Refusal,
    Error,
    Other,
    /// The model asked for tools in the last allowed round: the UI offers Continue.
    ToolLimit,
}

/// The outcome of one tool call.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Ok,
    Error,
    Denied,
    Cancelled,
    Timeout,
}

/// Where a tool call stands with the user.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum Approval {
    /// Ran without asking.
    Auto,
    /// Waits for a decision.
    Pending,
    Approved,
    Denied,
}

/// Token counts the provider reported for one answer; any may be missing.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
    pub reasoning_tokens: Option<u32>,
    pub cache_read_tokens: Option<u32>,
    pub cache_write_tokens: Option<u32>,
}

/// How one assistant answer was served: what Copilot asked for and measured, and what the
/// provider reported. Each assistant message is one provider call (a turn with tool calls has one
/// assistant message per round). Every field may be `null`: answers saved before details were
/// recorded have none at all, and a provider reports only some.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct AnswerDetails {
    /// The remote model id Copilot asked for.
    pub requested_model: Option<String>,
    /// The model the response names (`model` of Chat Completions chunks, Responses
    /// `response.model`, Anthropic `message.model`); a gateway may have changed it.
    pub served_model: Option<String>,
    /// The origin (`scheme://host[:port]`) of the connection's base URL when the answer was
    /// requested; the path, which may carry a credential, is never kept. Only the chat's owner
    /// sees it.
    pub api_base: Option<String>,
    /// The LiteLLM tags the request sent (`x-litellm-tags`); `null` when it sent none.
    pub tags: Option<Vec<String>>,
    /// The ids of the memories the request carried; some may be deleted by now.
    pub memories: Vec<Uuid>,
    /// The passages the text names as `[[reference]]`, in order. Leave out a reference that is
    /// not listed: it is not one Copilot gave the model.
    pub sources: Vec<AnswerSource>,
    /// Milliseconds from sending the request to the first streamed text, reasoning, audio, or
    /// tool call, measured by Copilot.
    pub first_token_ms: Option<u32>,
    /// Milliseconds from sending the request to the end of the answer (or its failure).
    pub total_ms: Option<u32>,
    /// What the call cost in US dollars: what the provider reported (the body's `usage.cost`,
    /// else LiteLLM's `x-litellm-response-cost`), else Copilot's estimate from the model's
    /// `price` in the providers file; `null` when neither is known. A LiteLLM proxy may send no
    /// cost header with a streamed answer.
    pub cost: Option<f64>,
    /// `cost` is Copilot's estimate.
    pub cost_estimated: bool,
    /// What a LiteLLM proxy reported in its response headers, also for a refused request;
    /// `null` when it reported nothing.
    pub litellm: Option<LitellmRouting>,
}

/// A passage of a file that an answer names as what supports it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct AnswerSource {
    /// As it stands in the text between `[[` and `]]`; double brackets may hold several with
    /// commas between them.
    pub reference: String,
    /// The file may be deleted by now.
    pub file_id: Uuid,
    pub name: String,
    /// The passage's place in the file, from 1 (`GET /api/files/{id}/passages/{part}`).
    pub part: u32,
    /// The page of a PDF.
    pub page: Option<u32>,
    /// The heading of a Word file it stands under.
    pub heading: Option<String>,
    /// A model read it from a picture of a scanned page, so it can be wrong.
    pub scanned: bool,
}

/// A LiteLLM proxy's routing headers of one answer: a fixed allow-list, never other headers.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct LitellmRouting {
    /// `x-litellm-call-id`: LiteLLM's id of the request.
    pub call_id: Option<String>,
    /// `x-litellm-model-id`: the deployment that served it.
    pub model_id: Option<String>,
    /// `x-litellm-model-api-base`: the upstream's origin (`scheme://host[:port]`); its path is
    /// never kept.
    pub model_api_base: Option<String>,
    /// `x-litellm-model-group`: the model name the proxy routed.
    pub model_group: Option<String>,
    /// The model name of the deployment in `modelId`, from the proxy's model list (no header
    /// carries it): with a router, the model the request was sent to. Missing when the proxy
    /// did not list the deployment.
    pub routed_to: Option<String>,
    /// `x-litellm-attempted-fallbacks`.
    pub attempted_fallbacks: Option<u32>,
    /// `x-litellm-attempted-retries`.
    pub attempted_retries: Option<u32>,
    /// `x-litellm-fallback-reason`.
    pub fallback_reason: Option<String>,
    /// `x-litellm-overhead-duration-ms`: LiteLLM's own processing time.
    pub overhead_ms: Option<f64>,
    /// `x-litellm-response-duration-ms`: the proxy's time for the call. On a streamed answer it
    /// may cover only the time until the stream started; `totalMs` is Copilot's own measure.
    pub duration_ms: Option<f64>,
}

/// One piece of a tool result. Tool output renders as preformatted text, never as Markdown or
/// HTML.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ResultContent {
    Text {
        text: String,
    },
    /// An image the tool returned, saved as a chat file (`GET /files/{fileId}/content`).
    #[serde(rename_all = "camelCase")]
    Image {
        file_id: Uuid,
    },
    /// A file the tool made for the user, saved as a chat file.
    #[serde(rename_all = "camelCase")]
    File {
        file_id: Uuid,
        name: String,
    },
}

/// How the scheduled run of a report went.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum ReportOutcome {
    Done,
    /// It waits for the user in its own chat.
    AwaitingApproval,
    /// The text says why.
    Failed,
}

/// One part of a message, tagged by `type`.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum MessagePartDto {
    Text {
        text: String,
    },
    /// An attachment, or an image the model drew (a chat file).
    #[serde(rename_all = "camelCase")]
    File {
        file_id: Uuid,
        name: String,
        media_type: String,
    },
    /// Recorded or spoken audio, stored as a chat file.
    #[serde(rename_all = "camelCase")]
    Audio {
        file_id: Uuid,
        format: String,
        /// What the provider transcribed or spoke, when it said.
        transcript: Option<String>,
        duration_ms: Option<u32>,
    },
    /// A reasoning summary; display only.
    Reasoning {
        text: String,
    },
    /// A tool call of an assistant message.
    #[serde(rename_all = "camelCase")]
    ToolCall {
        call_id: Uuid,
        /// `null` for a built-in tool.
        server_id: Option<Uuid>,
        /// The original name, never the alias sent to the model.
        tool_name: String,
        /// The parsed arguments, or the raw text when they are not a JSON object.
        arguments: Value,
        /// The arguments finished streaming.
        complete: bool,
        approval: Approval,
        /// The reason a denial passed to the model.
        deny_reason: Option<String>,
    },
    /// A result in a `tool` message.
    #[serde(rename_all = "camelCase")]
    ToolResult {
        call_id: Uuid,
        status: ToolStatus,
        is_error: bool,
        content: Vec<ResultContent>,
        /// Cut to the result size limit, with a visible note.
        truncated: bool,
    },
    /// A schedule's report in a main thread (a `user` message nobody typed); the answer follows
    /// as text.
    #[serde(rename_all = "camelCase")]
    Report {
        /// The schedule's name and the date.
        title: String,
        /// The run's chat, which may be gone.
        chat_id: Uuid,
        outcome: ReportOutcome,
    },
}

/// A stored message.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct MessageResponse {
    pub id: Uuid,
    pub chat_id: Uuid,
    pub role: Role,
    pub status: MessageStatus,
    /// Assistant messages only.
    pub finish_reason: Option<FinishReason>,
    /// The model that wrote an assistant message.
    pub model_id: Option<Uuid>,
    pub parts: Vec<MessagePartDto>,
    pub usage: Option<Usage>,
    /// How an assistant answer was served; `null` on other messages and on older answers.
    pub details: Option<AnswerDetails>,
    /// Human-readable: why the run failed, or the model's refusal.
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_tagged_by_type_with_camel_case_fields() {
        let call = MessagePartDto::ToolCall {
            call_id: Uuid::nil(),
            server_id: None,
            tool_name: "list_schedules".to_owned(),
            arguments: serde_json::json!({}),
            complete: true,
            approval: Approval::Auto,
            deny_reason: None,
        };
        assert_eq!(
            serde_json::to_value(&call).expect("serializes"),
            serde_json::json!({
                "type": "toolCall",
                "callId": "00000000-0000-0000-0000-000000000000",
                "serverId": null,
                "toolName": "list_schedules",
                "arguments": {},
                "complete": true,
                "approval": "auto",
                "denyReason": null,
            })
        );
        let result = MessagePartDto::ToolResult {
            call_id: Uuid::nil(),
            status: ToolStatus::Timeout,
            is_error: true,
            content: vec![
                ResultContent::Text {
                    text: "The call timed out.".to_owned(),
                },
                ResultContent::Image {
                    file_id: Uuid::nil(),
                },
            ],
            truncated: false,
        };
        assert_eq!(
            serde_json::to_value(&result).expect("serializes"),
            serde_json::json!({
                "type": "toolResult",
                "callId": "00000000-0000-0000-0000-000000000000",
                "status": "timeout",
                "isError": true,
                "content": [
                    { "type": "text", "text": "The call timed out." },
                    { "type": "image", "fileId": "00000000-0000-0000-0000-000000000000" },
                ],
                "truncated": false,
            })
        );
    }

    #[test]
    fn file_and_audio_parts_use_camel_case() {
        let audio = MessagePartDto::Audio {
            file_id: Uuid::nil(),
            format: "wav".to_owned(),
            transcript: Some("Hello".to_owned()),
            duration_ms: Some(1500),
        };
        let json = serde_json::to_value(&audio).expect("serializes");
        assert_eq!(json["type"], "audio");
        assert_eq!(json["durationMs"], 1500);
        assert_eq!(json["fileId"], "00000000-0000-0000-0000-000000000000");
        let file: MessagePartDto = serde_json::from_value(serde_json::json!({
            "type": "file",
            "fileId": "00000000-0000-0000-0000-000000000000",
            "name": "report.pdf",
            "mediaType": "application/pdf",
        }))
        .expect("valid part");
        assert!(matches!(file, MessagePartDto::File { .. }));
    }

    #[test]
    fn details_use_camel_case_and_null_for_what_was_not_reported() {
        let details = AnswerDetails {
            requested_model: Some("gpt-5".to_owned()),
            served_model: Some("gpt-5-2026".to_owned()),
            tags: Some(vec!["restricted".to_owned()]),
            first_token_ms: Some(120),
            cost: Some(0.5),
            litellm: Some(LitellmRouting {
                call_id: Some("c1".to_owned()),
                attempted_fallbacks: Some(1),
                overhead_ms: Some(2.5),
                ..LitellmRouting::default()
            }),
            ..AnswerDetails::default()
        };
        assert_eq!(
            serde_json::to_value(&details).expect("serializes"),
            serde_json::json!({
                "requestedModel": "gpt-5",
                "servedModel": "gpt-5-2026",
                "apiBase": null,
                "tags": ["restricted"],
                "memories": [],
                "sources": [],
                "firstTokenMs": 120,
                "totalMs": null,
                "cost": 0.5,
                "costEstimated": false,
                "litellm": {
                    "callId": "c1",
                    "modelId": null,
                    "modelApiBase": null,
                    "modelGroup": null,
                    "routedTo": null,
                    "attemptedFallbacks": 1,
                    "attemptedRetries": null,
                    "fallbackReason": null,
                    "overheadMs": 2.5,
                    "durationMs": null,
                },
            })
        );
    }

    #[test]
    fn statuses_and_reasons_are_snake_case() {
        assert_eq!(
            serde_json::to_value((MessageStatus::AwaitingApproval, FinishReason::ToolLimit))
                .expect("serializes"),
            serde_json::json!(["awaiting_approval", "tool_limit"])
        );
        assert_eq!(
            serde_json::to_value((FinishReason::ToolCalls, Role::Tool, Approval::Pending))
                .expect("serializes"),
            serde_json::json!(["tool_calls", "tool", "pending"])
        );
    }
}
