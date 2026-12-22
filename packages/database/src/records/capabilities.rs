//! `CapabilitiesRecord` (`models.capabilities`, what a refresh detected).

use copilot_core::{Capabilities, ReasoningLevel};
use serde::{Deserialize, Serialize};

use crate::records::{RecordError, VERSION, check, parse};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CapabilitiesRecord {
    pub v: u8,
    pub vision: bool,
    pub pdf: bool,
    pub tools: bool,
    pub audio_in: bool,
    pub audio_out: bool,
    pub image_out: bool,
    pub image_only: bool,
    pub reasoning: bool,
    /// `off`, `low`, `medium`, `high`.
    pub reasoning_levels: Vec<String>,
    pub default_reasoning: Option<String>,
}

impl From<&Capabilities> for CapabilitiesRecord {
    fn from(capabilities: &Capabilities) -> Self {
        Self {
            v: VERSION,
            vision: capabilities.vision,
            pdf: capabilities.pdf,
            tools: capabilities.tools,
            audio_in: capabilities.audio_in,
            audio_out: capabilities.audio_out,
            image_out: capabilities.image_out,
            image_only: capabilities.image_only,
            reasoning: capabilities.reasoning,
            reasoning_levels: capabilities
                .reasoning_levels
                .iter()
                .map(|level| level.as_str().to_owned())
                .collect(),
            default_reasoning: capabilities
                .default_reasoning
                .map(|level| level.as_str().to_owned()),
        }
    }
}

impl TryFrom<CapabilitiesRecord> for Capabilities {
    type Error = RecordError;

    fn try_from(record: CapabilitiesRecord) -> Result<Self, Self::Error> {
        check(record.v)?;
        Ok(Self {
            vision: record.vision,
            pdf: record.pdf,
            tools: record.tools,
            audio_in: record.audio_in,
            audio_out: record.audio_out,
            image_out: record.image_out,
            image_only: record.image_only,
            reasoning: record.reasoning,
            reasoning_levels: record
                .reasoning_levels
                .iter()
                .map(|level| parse::<ReasoningLevel>(level))
                .collect::<Result<_, _>>()?,
            default_reasoning: record
                .default_reasoning
                .as_deref()
                .map(parse::<ReasoningLevel>)
                .transpose()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn capabilities_round_trip_with_their_levels() {
        let capabilities = Capabilities {
            vision: true,
            pdf: false,
            tools: true,
            audio_in: false,
            audio_out: true,
            image_out: true,
            image_only: false,
            reasoning: true,
            reasoning_levels: vec![ReasoningLevel::Low, ReasoningLevel::High],
            default_reasoning: Some(ReasoningLevel::Low),
        };
        let json = serde_json::to_value(CapabilitiesRecord::from(&capabilities)).unwrap();
        assert_eq!(json["v"], 1);
        assert_eq!(json["reasoning_levels"], json!(["low", "high"]));
        let record: CapabilitiesRecord = serde_json::from_value(json).unwrap();
        assert_eq!(Capabilities::try_from(record).unwrap(), capabilities);
    }
}
