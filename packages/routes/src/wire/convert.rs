//! Conversions between `copilot-core` values and their wire forms in `copilot-contracts`. Both
//! sides are foreign to this crate, so the conversions are local traits: [`ToDto`] for responses
//! and [`ToCore`] for request bodies. Route modules map whole entities with them.

use copilot_contracts as dto;
use copilot_core as core;

/// A core value as the API sends it.
pub trait ToDto {
    type Dto;
    fn to_dto(self) -> Self::Dto;
}

/// A request value as core reads it.
pub trait ToCore {
    type Core;
    fn to_core(self) -> Self::Core;
}

/// How `caller` relates to an item of `owner` whose settings they see: their own, or another
/// administrator's shared item (services hand settings to nobody else).
pub fn access(caller: &core::Actor, owner: core::UserId) -> dto::Access {
    if owner == caller.user_id {
        dto::Access::Owner
    } else {
        dto::Access::Admin
    }
}

/// Implements both directions for an enum whose variants have the same names on both sides.
macro_rules! both_ways {
    ($core:ty, $dto:ty, [$($variant:ident),+ $(,)?]) => {
        impl ToDto for $core {
            type Dto = $dto;
            fn to_dto(self) -> $dto {
                match self {
                    $(<$core>::$variant => <$dto>::$variant,)+
                }
            }
        }

        impl ToCore for $dto {
            type Core = $core;
            fn to_core(self) -> $core {
                match self {
                    $(<$dto>::$variant => <$core>::$variant,)+
                }
            }
        }
    };
}

/// Implements [`ToDto`] for an enum whose variants have the same names on both sides.
macro_rules! out {
    ($core:ty, $dto:ty, [$($variant:ident),+ $(,)?]) => {
        impl ToDto for $core {
            type Dto = $dto;
            fn to_dto(self) -> $dto {
                match self {
                    $(<$core>::$variant => <$dto>::$variant,)+
                }
            }
        }
    };
}

both_ways!(
    core::ReasoningLevel,
    dto::ReasoningLevel,
    [Off, Low, Medium, High]
);
both_ways!(core::BuiltinTool, dto::BuiltinTool, [Schedules, Files]);
both_ways!(core::ProviderKind, dto::ProviderKind, [OpenAi, Anthropic]);
both_ways!(
    core::OpenAiApi,
    dto::ProviderApi,
    [ChatCompletions, Responses]
);
both_ways!(
    core::Preset,
    dto::Preset,
    [OpenAi, Anthropic, Gemini, OpenRouter, Ollama, Custom]
);
both_ways!(core::ApprovalMode, dto::ApprovalMode, [Ask, Auto]);
both_ways!(core::ToolMode, dto::ToolMode, [Off, Ask, Auto]);
both_ways!(
    core::Transport,
    dto::Transport,
    [Http, Stdio, Device, Plugin]
);
both_ways!(core::OnAsk, dto::OnAsk, [Deny, Pause]);
both_ways!(core::OnMissed, dto::OnMissed, [Run, Skip]);
both_ways!(core::Audience, dto::Audience, [Everyone, Selected]);
both_ways!(core::CredentialMode, dto::CredentialMode, [PerUser, Shared]);
both_ways!(core::Decision, dto::Decision, [Approve, Deny]);
both_ways!(core::DecisionScope, dto::DecisionScope, [Once, Chat]);
out!(core::CreatedBy, dto::CreatedBy, [User, Assistant]);
out!(
    core::RunStatus,
    dto::RunStatus,
    [Running, Ok, Error, AwaitingApproval, Missed]
);
out!(core::KeyState, dto::KeyState, [Missing, Set, Unreadable]);
out!(
    core::SignInState,
    dto::SignInState,
    [SignedIn, Expired, NeedsSignIn]
);

#[cfg(feature = "memory")]
out!(core::MemorySource, dto::MemorySource, [User, Model]);
#[cfg(feature = "retrieval")]
both_ways!(
    core::ChatAccessMode,
    dto::ChatAccessMode,
    [None, Selected, Persona, Account]
);

impl ToDto for &core::RemoteTool {
    type Dto = dto::ServerTool;
    fn to_dto(self) -> dto::ServerTool {
        dto::ServerTool {
            name: self.name.clone(),
            title: self.title.clone(),
            description: self.description.clone(),
            input_schema: self.input_schema.clone(),
            read_only: self.read_only,
        }
    }
}

#[cfg(feature = "plugins")]
both_ways!(
    core::PluginKind,
    dto::PluginType,
    [Skill, Rule, Workflow, Mcp, Wasm]
);
#[cfg(feature = "plugins")]
both_ways!(
    core::SourceKind,
    dto::PluginSourceKind,
    [Marketplace, Repository]
);
both_ways!(core::PersonaKind, dto::PersonaKind, [Assistant, Agent]);

impl ToDto for core::AuthMode {
    type Dto = dto::AuthMode;
    fn to_dto(self) -> dto::AuthMode {
        match self {
            Self::None => dto::AuthMode::None,
            Self::Headers => dto::AuthMode::Headers,
            Self::OAuth => dto::AuthMode::Oauth,
        }
    }
}

impl ToCore for dto::AuthMode {
    type Core = core::AuthMode;
    fn to_core(self) -> core::AuthMode {
        match self {
            Self::None => core::AuthMode::None,
            Self::Headers => core::AuthMode::Headers,
            Self::Oauth => core::AuthMode::OAuth,
        }
    }
}
out!(core::Role, dto::Role, [User, Assistant, Tool]);
out!(
    core::MessageStatus,
    dto::MessageStatus,
    [
        Streaming,
        Complete,
        AwaitingApproval,
        Cancelled,
        Error,
        Refused
    ]
);
out!(
    core::FinishReason,
    dto::FinishReason,
    [Stop, ToolCalls, Length, Refusal, Error, Other, ToolLimit]
);
out!(
    core::ToolStatus,
    dto::ToolStatus,
    [Ok, Error, Denied, Cancelled, Timeout]
);
out!(
    core::ReportOutcome,
    dto::ReportOutcome,
    [Done, AwaitingApproval, Failed]
);
out!(
    core::Approval,
    dto::Approval,
    [Auto, Pending, Approved, Denied]
);
out!(
    core::PartKind,
    dto::PartKind,
    [Text, Reasoning, ToolCall, Audio, Image]
);
out!(
    core::Capability,
    dto::Capability,
    [
        Vision, Pdf, Tools, AudioIn, AudioOut, ImageOut, ImageOnly, Reasoning
    ]
);
out!(
    core::CapacityLevel,
    dto::CapacityLevel,
    [Unknown, Fits, Warn, Over]
);

impl ToDto for core::Capacity {
    type Dto = dto::Capacity;
    fn to_dto(self) -> dto::Capacity {
        dto::Capacity {
            used: self.used,
            window: self.window,
            level: self.level().to_dto(),
        }
    }
}

impl ToDto for core::Usage {
    type Dto = dto::Usage;
    fn to_dto(self) -> dto::Usage {
        dto::Usage {
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
            reasoning_tokens: self.reasoning_tokens,
            cache_read_tokens: self.cache_read_tokens,
            cache_write_tokens: self.cache_write_tokens,
        }
    }
}

impl ToDto for core::AnswerDetails {
    type Dto = dto::AnswerDetails;
    fn to_dto(self) -> dto::AnswerDetails {
        let routing = self.routing;
        let litellm = (!routing.is_empty()).then_some(dto::LitellmRouting {
            call_id: routing.call_id,
            model_id: routing.model_id,
            model_api_base: routing.api_base,
            model_group: routing.model_group,
            routed_to: routing.routed_to,
            attempted_fallbacks: routing.attempted_fallbacks,
            attempted_retries: routing.attempted_retries,
            fallback_reason: routing.fallback_reason,
            overhead_ms: routing.overhead_ms,
            duration_ms: routing.duration_ms,
        });
        dto::AnswerDetails {
            requested_model: self.requested_model,
            served_model: self.served_model,
            api_base: self.api_base,
            tags: (!self.tags.is_empty()).then_some(self.tags),
            memories: self.memories.iter().map(|id| id.uuid()).collect(),
            sources: self
                .sources
                .into_iter()
                .map(|source| dto::AnswerSource {
                    reference: source.reference,
                    file_id: source.file_id.uuid(),
                    name: source.name,
                    part: source.part,
                    page: source.page,
                    heading: source.heading,
                    scanned: source.scanned,
                })
                .collect(),
            first_token_ms: self.first_token_ms,
            total_ms: self.total_ms,
            cost: self.cost,
            cost_estimated: self.cost_estimated,
            litellm,
        }
    }
}

impl ToDto for core::Refusal {
    type Dto = dto::Refusal;
    fn to_dto(self) -> dto::Refusal {
        dto::Refusal {
            category: self.category,
            explanation: self.explanation,
        }
    }
}

impl ToDto for &core::ResultContent {
    type Dto = dto::ResultContent;
    fn to_dto(self) -> dto::ResultContent {
        match self {
            core::ResultContent::Text(text) => dto::ResultContent::Text { text: text.clone() },
            core::ResultContent::Image { file_id } => dto::ResultContent::Image {
                file_id: file_id.uuid(),
            },
            core::ResultContent::File { file_id, name } => dto::ResultContent::File {
                file_id: file_id.uuid(),
                name: name.clone(),
            },
        }
    }
}

impl ToDto for &core::Capabilities {
    type Dto = dto::Capabilities;
    fn to_dto(self) -> dto::Capabilities {
        dto::Capabilities {
            vision: self.vision,
            pdf: self.pdf,
            tools: self.tools,
            audio_in: self.audio_in,
            audio_out: self.audio_out,
            image_out: self.image_out,
            image_only: self.image_only,
            reasoning: self.reasoning,
            reasoning_levels: self
                .reasoning_levels
                .iter()
                .map(|level| level.to_dto())
                .collect(),
            default_reasoning: self.default_reasoning.map(ToDto::to_dto),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openai_apis_keep_their_names_on_the_wire() {
        for api in core::OpenAiApi::ALL {
            assert_eq!(serde_json::to_value(api.to_dto()).unwrap(), api.as_str());
        }
    }

    #[test]
    fn auth_modes_keep_their_meaning_on_the_wire() {
        for mode in [
            core::AuthMode::None,
            core::AuthMode::Headers,
            core::AuthMode::OAuth,
        ] {
            assert_eq!(mode.to_dto().to_core(), mode);
            assert_eq!(serde_json::to_value(mode.to_dto()).unwrap(), mode.as_str());
        }
    }

    #[test]
    fn transports_keep_their_meaning_on_the_wire() {
        for transport in [
            core::Transport::Http,
            core::Transport::Stdio,
            core::Transport::Device,
            core::Transport::Plugin,
        ] {
            assert_eq!(transport.to_dto().to_core(), transport);
            assert_eq!(
                serde_json::to_value(transport.to_dto()).unwrap(),
                transport.as_str()
            );
        }
    }

    #[test]
    fn enums_keep_their_meaning_on_the_wire() {
        for level in core::ReasoningLevel::ALL {
            assert_eq!(level.to_dto().to_core(), level);
            assert_eq!(
                serde_json::to_value(level.to_dto()).unwrap(),
                level.as_str()
            );
        }
        for preset in core::Preset::ALL {
            assert_eq!(
                serde_json::to_value(preset.to_dto()).unwrap(),
                preset.as_str()
            );
        }
        assert_eq!(
            serde_json::to_value(core::MessageStatus::AwaitingApproval.to_dto()).unwrap(),
            core::MessageStatus::AwaitingApproval.as_str()
        );
        assert_eq!(
            serde_json::to_value(core::FinishReason::ToolLimit.to_dto()).unwrap(),
            core::FinishReason::ToolLimit.as_str()
        );
        assert_eq!(
            serde_json::to_value(core::Capability::AudioIn.to_dto()).unwrap(),
            "audioIn"
        );
        for mode in [
            core::ToolMode::Off,
            core::ToolMode::Ask,
            core::ToolMode::Auto,
        ] {
            assert_eq!(mode.to_dto().to_core(), mode);
            assert_eq!(serde_json::to_value(mode.to_dto()).unwrap(), mode.as_str());
        }
        for mode in [core::ApprovalMode::Ask, core::ApprovalMode::Auto] {
            assert_eq!(mode.to_dto().to_core(), mode);
            assert_eq!(serde_json::to_value(mode.to_dto()).unwrap(), mode.as_str());
        }

        for on_ask in [core::OnAsk::Deny, core::OnAsk::Pause] {
            assert_eq!(on_ask.to_dto().to_core(), on_ask);
            assert_eq!(
                serde_json::to_value(on_ask.to_dto()).unwrap(),
                on_ask.as_str()
            );
        }
        for on_missed in [core::OnMissed::Run, core::OnMissed::Skip] {
            assert_eq!(on_missed.to_dto().to_core(), on_missed);
            assert_eq!(
                serde_json::to_value(on_missed.to_dto()).unwrap(),
                on_missed.as_str()
            );
        }
        for by in [core::CreatedBy::User, core::CreatedBy::Assistant] {
            assert_eq!(serde_json::to_value(by.to_dto()).unwrap(), by.as_str());
        }
        for status in [
            core::RunStatus::Running,
            core::RunStatus::Ok,
            core::RunStatus::Error,
            core::RunStatus::AwaitingApproval,
            core::RunStatus::Missed,
        ] {
            assert_eq!(
                serde_json::to_value(status.to_dto()).unwrap(),
                status.as_str()
            );
        }
    }
}
