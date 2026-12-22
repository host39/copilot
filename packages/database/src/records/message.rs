//! `UsageRecord` (`messages.usage`), `DetailsRecord` (`messages.details`), and the
//! `provider_state` record (`messages.provider_state`).

use copilot_core::{AnswerDetails, FileId, MemoryId, ModelId, ProviderId, Routing, Source, Usage};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::records::{RecordError, VERSION, check};

/// Token counts of one answer; every count may be missing.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct UsageRecord {
    pub v: u8,
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
    pub reasoning_tokens: Option<u32>,
    pub cache_read_tokens: Option<u32>,
    pub cache_write_tokens: Option<u32>,
}

/// How an answer was served (`AnswerDetails`); every value may be missing, and `tags` and
/// `memories` are empty when none were sent.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct DetailsRecord {
    pub v: u8,
    pub requested_model: Option<String>,
    pub served_model: Option<String>,
    pub api_base: Option<String>,
    pub tags: Vec<String>,
    pub memories: Vec<Uuid>,
    pub sources: Vec<SourceRecord>,
    pub first_token_ms: Option<u32>,
    pub total_ms: Option<u32>,
    pub cost: Option<f64>,
    pub cost_estimated: bool,
    pub routing: RoutingRecord,
}

/// A passage an answer names. The file may be deleted by now.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SourceRecord {
    pub reference: String,
    pub file_id: Uuid,
    pub name: String,
    pub part: u32,
    pub page: Option<u32>,
    pub heading: Option<String>,
    pub scanned: bool,
}

/// LiteLLM's allow-listed routing headers of one answer.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct RoutingRecord {
    pub call_id: Option<String>,
    pub model_id: Option<String>,
    pub api_base: Option<String>,
    pub model_group: Option<String>,
    pub routed_to: Option<String>,
    pub attempted_fallbacks: Option<u32>,
    pub attempted_retries: Option<u32>,
    pub fallback_reason: Option<String>,
    pub overhead_ms: Option<f64>,
    pub duration_ms: Option<f64>,
}

/// Provider-opaque output of an answer, replayed only to the connection (and, for `gemini`, the
/// model) that wrote it. `content` is what the adapter reported; core reads only that. The ids
/// record where it came from even after the connection or model is deleted (the message's own
/// columns then become null).
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ProviderStateRecord {
    pub v: u8,
    pub provider_id: Option<Uuid>,
    pub model_id: Option<Uuid>,
    pub content: Value,
}

impl From<Usage> for UsageRecord {
    fn from(usage: Usage) -> Self {
        Self {
            v: VERSION,
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            reasoning_tokens: usage.reasoning_tokens,
            cache_read_tokens: usage.cache_read_tokens,
            cache_write_tokens: usage.cache_write_tokens,
        }
    }
}

impl TryFrom<UsageRecord> for Usage {
    type Error = RecordError;

    fn try_from(record: UsageRecord) -> Result<Self, Self::Error> {
        check(record.v)?;
        Ok(Self {
            input_tokens: record.input_tokens,
            output_tokens: record.output_tokens,
            reasoning_tokens: record.reasoning_tokens,
            cache_read_tokens: record.cache_read_tokens,
            cache_write_tokens: record.cache_write_tokens,
        })
    }
}

impl From<&AnswerDetails> for DetailsRecord {
    fn from(details: &AnswerDetails) -> Self {
        let routing = &details.routing;
        Self {
            v: VERSION,
            requested_model: details.requested_model.clone(),
            served_model: details.served_model.clone(),
            api_base: details.api_base.clone(),
            tags: details.tags.clone(),
            memories: details.memories.iter().map(|id| id.uuid()).collect(),
            sources: details
                .sources
                .iter()
                .map(|source| SourceRecord {
                    reference: source.reference.clone(),
                    file_id: source.file_id.uuid(),
                    name: source.name.clone(),
                    part: source.part,
                    page: source.page,
                    heading: source.heading.clone(),
                    scanned: source.scanned,
                })
                .collect(),
            first_token_ms: details.first_token_ms,
            total_ms: details.total_ms,
            cost: details.cost,
            cost_estimated: details.cost_estimated,
            routing: RoutingRecord {
                call_id: routing.call_id.clone(),
                model_id: routing.model_id.clone(),
                api_base: routing.api_base.clone(),
                model_group: routing.model_group.clone(),
                routed_to: routing.routed_to.clone(),
                attempted_fallbacks: routing.attempted_fallbacks,
                attempted_retries: routing.attempted_retries,
                fallback_reason: routing.fallback_reason.clone(),
                overhead_ms: routing.overhead_ms,
                duration_ms: routing.duration_ms,
            },
        }
    }
}

impl TryFrom<DetailsRecord> for AnswerDetails {
    type Error = RecordError;

    fn try_from(record: DetailsRecord) -> Result<Self, Self::Error> {
        check(record.v)?;
        let routing = record.routing;
        Ok(Self {
            requested_model: record.requested_model,
            served_model: record.served_model,
            api_base: record.api_base,
            tags: record.tags,
            memories: record.memories.into_iter().map(MemoryId::new).collect(),
            sources: record
                .sources
                .into_iter()
                .map(|source| Source {
                    reference: source.reference,
                    file_id: FileId::new(source.file_id),
                    name: source.name,
                    part: source.part,
                    page: source.page,
                    heading: source.heading,
                    scanned: source.scanned,
                })
                .collect(),
            first_token_ms: record.first_token_ms,
            total_ms: record.total_ms,
            cost: record.cost,
            cost_estimated: record.cost_estimated,
            routing: Routing {
                call_id: routing.call_id,
                model_id: routing.model_id,
                api_base: routing.api_base,
                model_group: routing.model_group,
                routed_to: routing.routed_to,
                attempted_fallbacks: routing.attempted_fallbacks,
                attempted_retries: routing.attempted_retries,
                fallback_reason: routing.fallback_reason,
                overhead_ms: routing.overhead_ms,
                duration_ms: routing.duration_ms,
            },
        })
    }
}

impl ProviderStateRecord {
    /// The state of an answer from `model` on `provider`.
    pub fn new(content: Value, provider: Option<ProviderId>, model: Option<ModelId>) -> Self {
        Self {
            v: VERSION,
            provider_id: provider.map(ProviderId::uuid),
            model_id: model.map(ModelId::uuid),
            content,
        }
    }

    /// What core replays.
    pub fn content(self) -> Result<Value, RecordError> {
        check(self.v)?;
        Ok(self.content)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn usage_round_trips_with_missing_counts() {
        let usage = Usage {
            input_tokens: Some(12),
            output_tokens: Some(3),
            ..Usage::default()
        };
        let json = serde_json::to_value(UsageRecord::from(usage)).unwrap();
        assert_eq!(
            json,
            json!({
                "v": 1,
                "input_tokens": 12,
                "output_tokens": 3,
                "reasoning_tokens": null,
                "cache_read_tokens": null,
                "cache_write_tokens": null,
            })
        );
        let record: UsageRecord = serde_json::from_value(json).unwrap();
        assert_eq!(Usage::try_from(record).unwrap(), usage);
    }

    #[test]
    fn details_round_trip() {
        let details = AnswerDetails {
            requested_model: Some("gpt-5".to_owned()),
            served_model: Some("gpt-5-2026".to_owned()),
            api_base: Some("https://litellm.example.com".to_owned()),
            tags: vec!["restricted".to_owned()],
            memories: vec![MemoryId::generate()],
            first_token_ms: Some(120),
            total_ms: Some(900),
            cost: Some(0.0042),
            cost_estimated: true,
            routing: Routing {
                call_id: Some("call-1".to_owned()),
                attempted_fallbacks: Some(1),
                overhead_ms: Some(2.5),
                ..Routing::default()
            },
            sources: Vec::new(),
        };
        let json = serde_json::to_value(DetailsRecord::from(&details)).unwrap();
        assert_eq!(json["v"], 1);
        assert_eq!(json["served_model"], "gpt-5-2026");
        assert_eq!(json["routing"]["call_id"], "call-1");
        let record: DetailsRecord = serde_json::from_value(json).unwrap();
        assert_eq!(AnswerDetails::try_from(record).unwrap(), details);

        let mut later = serde_json::to_value(DetailsRecord::from(&details)).unwrap();
        later["v"] = json!(2);
        let later: DetailsRecord = serde_json::from_value(later).unwrap();
        assert!(AnswerDetails::try_from(later).is_err());
    }

    #[test]
    fn provider_state_keeps_its_origin_and_gives_core_the_content() {
        let provider = ProviderId::of_key("test");
        let record = ProviderStateRecord::new(json!({"reasoning": "signed"}), Some(provider), None);
        let json = serde_json::to_value(&record).unwrap();
        assert_eq!(json["v"], 1);
        assert_eq!(json["provider_id"], json!(provider.uuid()));
        assert_eq!(json["model_id"], Value::Null);
        let record: ProviderStateRecord = serde_json::from_value(json).unwrap();
        assert_eq!(record.content().unwrap(), json!({"reasoning": "signed"}));
    }
}
