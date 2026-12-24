//! Plugins in a turn: rules in the system text, and skills and workflows behind `use_plugin`.

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::domains::conversation::{Extension, ExtensionTurn, Offer};
use crate::domains::plugin::entities::{Plugin, PluginKind};
use crate::domains::plugin::service::PluginService;
use crate::domains::tool::{ToolAlias, ToolSpec};
use crate::shared::errors::{DomainError, DomainResult};

/// The tool a model reads a skill or a workflow with.
pub const USE_PLUGIN: &str = "use_plugin";

#[async_trait]
impl Extension for PluginService {
    async fn offer(&self, turn: &ExtensionTurn<'_>) -> DomainResult<Offer> {
        let mut offer = Offer::default();
        if !turn.settings.switches().plugins {
            return Ok(offer);
        }
        let active = self
            .active(turn.actor, Some(turn.chat.persona_id()))
            .await?;
        let (rules, texts): (Vec<Plugin>, Vec<Plugin>) = active
            .into_iter()
            .partition(|plugin| plugin.listed.kind == PluginKind::Rule);
        offer.notes.extend(rules.iter().map(|rule| {
            format!(
                "A rule the user installed, {}:\n{}",
                rule.listed.name, rule.content
            )
        }));
        if turn.tools && !texts.is_empty() {
            offer.tools.push(spec(&texts));
        }
        Ok(offer)
    }

    async fn call(
        &self,
        turn: &ExtensionTurn<'_>,
        name: &str,
        arguments: &Value,
    ) -> Option<DomainResult<Value>> {
        (name == USE_PLUGIN).then_some(())?;
        Some(self.text(turn, arguments).await)
    }
}

impl PluginService {
    async fn text(&self, turn: &ExtensionTurn<'_>, arguments: &Value) -> DomainResult<Value> {
        if !turn.settings.switches().plugins {
            return Err(DomainError::validation("The user turned plugins off."));
        }
        let wanted = arguments["name"].as_str().unwrap_or_default();
        let active = self
            .active(turn.actor, Some(turn.chat.persona_id()))
            .await?;
        let plugin = active
            .iter()
            .filter(|plugin| plugin.listed.kind != PluginKind::Rule)
            .find(|plugin| label(&active, plugin) == wanted)
            .ok_or_else(|| DomainError::validation("The user has no such skill or workflow."))?;
        let how = match plugin.listed.kind {
            PluginKind::Workflow => {
                "Follow the steps in order, and tell the user which one you are at."
            }
            _ => "Follow these instructions for the task at hand.",
        };
        Ok(json!({ "how": how, "text": plugin.content }))
    }
}

/// How a model names `plugin`: its name, or its id while another one has the same name.
fn label(all: &[Plugin], plugin: &Plugin) -> String {
    let same = |other: &&Plugin| {
        other.listed.name == plugin.listed.name && other.listed.kind != PluginKind::Rule
    };
    if all.iter().filter(same).count() > 1 {
        plugin.id.to_string()
    } else {
        plugin.listed.name.clone()
    }
}

fn spec(texts: &[Plugin]) -> ToolSpec {
    let labels: Vec<String> = texts.iter().map(|plugin| label(texts, plugin)).collect();
    let lines: String = texts
        .iter()
        .zip(&labels)
        .map(|(plugin, label)| {
            let kind = plugin.listed.kind.as_str();
            format!("\n- {label} ({kind}): {}", plugin.listed.description)
        })
        .collect();
    ToolSpec {
        alias: ToolAlias::builtin(USE_PLUGIN),
        description: format!(
            "Read a skill or a workflow the user installed, before you do the task it is for:{lines}"
        ),
        input_schema: json!({
            "type": "object",
            "properties": { "name": {"type": "string", "enum": labels} },
            "required": ["name"],
            "additionalProperties": false
        }),
    }
}
