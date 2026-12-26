//! Rows for the schema tests: users in rsauth's `auth.users`, and one of every Copilot row
//! for a user.
//!
//! Copilot code never writes to the `auth` schema; these fixtures do, because the tests need
//! accounts without rsauth's services. They write only the columns `auth.users` requires.

use copilot_core::testing::FakeCipher;
use copilot_core::{ChatId, ContextHash, SealContext, SecretCipher, UserId};
use copilot_database::DbPool;
use copilot_database::operations::migrate;
use sqlx::Postgres;
use sqlx::postgres::PgArguments;
use sqlx::query::Query;
use uuid::Uuid;

fn sealed(
    owner: Uuid,
    row_id: Uuid,
    table: &'static str,
    column: &'static str,
    text: &str,
) -> Vec<u8> {
    FakeCipher::new()
        .seal(
            text.as_bytes(),
            &SealContext {
                user_id: UserId::new(owner),
                row_id,
                table,
                column,
            },
        )
        .unwrap()
}

pub fn schedule_text(owner: Uuid, id: Uuid, column: &'static str, text: &str) -> Vec<u8> {
    sealed(owner, id, "schedules", column, text)
}

pub fn persona_text(owner: Uuid, id: Uuid, column: &'static str, text: &str) -> Vec<u8> {
    sealed(owner, id, "personas", column, text)
}

/// The SQLSTATE of a `CHECK` violation.
pub const CHECK_VIOLATION: &str = "23514";
/// The SQLSTATE of a foreign key violation.
pub const FOREIGN_KEY_VIOLATION: &str = "23503";
/// The SQLSTATE of a missing privilege.
pub const INSUFFICIENT_PRIVILEGE: &str = "42501";

/// Every table Copilot's migrations create in `public`, sorted (the spec's Data Model).
pub const TABLES: &[&str] = &[
    "chat_access",
    "chat_access_chats",
    "chat_memories_off",
    "chat_summaries",
    "chat_tool_approvals",
    "chat_tool_servers",
    "chats",
    "document_pages",
    "file_chunks",
    "file_contents",
    "file_indexes",
    "file_scans",
    "files",
    "memories",
    "messages",
    "model_grants",
    "models",
    "notes",
    "oauth_flows",
    "opening_files",
    "opening_records",
    "persona_access",
    "persona_access_chats",
    "persona_plugins",
    "persona_tool_servers",
    "personas",
    "plugin_modules",
    "plugin_sources",
    "plugins",
    "provider_deployments",
    "providers",
    "retention",
    "schedules",
    "sealed_accounts",
    "sealed_files",
    "sealed_records",
    "tool_server_credentials",
    "tool_server_grants",
    "tool_servers",
    "turn_contexts",
    "user_settings",
];

/// Tables without an owner: connections belong to the instance, and a file's bytes and index to
/// its file.
pub const UNOWNED: &[&str] = &[
    "document_pages",
    "file_chunks",
    "file_contents",
    "file_indexes",
    "file_scans",
    "models",
    "provider_deployments",
    "providers",
];

/// Applies rsauth's migrations, then Copilot's, like `make migrate`.
pub async fn migrated(pool: &DbPool) {
    migrate::run(pool).await.expect("migrations apply");
}

/// A new account in `auth.users`.
pub async fn user(pool: &DbPool) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO auth.users (created_at, updated_at, id, username, display_name, role) \
         VALUES (now(), now(), $1, $2, convert_to($2, 'UTF8'), 'user')",
    )
    .bind(id)
    .bind(id.to_string())
    .execute(pool)
    .await
    .expect("user inserted");
    id
}

/// The tables in `schema`, sorted.
pub async fn tables(pool: &DbPool, schema: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables \
         WHERE table_schema = $1 AND table_type = 'BASE TABLE' ORDER BY table_name",
    )
    .bind(schema)
    .fetch_all(pool)
    .await
    .expect("tables listed")
}

/// One of every Copilot row for one user, with a connection of their own, and the ids the tests look up.
#[derive(Clone, Copy, Debug)]
pub struct Graph {
    pub user: Uuid,
    pub provider: Uuid,
    pub model: Uuid,
    pub tool_server: Uuid,
    /// The assistant whose own agent `persona` is.
    pub assistant: Uuid,
    pub persona: Uuid,
    /// In the persona, on the model.
    pub schedule: Uuid,
    /// In the persona, on the model, started by the schedule.
    pub chat: Uuid,
    /// With the assistant, on the model; the schedule's source chat.
    pub elsewhere: Uuid,
    /// An assistant message of `chat`, from the provider and model.
    pub reply: Uuid,
    pub persona_file: Uuid,
    pub chat_file: Uuid,
    /// Of the persona, proposed in `chat`, and turned off there.
    pub memory: Uuid,
}

impl Graph {
    /// Inserts a provider with a model and a deployment name, a tool server signed in with OAuth (with a sign-in in
    /// progress), a persona that uses both, a schedule in
    /// the persona, two chats (one started by the schedule, one with the assistant that created it) with
    /// tool overrides, an approval, messages, and a turn snapshot, a persona file and a chat
    /// file with their bytes, a search index of the chat file, a memory, access from the chat to
    /// the other one, and the user's settings.
    pub async fn insert(pool: &DbPool, user: Uuid) -> Self {
        let graph = Self {
            user,
            provider: Uuid::now_v7(),
            model: Uuid::now_v7(),
            tool_server: Uuid::now_v7(),
            assistant: Uuid::now_v7(),
            persona: Uuid::now_v7(),
            schedule: Uuid::now_v7(),
            chat: Uuid::now_v7(),
            elsewhere: Uuid::now_v7(),
            reply: Uuid::now_v7(),
            persona_file: Uuid::now_v7(),
            chat_file: Uuid::now_v7(),
            memory: Uuid::now_v7(),
        };
        let source = Uuid::now_v7();
        let plugin = Uuid::now_v7();
        let question = Uuid::now_v7();
        let turn = ContextHash::new([7; 32]).record_id(ChatId::new(graph.chat));
        let statements = [
            sqlx::query(
                "INSERT INTO user_settings (created_at, updated_at, user_id, instructions) \
                 VALUES (now(), now(), $1, $2)",
            )
            .bind(user)
            .bind(sealed(user, user, "user_settings", "instructions", "Answer briefly.")),
            sqlx::query(
                "INSERT INTO providers (created_at, updated_at, id, in_use, key, audience) \
                 VALUES (now(), now(), $1, true, $1::text, 'selected')",
            )
            .bind(graph.provider),
            sqlx::query(
                "INSERT INTO models \
                 (created_at, updated_at, id, provider_id, available, remote_id, display_name, \
                  capabilities) VALUES (now(), now(), $1, $2, true, 'gpt-5', 'GPT-5', '{}')",
            )
            .bind(graph.model)
            .bind(graph.provider),
            sqlx::query(
                "INSERT INTO provider_deployments (updated_at, provider_id, id, name) \
                 VALUES (now(), $1, 'deployment-1', 'GPT-5 (EU)')",
            )
            .bind(graph.provider),
            sqlx::query(
                "INSERT INTO tool_servers \
                 (created_at, updated_at, oauth_expires_at, id, user_id, oauth_refreshable, \
                 name, slug, url, auth_mode, oauth_client_id, oauth_client_secret_sealed, \
                 oauth_tokens_sealed, tool_modes) \
                 VALUES (now(), now(), now(), $1, $2, true, $3, $4, $5, 'oauth', $6, '\\x03', '\\x02', $7)",
            )
            .bind(graph.tool_server)
            .bind(user)
            .bind(sealed(user, graph.tool_server, "tool_servers", "name", "Docs"))
            .bind(sealed(user, graph.tool_server, "tool_servers", "slug", "docs"))
            .bind(sealed(user, graph.tool_server, "tool_servers", "url", "https://mcp.example.com"))
            .bind(sealed(user, graph.tool_server, "tool_servers", "oauth_client_id", "client-1"))
            .bind(sealed(user, graph.tool_server, "tool_servers", "tool_modes", "{}")),
            sqlx::query(
                "INSERT INTO oauth_flows \
                 (created_at, expires_at, id, user_id, tool_server_id, state_hash, sealed) \
                 VALUES (now(), now() + interval '10 minutes', $1, $2, $3, \
                 sha256(convert_to($1::text, 'UTF8')), '\\x04')",
            )
            .bind(Uuid::now_v7())
            .bind(user)
            .bind(graph.tool_server),
            sqlx::query(
                "INSERT INTO personas (created_at, updated_at, id, user_id, name, purpose, icon, instructions) \
                 VALUES (now(), now(), $1, $2, $3, $4, $5, $6)",
            )
            .bind(graph.assistant)
            .bind(user)
            .bind(persona_text(user, graph.assistant, "name", "Work"))
            .bind(persona_text(user, graph.assistant, "purpose", "The office"))
            .bind(persona_text(user, graph.assistant, "icon", ""))
            .bind(persona_text(user, graph.assistant, "instructions", "")),
            sqlx::query(
                "INSERT INTO personas (created_at, updated_at, id, user_id, default_model_id, \
                  parent_id, kind, name, purpose, icon, instructions) \
                 VALUES (now(), now(), $1, $2, $3, $4, 'agent', $5, $6, $7, $8)",
            )
            .bind(graph.persona)
            .bind(user)
            .bind(graph.model)
            .bind(graph.assistant)
            .bind(persona_text(user, graph.persona, "name", "Research"))
            .bind(persona_text(user, graph.persona, "purpose", "Finds sources"))
            .bind(persona_text(user, graph.persona, "icon", ""))
            .bind(persona_text(user, graph.persona, "instructions", "")),
            sqlx::query(
                "INSERT INTO persona_tool_servers (persona_id, tool_server_id, user_id) \
                 VALUES ($1, $2, $3)",
            )
            .bind(graph.persona)
            .bind(graph.tool_server)
            .bind(user),
            sqlx::query(
                "INSERT INTO retention (created_at, updated_at, starts_at, message_days, user_id) \
                 VALUES (now(), now(), now(), 90, $1)",
            )
            .bind(user),
            sqlx::query(
                "INSERT INTO schedules \
                 (created_at, updated_at, next_run_at, id, user_id, persona_id, model_id, name, \
                  cron, timezone, prompt, created_by) \
                 VALUES (now(), now(), now(), $1, $2, $3, $4, $5, $6, $7, $8, 'user')",
            )
            .bind(graph.schedule)
            .bind(user)
            .bind(graph.persona)
            .bind(graph.model)
            .bind(schedule_text(user, graph.schedule, "name", "Daily"))
            .bind(schedule_text(user, graph.schedule, "cron", "0 9 * * *"))
            .bind(schedule_text(user, graph.schedule, "timezone", "UTC"))
            .bind(schedule_text(user, graph.schedule, "prompt", "Summarize the news.")),
            chat(graph.chat, user, graph.model)
                .bind(Some(graph.persona))
                .bind(Some(graph.schedule)),
            chat(graph.elsewhere, user, graph.model)
                .bind(Some(graph.assistant))
                .bind(None::<Uuid>),
            sqlx::query("UPDATE schedules SET source_chat_id = $1 WHERE id = $2")
                .bind(graph.elsewhere)
                .bind(graph.schedule),
            sqlx::query(
                "INSERT INTO chat_tool_servers (chat_id, tool_server_id, user_id, enabled) \
                 VALUES ($1, $2, $3, true)",
            )
            .bind(graph.elsewhere)
            .bind(graph.tool_server)
            .bind(user),
            sqlx::query(
                "INSERT INTO chat_tool_approvals (chat_id, tool_server_id, user_id, tool_name) \
                 VALUES ($1, $2, $3, 'search')",
            )
            .bind(graph.chat)
            .bind(graph.tool_server)
            .bind(user),
            sqlx::query(
                "INSERT INTO messages \
                 (created_at, updated_at, id, user_id, chat_id, role, status, parts, text_content) \
                 VALUES (now(), now(), $1, $2, $3, 'user', 'complete', $4, $5)",
            )
            .bind(question)
            .bind(user)
            .bind(graph.chat)
            .bind(sealed(user, question, "messages", "parts", r#"[{"type":"text","v":1,"text":"Hello"}]"#))
            .bind(sealed(user, question, "messages", "text_content", "Hello")),
            sqlx::query(
                "INSERT INTO messages \
                 (created_at, updated_at, id, user_id, chat_id, model_id, provider_id, role, \
                  status, finish_reason, context_hash, parts, text_content) \
                 VALUES (now(), now(), $1, $2, $3, $4, $5, 'assistant', 'complete', 'stop', \
                  $6, $7, $8)",
            )
            .bind(graph.reply)
            .bind(user)
            .bind(graph.chat)
            .bind(graph.model)
            .bind(graph.provider)
            .bind(vec![7_u8; 32])
            .bind(sealed(user, graph.reply, "messages", "parts", r#"[{"type":"text","v":1,"text":"Hi"}]"#))
            .bind(sealed(user, graph.reply, "messages", "text_content", "Hi")),
            sqlx::query(
                "INSERT INTO turn_contexts (created_at, chat_id, user_id, hash, system, tools, files) \
                 VALUES (now(), $1, $2, $3, $4, $5, $6)",
            )
            .bind(graph.chat)
            .bind(user)
            .bind(vec![7_u8; 32])
            .bind(sealed(user, turn, "turn_contexts", "system", "You are helpful."))
            .bind(sealed(user, turn, "turn_contexts", "tools", "[]"))
            .bind(sealed(user, turn, "turn_contexts", "files", "[]")),
            sqlx::query(
                "INSERT INTO chat_summaries (source_tokens, tokens, duration_ms, created_at, \
                 chat_id, user_id, through_message_id, model, summary) \
                 VALUES (900, 4, 1500, now(), $1, $2, $3, $4, $5)",
            )
            .bind(graph.chat)
            .bind(user)
            .bind(graph.reply)
            .bind(sealed(user, graph.chat, "chat_summaries", "model", "gpt-5"))
            .bind(sealed(user, graph.chat, "chat_summaries", "summary", "They said hi.")),
            sqlx::query(
                "INSERT INTO notes (starts_at, ends_at, created_at, id, user_id, chat_id, content) \
                 VALUES (now(), now(), now(), $1, $2, $3, 'They said hi.')",
            )
            .bind(Uuid::now_v7())
            .bind(user)
            .bind(graph.chat),
            file(graph.persona_file, user)
                .bind(Some(graph.persona))
                .bind(None::<Uuid>),
            file(graph.chat_file, user)
                .bind(None::<Uuid>)
                .bind(Some(graph.chat)),
            content(graph.persona_file),
            content(graph.chat_file),
            sqlx::query("INSERT INTO document_pages (file_id, page, content) VALUES ($1, 1, 'Hi')")
                .bind(graph.chat_file),
            sqlx::query("INSERT INTO file_indexes (created_at, file_id) VALUES (now(), $1)")
                .bind(graph.chat_file),
            sqlx::query("INSERT INTO file_chunks (file_id, part, content) VALUES ($1, 1, 'Hi')")
                .bind(graph.chat_file),
            sqlx::query(
                "INSERT INTO memories (created_at, updated_at, id, user_id, persona_id, chat_id, \
                 accepted, enabled, source, content) \
                 VALUES (now(), now(), $1, $2, $3, $4, true, true, 'model', $5)",
            )
            .bind(graph.memory)
            .bind(user)
            .bind(graph.persona)
            .bind(graph.chat)
            .bind(sealed(user, graph.memory, "memories", "content", "Vegetarian.")),
            sqlx::query(
                "INSERT INTO chat_memories_off (chat_id, memory_id, user_id) VALUES ($1, $2, $3)",
            )
            .bind(graph.chat)
            .bind(graph.memory)
            .bind(user),
            sqlx::query(
                "INSERT INTO chat_access (chat_id, user_id, mode) VALUES ($1, $2, 'selected')",
            )
            .bind(graph.chat)
            .bind(user),
            sqlx::query(
                "INSERT INTO chat_access_chats (chat_id, readable_id, user_id) VALUES ($1, $2, $3)",
            )
            .bind(graph.chat)
            .bind(graph.elsewhere)
            .bind(user),
            sqlx::query(
                "INSERT INTO persona_access (persona_id, user_id, mode) VALUES ($1, $2, 'selected')",
            )
            .bind(graph.persona)
            .bind(user),
            sqlx::query(
                "INSERT INTO persona_access_chats (persona_id, readable_id, user_id) \
                 VALUES ($1, $2, $3)",
            )
            .bind(graph.persona)
            .bind(graph.elsewhere)
            .bind(user),
            sqlx::query(
                "INSERT INTO plugin_sources (created_at, updated_at, id, user_id, kind, url, name, \
                 catalogs) VALUES (now(), now(), $1, $2, 'repository', $3, $4, $5)",
            )
            .bind(source)
            .bind(user)
            .bind(sealed(user, source, "plugin_sources", "url", "https://example.com"))
            .bind(sealed(user, source, "plugin_sources", "name", "Example"))
            .bind(sealed(user, source, "plugin_sources", "catalogs", "[]")),
            sqlx::query(
                "INSERT INTO plugins (created_at, updated_at, id, user_id, tool_server_id, enabled, \
                 kind, url, key, name, description, location, content) VALUES (now(), now(), $1, \
                 $2, $3, true, 'mcp', $4, $5, $6, $7, $8, $9)",
            )
            .bind(plugin)
            .bind(user)
            .bind(graph.tool_server)
            .bind(sealed(user, plugin, "plugins", "url", "https://example.com"))
            .bind(sealed(user, plugin, "plugins", "key", "home"))
            .bind(sealed(user, plugin, "plugins", "name", "Home"))
            .bind(sealed(user, plugin, "plugins", "description", "Lights"))
            .bind(sealed(user, plugin, "plugins", "location", "https://mcp.example.com"))
            .bind(sealed(user, plugin, "plugins", "content", "https://mcp.example.com")),
            sqlx::query(
                "INSERT INTO plugin_modules (plugin_id, user_id, file) VALUES ($1, $2, $3)",
            )
            .bind(plugin)
            .bind(user)
            .bind(sealed(user, plugin, "plugin_modules", "file", "\0")),
            sqlx::query(
                "INSERT INTO persona_plugins (persona_id, plugin_id, user_id, enabled) \
                 VALUES ($1, $2, $3, false)",
            )
            .bind(graph.persona)
            .bind(plugin)
            .bind(user),
            sqlx::query(
                "INSERT INTO file_scans (file_id, page, content) VALUES ($1, 2, 'Scanned')",
            )
            .bind(graph.chat_file),
            sqlx::query(
                "INSERT INTO sealed_accounts (version, user_id, phase) VALUES (1, $1, 'opened')",
            )
            .bind(user),
            sqlx::query(
                "INSERT INTO sealed_records (updated_at, version, kind, user_id, id, kid, sealed) \
                 VALUES (now(), 1, 1, $1, $1, 'key', '\\x01')",
            )
            .bind(user),
            sqlx::query(
                "INSERT INTO sealed_files (updated_at, user_id, id, kid, sealed) \
                 VALUES (now(), $1, $1, 'key', '\\x01')",
            )
            .bind(user),
            sqlx::query("INSERT INTO opening_records (kind, user_id, id, rows) VALUES (1, $1, $1, '{}')")
                .bind(user),
            sqlx::query("INSERT INTO opening_files (user_id, id, bytes) VALUES ($1, $1, '')")
                .bind(user),
        ];
        for statement in statements {
            statement.execute(pool).await.expect("fixture row inserted");
        }
        graph
    }
}

/// Shares `owner`'s tool server with selected users, grants it and `owner`'s model to `grantee`,
/// and points every kind of `grantee`'s reference at them: the persona's default model and tool
/// server, the schedule's and the other chat's model, the chat's tool server and approval,
/// the reply's model and provider, a sign-in in progress, and `grantee`'s own credentials.
pub async fn share(pool: &DbPool, owner: &Graph, grantee: &Graph) {
    let user = grantee.user;
    let statements = [
        sqlx::query(
            "UPDATE tool_servers SET shared = true, audience = 'selected', \
             oauth_tokens_sealed = NULL, oauth_expires_at = NULL, oauth_refreshable = false \
             WHERE id = $1",
        )
        .bind(owner.tool_server),
        sqlx::query(
            "INSERT INTO model_grants (created_at, model_id, user_id) VALUES (now(), $1, $2)",
        )
        .bind(owner.model)
        .bind(user),
        sqlx::query(
            "INSERT INTO tool_server_grants (created_at, tool_server_id, user_id) \
             VALUES (now(), $1, $2)",
        )
        .bind(owner.tool_server)
        .bind(user),
        sqlx::query(
            "INSERT INTO tool_server_credentials \
             (created_at, updated_at, oauth_expires_at, tool_server_id, user_id, \
             oauth_refreshable, oauth_tokens_sealed) \
             VALUES (now(), now(), now(), $1, $2, true, '\\x05')",
        )
        .bind(owner.tool_server)
        .bind(user),
        sqlx::query("UPDATE personas SET default_model_id = $1 WHERE id = $2")
            .bind(owner.model)
            .bind(grantee.persona),
        sqlx::query(
            "INSERT INTO persona_tool_servers (persona_id, tool_server_id, user_id) \
             VALUES ($1, $2, $3)",
        )
        .bind(grantee.persona)
        .bind(owner.tool_server)
        .bind(user),
        sqlx::query("UPDATE schedules SET model_id = $1 WHERE id = $2")
            .bind(owner.model)
            .bind(grantee.schedule),
        sqlx::query("UPDATE chats SET model_id = $1 WHERE id = $2")
            .bind(owner.model)
            .bind(grantee.elsewhere),
        sqlx::query(
            "INSERT INTO chat_tool_servers (chat_id, tool_server_id, user_id, enabled) \
             VALUES ($1, $2, $3, true)",
        )
        .bind(grantee.chat)
        .bind(owner.tool_server)
        .bind(user),
        sqlx::query(
            "INSERT INTO chat_tool_approvals (chat_id, tool_server_id, user_id, tool_name) \
             VALUES ($1, $2, $3, 'search')",
        )
        .bind(grantee.elsewhere)
        .bind(owner.tool_server)
        .bind(user),
        sqlx::query("UPDATE messages SET model_id = $1, provider_id = $2 WHERE id = $3")
            .bind(owner.model)
            .bind(owner.provider)
            .bind(grantee.reply),
        sqlx::query(
            "INSERT INTO oauth_flows \
             (created_at, expires_at, id, user_id, tool_server_id, state_hash, sealed) \
             VALUES (now(), now() + interval '10 minutes', $1, $2, $3, \
             sha256(convert_to($1::text, 'UTF8')), '\\x06')",
        )
        .bind(Uuid::now_v7())
        .bind(user)
        .bind(owner.tool_server),
    ];
    for statement in statements {
        statement
            .execute(pool)
            .await
            .expect("shared reference written");
    }
}

/// A chat insert on `model`; bind `persona_id` and `schedule_id` next.
fn chat(id: Uuid, user: Uuid, model: Uuid) -> Query<'static, Postgres, PgArguments> {
    sqlx::query(
        "INSERT INTO chats \
         (created_at, updated_at, id, user_id, model_id, title, instructions, past_answers, past_calls, persona_id, schedule_id) \
         VALUES (now(), now(), $1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(id)
    .bind(user)
    .bind(model)
    .bind(sealed(user, id, "chats", "title", "Chat"))
    .bind(sealed(user, id, "chats", "instructions", ""))
    .bind(sealed(user, id, "chats", "past_answers", "[]"))
    .bind(sealed(user, id, "chats", "past_calls", "[]"))
}

/// A file insert; bind `persona_id` and `chat_id` next.
fn file(id: Uuid, user: Uuid) -> Query<'static, Postgres, PgArguments> {
    sqlx::query(
        "INSERT INTO files \
         (created_at, size_bytes, token_estimate, id, user_id, name, media_type, sha256, \
          persona_id, chat_id) \
         VALUES (now(), 5, 2, $1, $2, 'notes.txt', 'text/plain', sha256('hello'), $3, $4)",
    )
    .bind(id)
    .bind(user)
}

fn content(file: Uuid) -> Query<'static, Postgres, PgArguments> {
    sqlx::query("INSERT INTO file_contents (file_id, bytes) VALUES ($1, 'hello')").bind(file)
}

/// How many rows of `table` match `filter` (a SQL condition on `$1`).
pub async fn count(pool: &DbPool, table: &str, filter: &str, id: Uuid) -> i64 {
    let sql = format!("SELECT count(*) FROM {table} WHERE {filter}");
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_one(pool)
        .await
        .expect("rows counted")
}

/// The SQLSTATE `sql` fails with, or `None` when it succeeds.
pub async fn failure<'c, E>(executor: E, sql: &str) -> Option<String>
where
    E: sqlx::Executor<'c, Database = Postgres>,
{
    match sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(executor)
        .await
    {
        Ok(_) => None,
        Err(sqlx::Error::Database(error)) => error.code().map(|code| code.into_owned()),
        Err(error) => panic!("unexpected error for {sql}: {error}"),
    }
}
