//! Built-in tool groups a persona or chat can turn on.

use std::fmt;
use std::str::FromStr;

/// A group of tools Copilot implements itself (`builtin_tools` on personas and chats).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum BuiltinTool {
    /// `schedule_prompt`, `list_schedules`, and `cancel_schedule`; off by default, offered only
    /// to interactive runs.
    Schedules,
    /// `create_file`; on by default.
    Files,
}

impl BuiltinTool {
    pub const ALL: [Self; 2] = [Self::Schedules, Self::Files];

    /// The groups of a new persona, and of a chat outside personas that has no choice of its own.
    pub const DEFAULT: [Self; 1] = [Self::Files];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Schedules => "schedules",
            Self::Files => "files",
        }
    }

    /// Sorted and without duplicates, the form personas and chats store.
    pub fn normalize(mut tools: Vec<Self>) -> Vec<Self> {
        tools.sort_unstable();
        tools.dedup();
        tools
    }
}

impl fmt::Display for BuiltinTool {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for BuiltinTool {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|tool| tool.as_str() == value)
            .ok_or_else(|| value.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_normalizes() {
        assert_eq!(
            "schedules".parse::<BuiltinTool>(),
            Ok(BuiltinTool::Schedules)
        );
        assert!("search".parse::<BuiltinTool>().is_err());
        assert_eq!(
            BuiltinTool::normalize(vec![BuiltinTool::Schedules, BuiltinTool::Schedules]),
            [BuiltinTool::Schedules]
        );
    }
}
