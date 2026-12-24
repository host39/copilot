//! What a person's answers add up to.

use std::collections::BTreeMap;

use crate::shared::ids::{ChatId, PersonaId};

/// Sums over answers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AnswerTotals {
    pub answers: u64,
    /// Those that ended with an error or that the model refused.
    pub failed: u64,
    /// Those whose time is known.
    pub timed: u64,
    pub total_ms: u64,
    pub slowest_ms: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Of the answers whose cost is known.
    pub cost: f64,
}

impl AnswerTotals {
    pub fn average_ms(&self) -> Option<u64> {
        self.total_ms.checked_div(self.timed)
    }

    pub(super) fn add(&mut self, other: &Self) {
        self.answers += other.answers;
        self.failed += other.failed;
        self.timed += other.timed;
        self.total_ms += other.total_ms;
        self.slowest_ms = self.slowest_ms.max(other.slowest_ms);
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cost += other.cost;
    }
}

/// The answers of one model in one persona.
#[derive(Clone, Debug, PartialEq)]
pub struct AnswerGroup {
    /// The id Copilot asked for.
    pub model: Option<String>,
    pub persona: (PersonaId, String),
    /// Written for another chat, on a task it handed over.
    pub delegated: bool,
    pub totals: AnswerTotals,
}

/// The answers with one name in common.
#[derive(Clone, Debug, PartialEq)]
pub struct StatisticsLine {
    /// `None` for an unknown model.
    pub name: Option<String>,
    pub totals: AnswerTotals,
}

/// The finished calls of one tool.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ToolCalls {
    pub name: String,
    pub calls: u64,
    /// Those that ended with an error or took too long. A call the user denied is none.
    pub failed: u64,
}

/// A chat whose last answer took most of its model's context window.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FullChat {
    pub id: ChatId,
    pub title: String,
    pub tokens: u64,
    pub window: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Statistics {
    pub all: AnswerTotals,
    pub models: Vec<StatisticsLine>,
    pub personas: Vec<StatisticsLine>,
    /// Personas again, for what they did on tasks other chats handed over.
    pub specialists: Vec<StatisticsLine>,
    pub tools: Vec<ToolCalls>,
    pub full_chats: Vec<FullChat>,
}

impl Statistics {
    pub(super) fn of(
        groups: &[AnswerGroup],
        tools: Vec<ToolCalls>,
        full_chats: Vec<FullChat>,
    ) -> Self {
        let mut all = AnswerTotals::default();
        for group in groups {
            all.add(&group.totals);
        }
        let persona = |group: &AnswerGroup| (group.persona.0, Some(group.persona.1.clone()));
        Self {
            all,
            models: lines(groups, |group| (group.model.clone(), group.model.clone())),
            personas: lines(groups.iter().filter(|group| !group.delegated), persona),
            specialists: lines(groups.iter().filter(|group| group.delegated), persona),
            tools,
            full_chats,
        }
    }
}

/// One line for each key, the one with the most answers first.
fn lines<'a, K: Ord>(
    groups: impl IntoIterator<Item = &'a AnswerGroup>,
    key: impl Fn(&AnswerGroup) -> (K, Option<String>),
) -> Vec<StatisticsLine> {
    let mut lines = BTreeMap::new();
    for group in groups {
        let (key, name) = key(group);
        let totals = AnswerTotals::default();
        let line = lines.entry(key).or_insert(StatisticsLine { name, totals });
        line.totals.add(&group.totals);
    }
    let mut lines: Vec<StatisticsLine> = lines.into_values().collect();
    lines.sort_by_key(|line| std::cmp::Reverse(line.totals.answers));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_add_up_by_model_persona_and_specialist() {
        let work = (PersonaId::generate(), "Work".to_owned());
        let home = (PersonaId::generate(), "Home".to_owned());
        let group = |model: &str, persona: &(PersonaId, String), delegated, answers| {
            let totals = AnswerTotals {
                answers,
                failed: 1,
                timed: 2,
                total_ms: 300 * answers,
                slowest_ms: 100 * answers,
                input_tokens: 10,
                output_tokens: 1,
                cost: 0.5,
            };
            AnswerGroup {
                model: Some(model.to_owned()),
                persona: persona.clone(),
                delegated,
                totals,
            }
        };
        let groups = [
            group("small", &home, false, 2),
            group("large", &work, false, 3),
            group("large", &work, true, 4),
        ];
        let statistics = Statistics::of(&groups, Vec::new(), Vec::new());
        assert_eq!(statistics.all.answers, 9);
        assert_eq!(statistics.all.slowest_ms, 400);
        assert_eq!(statistics.all.average_ms(), Some(450));
        let names = |lines: &[StatisticsLine]| -> Vec<(Option<String>, u64)> {
            let line = |line: &StatisticsLine| (line.name.clone(), line.totals.answers);
            lines.iter().map(line).collect()
        };
        let named = |name: &str, answers| (Some(name.to_owned()), answers);
        assert_eq!(
            names(&statistics.models),
            [named("large", 7), named("small", 2)]
        );
        assert_eq!(
            names(&statistics.personas),
            [named("Work", 3), named("Home", 2)]
        );
        assert_eq!(names(&statistics.specialists), [named("Work", 4)]);
        assert_eq!(AnswerTotals::default().average_ms(), None);
    }
}
