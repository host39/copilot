//! `/models`: the models the caller may use.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::provider::{Preset, ProviderKind};
use crate::shared::ReasoningLevel;

/// A capability flag. The names match the fields of [`Capabilities`].
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    Vision,
    Pdf,
    Tools,
    AudioIn,
    AudioOut,
    ImageOut,
    ImageOnly,
    Reasoning,
}

/// What a model can take and return.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub vision: bool,
    pub pdf: bool,
    pub tools: bool,
    pub audio_in: bool,
    pub audio_out: bool,
    /// Its answers may hold images.
    pub image_out: bool,
    /// It only draws: the message is the prompt and its images are what to change.
    pub image_only: bool,
    pub reasoning: bool,
    /// Levels the picker offers; empty unless `reasoning`.
    pub reasoning_levels: Vec<ReasoningLevel>,
    /// The model's own default level, when the provider reports one.
    pub default_reasoning: Option<ReasoningLevel>,
}

/// A model the caller may use.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ModelResponse {
    pub id: Uuid,
    pub provider_id: Uuid,
    pub provider_name: String,
    pub kind: ProviderKind,
    pub preset: Preset,
    /// The provider's model id.
    pub remote_id: String,
    pub display_name: String,
    /// From the providers file, else reported by the provider; `null` when unknown.
    pub context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
    pub capabilities: Capabilities,
    /// The `openai` preset turns reasoning off whenever tools are in the request, and the
    /// picker says so.
    pub reasoning_off_with_tools: bool,
    /// New chats start with it (`default_model` of the providers file).
    pub is_default: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_names_match_the_capability_fields() {
        let flags = [
            Capability::Vision,
            Capability::Pdf,
            Capability::Tools,
            Capability::AudioIn,
            Capability::AudioOut,
            Capability::ImageOut,
            Capability::ImageOnly,
            Capability::Reasoning,
        ];
        let capabilities = serde_json::to_value(Capabilities {
            vision: false,
            pdf: false,
            tools: false,
            audio_in: false,
            audio_out: false,
            image_out: false,
            image_only: false,
            reasoning: false,
            reasoning_levels: Vec::new(),
            default_reasoning: None,
        })
        .expect("serializes");
        for flag in flags {
            let name = serde_json::to_value(flag).expect("serializes");
            let name = name.as_str().expect("a string");
            assert!(capabilities.get(name).is_some(), "{name}");
        }
        assert_eq!(
            serde_json::to_value(Capability::AudioIn).expect("serializes"),
            "audioIn"
        );
    }
}
