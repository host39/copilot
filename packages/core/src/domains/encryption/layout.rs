//! What a record holds: the rows of a chat, a persona or another thing a person owns, named by
//! their tables and columns. The server's database and the one on a device have the same columns,
//! so a record is written from the rows of one and read into the rows of the other.

use crate::shared::text::text_enum;

/// The kind of a record. The server sees only its number.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RecordKind {
    Settings = 1,
    /// A connection to an AI provider with its key and models. Only devices have it: the
    /// connections of the server belong to its operator.
    Connection = 2,
    ToolServer = 3,
    PluginSource = 4,
    Plugin = 5,
    Persona = 6,
    Schedule = 7,
    Chat = 8,
    Memory = 9,
    Message = 10,
    TurnContext = 11,
    File = 12,
    /// The rules that remove old messages.
    Retention = 13,
    Note = 14,
}

text_enum!(RecordKind {
    Settings => "settings",
    Connection => "connection",
    ToolServer => "tool-server",
    PluginSource => "plugin-source",
    Plugin => "plugin",
    Persona => "persona",
    Schedule => "schedule",
    Chat => "chat",
    Memory => "memory",
    Message => "message",
    TurnContext => "turn-context",
    File => "file",
    Retention => "retention",
    Note => "note",
});

/// What becomes of a row whose column names something that is gone, for example because another
/// device deleted it at the same time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Missing {
    /// The row stays without it.
    Clear,
    /// The row goes too, as it would when the other thing is deleted.
    Drop,
}

/// A column that names a row of another table.
#[derive(Clone, Copy, Debug)]
pub struct Reference {
    pub column: &'static str,
    pub table: &'static str,
    pub missing: Missing,
}

/// The rows of one table in a record. The first part of a kind is the thing itself, and the
/// others go with it.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub table: &'static str,
    /// The column with the record's id.
    pub id: &'static str,
    /// The other columns. The owner is never one of them.
    pub columns: &'static [&'static str],
    pub references: &'static [Reference],
}

const fn drop(column: &'static str, table: &'static str) -> Reference {
    Reference {
        column,
        table,
        missing: Missing::Drop,
    }
}

const fn clear(column: &'static str, table: &'static str) -> Reference {
    Reference {
        column,
        table,
        missing: Missing::Clear,
    }
}

const SETTINGS: &[Part] = &[Part {
    table: "user_settings",
    id: "user_id",
    columns: &[
        "created_at",
        "updated_at",
        "message_tokens",
        "memories",
        "propose_memories",
        "search",
        "documents",
        "specialists",
        "plugins",
        "statistics",
        "instructions",
    ],
    references: &[],
}];

const RETENTION: &[Part] = &[Part {
    table: "retention",
    id: "user_id",
    columns: &[
        "created_at",
        "updated_at",
        "starts_at",
        "ran_at",
        "message_days",
        "limit_mb",
        "removed_chats",
        "removed_messages",
    ],
    references: &[],
}];

/// Without the columns of sharing: a shared server is the operator's and stays on the server.
const TOOL_SERVER: &[Part] = &[Part {
    table: "tool_servers",
    id: "id",
    columns: &[
        "created_at",
        "updated_at",
        "tools_fetched_at",
        "oauth_expires_at",
        "enabled",
        "tools_review_required",
        "oauth_refreshable",
        "name",
        "slug",
        "transport",
        "url",
        "command",
        "args",
        "env_sealed",
        "cwd",
        "device",
        "approval",
        "auth_mode",
        "headers_sealed",
        "oauth_client_id",
        "oauth_client_secret_sealed",
        "oauth_client_issuer",
        "oauth_tokens_sealed",
        "protocol_version",
        "tool_modes",
        "tools_cached",
    ],
    references: &[],
}];

const PLUGIN_SOURCE: &[Part] = &[Part {
    table: "plugin_sources",
    id: "id",
    columns: &[
        "created_at",
        "updated_at",
        "kind",
        "url",
        "revision",
        "name",
        "error",
        "catalogs",
    ],
    references: &[],
}];

const PLUGIN: &[Part] = &[Part {
    table: "plugins",
    id: "id",
    columns: &[
        "created_at",
        "updated_at",
        "tool_server_id",
        "enabled",
        "kind",
        "url",
        "revision",
        "key",
        "name",
        "description",
        "version",
        "location",
        "content",
        "module",
    ],
    references: &[drop("tool_server_id", "tool_servers")],
}];

const PERSONA: &[Part] = &[
    Part {
        table: "personas",
        id: "id",
        columns: &[
            "created_at",
            "updated_at",
            "default_model_id",
            "parent_id",
            "pinned",
            "privileged",
            "kind",
            "name",
            "icon",
            "purpose",
            "instructions",
            "reasoning",
            "builtin_tools",
        ],
        references: &[
            clear("default_model_id", "models"),
            clear("parent_id", "personas"),
        ],
    },
    Part {
        table: "persona_tool_servers",
        id: "persona_id",
        columns: &["tool_server_id"],
        references: &[drop("tool_server_id", "tool_servers")],
    },
    Part {
        table: "persona_plugins",
        id: "persona_id",
        columns: &["plugin_id", "enabled"],
        references: &[drop("plugin_id", "plugins")],
    },
    Part {
        table: "persona_access",
        id: "persona_id",
        columns: &["mode"],
        references: &[],
    },
    Part {
        table: "persona_access_chats",
        id: "persona_id",
        columns: &["readable_id"],
        references: &[drop("readable_id", "chats")],
    },
];

const SCHEDULE: &[Part] = &[Part {
    table: "schedules",
    id: "id",
    columns: &[
        "created_at",
        "updated_at",
        "next_run_at",
        "last_run_at",
        "consecutive_failures",
        "persona_id",
        "model_id",
        "source_chat_id",
        "enabled",
        "name",
        "cron",
        "timezone",
        "prompt",
        "reasoning",
        "on_ask",
        "on_missed",
        "created_by",
        "last_status",
        "last_error",
        "disabled_reason",
        "review",
    ],
    references: &[
        drop("persona_id", "personas"),
        clear("model_id", "models"),
        clear("source_chat_id", "chats"),
    ],
}];

const CHAT: &[Part] = &[
    Part {
        table: "chats",
        id: "id",
        columns: &[
            "created_at",
            "updated_at",
            "last_read_at",
            "closed_at",
            "ended",
            "persona_id",
            "model_id",
            "schedule_id",
            "forked_from_id",
            "caller_chat_id",
            "pinned",
            "voice_replies",
            "title",
            "instructions",
            "reasoning",
            "builtin_tools",
            "tags",
            "past_answers",
            "past_calls",
        ],
        references: &[
            drop("persona_id", "personas"),
            clear("model_id", "models"),
            clear("schedule_id", "schedules"),
            clear("forked_from_id", "chats"),
            clear("caller_chat_id", "chats"),
        ],
    },
    Part {
        table: "chat_tool_servers",
        id: "chat_id",
        columns: &["tool_server_id", "enabled"],
        references: &[drop("tool_server_id", "tool_servers")],
    },
    Part {
        table: "chat_tool_approvals",
        id: "chat_id",
        columns: &["tool_server_id", "tool_name"],
        references: &[drop("tool_server_id", "tool_servers")],
    },
    Part {
        table: "chat_access",
        id: "chat_id",
        columns: &["mode"],
        references: &[],
    },
    Part {
        table: "chat_access_chats",
        id: "chat_id",
        columns: &["readable_id"],
        references: &[drop("readable_id", "chats")],
    },
    Part {
        table: "chat_memories_off",
        id: "chat_id",
        columns: &["memory_id"],
        references: &[drop("memory_id", "memories")],
    },
    Part {
        table: "chat_summaries",
        id: "chat_id",
        columns: &[
            "source_tokens",
            "tokens",
            "input_tokens",
            "output_tokens",
            "duration_ms",
            "created_at",
            "through_message_id",
            "model",
            "summary",
        ],
        references: &[drop("through_message_id", "messages")],
    },
];

const MEMORY: &[Part] = &[Part {
    table: "memories",
    id: "id",
    columns: &[
        "created_at",
        "updated_at",
        "persona_id",
        "chat_id",
        "accepted",
        "enabled",
        "source",
        "content",
    ],
    references: &[drop("persona_id", "personas"), clear("chat_id", "chats")],
}];

const NOTE: &[Part] = &[Part {
    table: "notes",
    id: "id",
    columns: &[
        "starts_at",
        "ends_at",
        "created_at",
        "corrected_at",
        "chat_id",
        "deleted",
        "content",
    ],
    references: &[drop("chat_id", "chats")],
}];

/// `seq` orders the messages of a chat. Each database counts its own.
const MESSAGE: &[Part] = &[Part {
    table: "messages",
    id: "id",
    columns: &[
        "seq",
        "created_at",
        "updated_at",
        "chat_id",
        "model_id",
        "provider_id",
        "role",
        "status",
        "finish_reason",
        "context_hash",
        "parts",
        "provider_state",
        "usage",
        "error",
        "text_content",
        "details",
    ],
    references: &[
        drop("chat_id", "chats"),
        clear("model_id", "models"),
        clear("provider_id", "providers"),
    ],
}];

/// The id is made from the chat and the hash, so two devices that save the same context write the
/// same record.
const TURN_CONTEXT: &[Part] = &[Part {
    table: "turn_contexts",
    id: "id",
    columns: &[
        "created_at",
        "chat_id",
        "window_start_id",
        "reasoning",
        "hash",
        "memories",
        "system",
        "summary",
        "tools",
        "files",
    ],
    references: &[drop("chat_id", "chats")],
}];

/// Without the columns of the reading: each database reads documents itself. Only the text of
/// scanned pages goes along, because a model was paid for it.
const FILE: &[Part] = &[
    Part {
        table: "files",
        id: "id",
        columns: &[
            "created_at",
            "size_bytes",
            "token_estimate",
            "page_count",
            "persona_id",
            "chat_id",
            "included",
            "name",
            "media_type",
            "sha256",
        ],
        references: &[drop("persona_id", "personas"), drop("chat_id", "chats")],
    },
    Part {
        table: "file_scans",
        id: "file_id",
        columns: &["page", "content"],
        references: &[],
    },
];

impl RecordKind {
    /// The kinds with rows on the server, each after the ones that most of its rows name.
    pub const PLAIN: [Self; 13] = [
        Self::Settings,
        Self::ToolServer,
        Self::PluginSource,
        Self::Plugin,
        Self::Persona,
        Self::Schedule,
        Self::Chat,
        Self::Memory,
        Self::Message,
        Self::TurnContext,
        Self::File,
        Self::Retention,
        Self::Note,
    ];

    pub fn number(self) -> i16 {
        self as i16
    }

    /// The kind of a record in plaintext; `None` for one the server has no rows for.
    pub fn plain(number: i16) -> Option<Self> {
        Self::PLAIN.into_iter().find(|kind| kind.number() == number)
    }

    pub const fn parts(self) -> &'static [Part] {
        match self {
            Self::Settings => SETTINGS,
            Self::Connection => &[],
            Self::ToolServer => TOOL_SERVER,
            Self::PluginSource => PLUGIN_SOURCE,
            Self::Plugin => PLUGIN,
            Self::Persona => PERSONA,
            Self::Schedule => SCHEDULE,
            Self::Chat => CHAT,
            Self::Memory => MEMORY,
            Self::Message => MESSAGE,
            Self::TurnContext => TURN_CONTEXT,
            Self::File => FILE,
            Self::Retention => RETENTION,
            Self::Note => NOTE,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn a_table_belongs_to_one_kind_and_references_name_columns() {
        let mut tables = BTreeSet::new();
        for part in RecordKind::PLAIN.iter().flat_map(|kind| kind.parts()) {
            assert!(tables.insert(part.table), "{} is there twice", part.table);
            assert!(!part.columns.contains(&part.id), "{}", part.table);
            for reference in part.references {
                assert!(part.columns.contains(&reference.column), "{}", part.table);
            }
        }
    }

    #[test]
    fn only_kinds_with_rows_are_plain() {
        assert_eq!(RecordKind::plain(8), Some(RecordKind::Chat));
        assert_eq!(RecordKind::plain(RecordKind::Connection.number()), None);
        assert_eq!(RecordKind::plain(99), None);
    }
}
