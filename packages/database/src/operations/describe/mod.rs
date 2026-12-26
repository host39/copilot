//! Registry of application tables and what the `readonly` role may read from them.
//!
//! `migrate` revokes `SELECT` on every table, then grants it back only for tables listed here, and
//! never on rsauth's `auth` schema. A table that is not listed stays unreadable, so register
//! a new table here only when nothing in it is private. `tool_server_credentials` (every
//! user's own sealed tool server credentials), `memories`, `document_pages`, and `file_chunks` (user content) are
//! never registered, and neither is the `vectors` schema, which is made from it.

/// A column the readonly role must not read, with the reason (for example a secret or token).
#[derive(Clone, Copy, Debug)]
pub struct OmittedColumn {
    pub name: &'static str,
    pub reason: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct TableDoc {
    pub name: &'static str,
    pub summary: &'static str,
    pub omitted_columns: &'static [OmittedColumn],
}

/// The tables the readonly role may read. Every other
/// table, and every column listed in `omitted_columns`, stays unreadable.
pub const SCHEMA_TABLES: &[TableDoc] = &[
    TableDoc {
        name: "providers",
        summary: "The connections of the providers file: key, audience, and whether in use.",
        omitted_columns: &[],
    },
    TableDoc {
        name: "models",
        summary: "Models the connections offer, with detected capabilities.",
        omitted_columns: &[],
    },
    TableDoc {
        name: "model_grants",
        summary: "Which user may use which model of a connection for selected users.",
        omitted_columns: &[],
    },
    TableDoc {
        name: "tool_server_grants",
        summary: "Which user may use a tool server shared with selected users.",
        omitted_columns: &[],
    },
    TableDoc {
        name: "tool_servers",
        summary: "A user's MCP servers, with their tool modes.",
        omitted_columns: &[
            OmittedColumn {
                name: "name",
                reason: "Server-sealed tool metadata.",
            },
            OmittedColumn {
                name: "slug",
                reason: "Server-sealed tool metadata.",
            },
            OmittedColumn {
                name: "cwd",
                reason: "Server-sealed tool metadata.",
            },
            OmittedColumn {
                name: "protocol_version",
                reason: "Server-sealed tool metadata.",
            },
            OmittedColumn {
                name: "tool_modes",
                reason: "Server-sealed tool metadata.",
            },
            OmittedColumn {
                name: "url",
                reason: "Remote MCP addresses often carry a credential in their path.",
            },
            OmittedColumn {
                name: "headers_sealed",
                reason: "Sealed bearer token and custom headers.",
            },
            OmittedColumn {
                name: "tools_cached",
                reason: "The server's tool list, which may describe private systems.",
            },
            OmittedColumn {
                name: "oauth_client_id",
                reason: "A pre-registered OAuth client the user entered.",
            },
            OmittedColumn {
                name: "oauth_client_secret_sealed",
                reason: "Sealed OAuth client secret.",
            },
            OmittedColumn {
                name: "oauth_client_issuer",
                reason: "The authorization server a pre-registered client belongs to.",
            },
            OmittedColumn {
                name: "oauth_tokens_sealed",
                reason: "Sealed OAuth access and refresh tokens.",
            },
            OmittedColumn {
                name: "command",
                reason: "A stdio server's program path, which may name private systems.",
            },
            OmittedColumn {
                name: "args",
                reason: "A stdio server's arguments, which may carry a credential.",
            },
            OmittedColumn {
                name: "env_sealed",
                reason: "Sealed environment variables of a stdio server.",
            },
            OmittedColumn {
                name: "device",
                reason: "The name of a user's own computer.",
            },
        ],
    },
    TableDoc {
        name: "schedules",
        summary: "Prompts that run on a cron rule: timing, run state, and failure counts.",
        omitted_columns: &[
            OmittedColumn {
                name: "cron",
                reason: "The account's recurring schedule.",
            },
            OmittedColumn {
                name: "timezone",
                reason: "An account preference that can disclose location.",
            },
            OmittedColumn {
                name: "disabled_reason",
                reason: "May contain provider or tool failure detail.",
            },
            OmittedColumn {
                name: "name",
                reason: "Written by the user, or by the assistant from a chat.",
            },
            OmittedColumn {
                name: "prompt",
                reason: "The prompt a run sends: user content.",
            },
            OmittedColumn {
                name: "last_error",
                reason: "May quote provider or tool output from a run.",
            },
        ],
    },
    TableDoc {
        name: "files",
        summary: "File metadata (type, size, estimates); the bytes are in file_contents.",
        omitted_columns: &[
            OmittedColumn {
                name: "name",
                reason: "The uploaded file's name: user content.",
            },
            OmittedColumn {
                name: "sha256",
                reason: "Would confirm whether a user holds a known file.",
            },
        ],
    },
];
