//! Tenant isolation keys, `CHECK` constraints, and column defaults.

use copilot_database::DbPool;
use uuid::Uuid;

use crate::fixtures::{self, CHECK_VIOLATION, FOREIGN_KEY_VIOLATION, Graph, TABLES, UNOWNED};

/// Tables that reference `auth.users (id)` directly. Every other owner-scoped table reaches it
/// through a composite key to one of these. Grants, own credentials, and sign-ins in progress
/// may name another user's shared item, so they reference their user directly.
const OWNERS: &[&str] = &[
    "chats",
    "memories",
    "model_grants",
    "oauth_flows",
    "personas",
    "plugin_sources",
    "plugins",
    "retention",
    "schedules",
    "sealed_accounts",
    "tool_server_credentials",
    "tool_server_grants",
    "tool_servers",
    "user_settings",
];

/// A foreign key of a `public` table: its table, columns, referenced table (schema-qualified
/// when not `public`), referenced columns, delete action, and the columns `SET NULL` clears.
#[derive(Debug, sqlx::FromRow)]
struct ForeignKey {
    table: String,
    columns: Vec<String>,
    target: String,
    referenced: Vec<String>,
    action: String,
    cleared: Vec<String>,
}

async fn foreign_keys(pool: &DbPool) -> Vec<ForeignKey> {
    sqlx::query_as(
        "SELECT src.relname::text AS table, \
           ARRAY(SELECT a.attname::text FROM unnest(c.conkey) WITH ORDINALITY k(num, pos) \
             JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = k.num \
             ORDER BY k.pos) AS columns, \
           CASE WHEN dst_ns.nspname = 'public' THEN dst.relname::text \
             ELSE dst_ns.nspname || '.' || dst.relname END AS target, \
           ARRAY(SELECT a.attname::text FROM unnest(c.confkey) WITH ORDINALITY k(num, pos) \
             JOIN pg_attribute a ON a.attrelid = c.confrelid AND a.attnum = k.num \
             ORDER BY k.pos) AS referenced, \
           c.confdeltype::text AS action, \
           ARRAY(SELECT a.attname::text FROM unnest(c.confdelsetcols) AS k(num) \
             JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = k.num) AS cleared \
         FROM pg_constraint c \
         JOIN pg_class src ON src.oid = c.conrelid \
         JOIN pg_namespace src_ns ON src_ns.oid = src.relnamespace \
         JOIN pg_class dst ON dst.oid = c.confrelid \
         JOIN pg_namespace dst_ns ON dst_ns.oid = dst.relnamespace \
         WHERE c.contype = 'f' AND src_ns.nspname = 'public' \
         ORDER BY src.relname, c.conname",
    )
    .fetch_all(pool)
    .await
    .expect("foreign keys listed")
}

/// The columns that leave the OAuth mode, which a stdio server needs.
const NO_SIGN_IN: &str = "auth_mode = 'none', oauth_client_id = NULL, \
     oauth_client_secret_sealed = NULL, oauth_tokens_sealed = NULL, oauth_expires_at = NULL, \
     oauth_refreshable = false";

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn owner_scoped_tables_carry_a_user_id(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let owned: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.columns \
         WHERE table_schema = 'public' AND column_name = 'user_id' AND is_nullable = 'NO' \
           AND data_type = 'uuid' ORDER BY table_name",
    )
    .fetch_all(&pool)
    .await
    .expect("columns listed");
    let expected: Vec<&str> = TABLES
        .iter()
        .copied()
        .filter(|table| !UNOWNED.contains(table))
        .collect();
    assert_eq!(owned, expected);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn references_keep_rows_with_their_owner(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let keys = foreign_keys(&pool).await;
    assert!(!keys.is_empty());

    let mut owners = Vec::new();
    for key in &keys {
        match key.target.as_str() {
            "auth.users" => {
                assert_eq!(key.columns, ["user_id"], "{key:?}");
                assert_eq!(key.referenced, ["id"], "{key:?}");
                assert_eq!(key.action, "c", "deleting an account cascades: {key:?}");
                owners.push(key.table.as_str());
            }
            "files" if UNOWNED.contains(&key.table.as_str()) => {
                assert_eq!(key.columns, ["file_id"], "{key:?}");
                assert_eq!(key.action, "c", "{key:?}");
            }
            "sealed_accounts" => {
                assert_eq!(key.columns, ["user_id"], "{key:?}");
                assert_eq!(key.action, "c", "{key:?}");
            }
            "models" | "providers" => {
                assert_eq!(key.referenced, ["id"], "{key:?}");
                let owned = UNOWNED.contains(&key.table.as_str()) || key.table == "model_grants";
                let action = if owned { "c" } else { "n" };
                assert_eq!(key.action, action, "{key:?}");
            }
            _ => {
                assert!(
                    !key.target.contains('.'),
                    "only auth.users is outside public"
                );
                match key.columns.len() {
                    2 => {
                        assert_eq!(
                            key.columns[1], "user_id",
                            "composite with the owner: {key:?}"
                        );
                        assert_eq!(key.referenced, ["id", "user_id"], "{key:?}");
                        match key.action.as_str() {
                            "c" => assert!(key.cleared.is_empty(), "{key:?}"),
                            "n" => assert_eq!(
                                key.cleared,
                                [key.columns[0].clone()],
                                "SET NULL clears the reference, never user_id: {key:?}"
                            ),
                            _ => panic!("every reference cascades or sets null: {key:?}"),
                        }
                    }
                    3 => {
                        // A reference to a shareable item carries the item's owner and whether
                        // it is shared; `CHECK (<ref>_owner_id = user_id OR <ref>_shared)`
                        // keeps another user's personal items out.
                        let stem = key.columns[0]
                            .strip_suffix("_id")
                            .expect("a reference column ends in _id");
                        assert_eq!(
                            key.columns,
                            [
                                key.columns[0].clone(),
                                format!("{stem}_owner_id"),
                                format!("{stem}_shared"),
                            ],
                            "{key:?}"
                        );
                        assert_eq!(key.referenced, ["id", "user_id", "shared"], "{key:?}");
                        assert!(
                            matches!(key.action.as_str(), "c" | "n") && key.cleared.is_empty(),
                            "cascades, or SET NULL clears the reference and its owner key, \
                             never user_id: {key:?}"
                        );
                    }
                    _ => panic!("unexpected key shape: {key:?}"),
                }
            }
        }
    }
    owners.sort_unstable();
    assert_eq!(owners, OWNERS);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn rows_cannot_reference_another_users_rows(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let first = fixtures::user(&pool).await;
    let second = fixtures::user(&pool).await;
    let a = Graph::insert(&pool, first).await;
    let b = Graph::insert(&pool, second).await;

    let statements = [
        format!(
            "UPDATE persona_tool_servers SET tool_server_id = '{}' WHERE persona_id = '{}'",
            a.tool_server, b.persona
        ),
        format!(
            "UPDATE personas SET parent_id = '{}' WHERE id = '{}'",
            a.assistant, b.persona
        ),
        format!(
            "UPDATE schedules SET persona_id = '{}' WHERE id = '{}'",
            a.persona, b.schedule
        ),
        format!(
            "UPDATE schedules SET source_chat_id = '{}' WHERE id = '{}'",
            a.chat, b.schedule
        ),
        format!(
            "UPDATE chats SET persona_id = '{}' WHERE id = '{}'",
            a.persona, b.chat
        ),
        format!(
            "UPDATE chats SET schedule_id = '{}' WHERE id = '{}'",
            a.schedule, b.chat
        ),
        format!(
            "UPDATE chat_tool_servers SET tool_server_id = '{}' WHERE chat_id = '{}'",
            a.tool_server, b.elsewhere
        ),
        format!(
            "UPDATE chat_tool_approvals SET tool_server_id = '{}' WHERE chat_id = '{}'",
            a.tool_server, b.chat
        ),
        format!(
            "UPDATE messages SET chat_id = '{}' WHERE id = '{}'",
            a.chat, b.reply
        ),
        format!(
            "UPDATE turn_contexts SET chat_id = '{}', hash = decode(repeat('08', 32), 'hex') \
             WHERE chat_id = '{}'",
            a.chat, b.chat
        ),
        format!(
            "UPDATE chat_summaries SET through_message_id = '{}' WHERE chat_id = '{}'",
            a.reply, b.chat
        ),
        format!(
            "UPDATE notes SET chat_id = '{}' WHERE chat_id = '{}'",
            a.chat, b.chat
        ),
        format!(
            "UPDATE memories SET persona_id = '{}' WHERE id = '{}'",
            a.persona, b.memory
        ),
        format!(
            "UPDATE memories SET chat_id = '{}' WHERE id = '{}'",
            a.chat, b.memory
        ),
        format!(
            "UPDATE chat_memories_off SET memory_id = '{}' WHERE chat_id = '{}'",
            a.memory, b.chat
        ),
        format!(
            "UPDATE chat_access_chats SET readable_id = '{}' WHERE chat_id = '{}'",
            a.elsewhere, b.chat
        ),
        format!(
            "UPDATE files SET persona_id = '{}' WHERE id = '{}'",
            a.persona, b.persona_file
        ),
        format!(
            "UPDATE files SET chat_id = '{}' WHERE id = '{}'",
            a.chat, b.chat_file
        ),
    ];
    for statement in &statements {
        assert_eq!(
            fixtures::failure(&pool, statement).await.as_deref(),
            Some(FOREIGN_KEY_VIOLATION),
            "{statement}"
        );
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn rows_reference_shared_servers_but_never_personal_ones(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let first = fixtures::user(&pool).await;
    let second = fixtures::user(&pool).await;
    let a = Graph::insert(&pool, first).await;
    let b = Graph::insert(&pool, second).await;

    // Grants and own credentials name shared servers only.
    for statement in [
        format!(
            "INSERT INTO tool_server_grants (created_at, tool_server_id, user_id) \
             VALUES (now(), '{}', '{}')",
            a.tool_server, second
        ),
        format!(
            "INSERT INTO tool_server_credentials (created_at, updated_at, tool_server_id, \
             user_id, headers_sealed) VALUES (now(), now(), '{}', '{}', '\\x07')",
            a.tool_server, second
        ),
    ] {
        assert_eq!(
            fixtures::failure(&pool, &statement).await.as_deref(),
            Some(CHECK_VIOLATION),
            "{statement}"
        );
    }

    fixtures::share(&pool, &a, &b).await;
    let owner_key = "(tool_server_owner_id, tool_server_shared)";
    let references = |user: Uuid| {
        let sql = format!(
            "SELECT {owner_key}::text FROM persona_tool_servers \
             WHERE tool_server_id = $1 AND user_id = $2"
        );
        sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql))
            .bind(a.tool_server)
            .bind(user)
            .fetch_one(&pool)
    };
    for user in [first, second] {
        assert_eq!(
            references(user).await.expect("reference read"),
            format!("({first},t)"),
            "every reference carries the shared server's owner"
        );
    }
    // The trigger derives the owner key from the referenced row, whatever a statement writes.
    let forged = format!(
        "UPDATE persona_tool_servers SET tool_server_id = tool_server_id, \
         tool_server_owner_id = '{second}', tool_server_shared = false \
         WHERE tool_server_id = '{}' AND user_id = '{second}'",
        a.tool_server
    );
    assert_eq!(fixtures::failure(&pool, &forged).await, None);
    assert_eq!(
        references(second).await.expect("reference read"),
        format!("({first},t)")
    );
    // b's own server stays personal: a cannot name it.
    let personal = format!(
        "UPDATE persona_tool_servers SET tool_server_id = '{}' WHERE persona_id = '{}'",
        b.tool_server, a.persona
    );
    assert_eq!(
        fixtures::failure(&pool, &personal).await.as_deref(),
        Some(FOREIGN_KEY_VIOLATION)
    );

    // Unsharing while other users name the server is refused: the repository clears them first.
    let unshare = format!(
        "UPDATE tool_servers SET shared = false, audience = NULL WHERE id = '{}'",
        a.tool_server
    );
    assert!(fixtures::failure(&pool, &unshare).await.is_some());
    // A shared tool server keeps no sign-in of its own.
    let own_sign_in = format!(
        "UPDATE tool_servers SET oauth_tokens_sealed = '\\x08' WHERE id = '{}'",
        a.tool_server
    );
    assert_eq!(
        fixtures::failure(&pool, &own_sign_in).await.as_deref(),
        Some(CHECK_VIOLATION)
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_new_owner_of_a_shared_server_moves_every_reference(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let first = fixtures::user(&pool).await;
    let second = fixtures::user(&pool).await;
    let third = fixtures::user(&pool).await;
    let a = Graph::insert(&pool, first).await;
    let b = Graph::insert(&pool, second).await;
    fixtures::share(&pool, &a, &b).await;

    let statement = format!(
        "UPDATE tool_servers SET user_id = '{third}' WHERE id = '{}'",
        a.tool_server
    );
    assert_eq!(fixtures::failure(&pool, &statement).await, None);
    for table in [
        "tool_server_grants",
        "tool_server_credentials",
        "chat_tool_servers",
        "persona_tool_servers",
        "chat_tool_approvals",
        "oauth_flows",
    ] {
        let moved = format!("user_id = $1 AND tool_server_owner_id = '{third}'");
        assert_eq!(
            fixtures::count(&pool, table, &moved, second).await,
            1,
            "{table}"
        );
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn checks_reject_values_core_cannot_read(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let user = fixtures::user(&pool).await;
    let g = Graph::insert(&pool, user).await;
    let user_message = format!("role = 'user' AND chat_id = '{}'", g.chat);

    let rejected = [
        format!(
            "UPDATE providers SET audience = 'nobody' WHERE id = '{}'",
            g.provider
        ),
        format!(
            "UPDATE models SET context_window = -1 WHERE id = '{}'",
            g.model
        ),
        format!(
            "UPDATE models SET max_output_tokens = -1 WHERE id = '{}'",
            g.model
        ),
        format!(
            "UPDATE tool_servers SET slug = 'Docs' WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET slug = '' WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET slug = 'abcdefghijklm' WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET slug = 'my_docs' WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET approval = 'never' WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET tools_cached = '{{}}' WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET tools_fetched_at = now() WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET transport = 'ws' WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET url = NULL WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET command = '/bin/server' WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET env_sealed = '\\x01' WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET transport = 'stdio', url = NULL, command = '/bin/server', \
             args = '{{}}', cwd = 'docs' WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET transport = 'stdio', url = NULL, args = '{{}}', cwd = 'docs', \
             {NO_SIGN_IN} WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET transport = 'stdio', url = NULL, command = '/bin/server', \
             cwd = 'docs', {NO_SIGN_IN} WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET transport = 'stdio', command = '/bin/server', \
             args = '{{}}', cwd = 'docs', {NO_SIGN_IN} WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE personas SET reasoning = 'max' WHERE id = '{}'",
            g.persona
        ),
        format!(
            "UPDATE personas SET kind = 'expert' WHERE id = '{}'",
            g.assistant
        ),
        format!(
            "UPDATE personas SET kind = 'assistant' WHERE id = '{}'",
            g.persona
        ),
        format!(
            "UPDATE personas SET privileged = true WHERE id = '{}'",
            g.persona
        ),
        format!(
            "UPDATE personas SET builtin_tools = '{{web}}' WHERE id = '{}'",
            g.persona
        ),
        format!(
            "UPDATE personas SET builtin_tools = '{{schedules,web}}' WHERE id = '{}'",
            g.persona
        ),
        format!(
            "UPDATE schedules SET reasoning = 'max' WHERE id = '{}'",
            g.schedule
        ),
        format!(
            "UPDATE schedules SET on_ask = 'ask' WHERE id = '{}'",
            g.schedule
        ),
        format!(
            "UPDATE schedules SET on_missed = 'later' WHERE id = '{}'",
            g.schedule
        ),
        format!(
            "UPDATE schedules SET created_by = 'system' WHERE id = '{}'",
            g.schedule
        ),
        format!(
            "UPDATE schedules SET last_status = 'cancelled' WHERE id = '{}'",
            g.schedule
        ),
        format!(
            "UPDATE schedules SET consecutive_failures = -1 WHERE id = '{}'",
            g.schedule
        ),
        format!(
            "UPDATE schedules SET enabled = false WHERE id = '{}'",
            g.schedule
        ),
        format!("UPDATE chats SET reasoning = 'max' WHERE id = '{}'", g.chat),
        format!(
            "UPDATE chats SET builtin_tools = '{{web}}' WHERE id = '{}'",
            g.chat
        ),
        format!(
            "UPDATE messages SET role = 'system' WHERE id = '{}'",
            g.reply
        ),
        format!(
            "UPDATE messages SET status = 'done' WHERE id = '{}'",
            g.reply
        ),
        format!(
            "UPDATE messages SET finish_reason = 'max_tokens' WHERE id = '{}'",
            g.reply
        ),
        format!(
            "UPDATE messages SET context_hash = decode(repeat('07', 31), 'hex') WHERE id = '{}'",
            g.reply
        ),
        format!(
            "UPDATE messages SET context_hash = decode(repeat('07', 32), 'hex') WHERE {user_message}"
        ),
        format!(
            "UPDATE turn_contexts SET reasoning = 'max' WHERE chat_id = '{}'",
            g.chat
        ),
        format!(
            "UPDATE turn_contexts SET hash = decode(repeat('07', 31), 'hex') WHERE chat_id = '{}'",
            g.chat
        ),
        format!(
            "UPDATE files SET chat_id = '{}' WHERE id = '{}'",
            g.chat, g.persona_file
        ),
        format!(
            "UPDATE files SET persona_id = NULL WHERE id = '{}'",
            g.persona_file
        ),
        format!(
            "UPDATE files SET size_bytes = -1 WHERE id = '{}'",
            g.persona_file
        ),
        format!(
            "UPDATE files SET token_estimate = -1 WHERE id = '{}'",
            g.persona_file
        ),
        format!(
            "UPDATE files SET page_count = -1 WHERE id = '{}'",
            g.persona_file
        ),
        format!(
            "UPDATE files SET sha256 = decode(repeat('09', 31), 'hex') WHERE id = '{}'",
            g.persona_file
        ),
    ];
    for statement in &rejected {
        assert_eq!(
            fixtures::failure(&pool, statement).await.as_deref(),
            Some(CHECK_VIOLATION),
            "{statement}"
        );
    }

    let accepted = [
        format!(
            "UPDATE providers SET audience = 'everyone' WHERE id = '{}'",
            g.provider
        ),
        format!(
            "UPDATE tool_servers SET slug = 'abcdefghij12' WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE tool_servers SET tools_cached = '{{}}', tools_fetched_at = now() WHERE id = '{}'",
            g.tool_server
        ),
        format!(
            "UPDATE personas SET builtin_tools = '{{schedules,files}}' WHERE id = '{}'",
            g.persona
        ),
        format!(
            "UPDATE chats SET builtin_tools = '{{}}' WHERE id = '{}'",
            g.chat
        ),
        format!(
            "UPDATE schedules SET enabled = false, next_run_at = NULL WHERE id = '{}'",
            g.schedule
        ),
        format!(
            "UPDATE schedules SET enabled = true WHERE id = '{}'",
            g.schedule
        ),
        format!(
            "UPDATE files SET page_count = 3 WHERE id = '{}'",
            g.persona_file
        ),
        // Last: the graph's server becomes a stdio server.
        format!(
            "UPDATE tool_servers SET transport = 'stdio', url = NULL, command = '/bin/server', \
             args = '{{--flag}}', env_sealed = '\\x05', cwd = 'docs', {NO_SIGN_IN} \
             WHERE id = '{}'",
            g.tool_server
        ),
    ];
    for statement in &accepted {
        assert_eq!(
            fixtures::failure(&pool, statement).await,
            None,
            "{statement}"
        );
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn columns_default_as_specified(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let user = fixtures::user(&pool).await;
    let g = Graph::insert(&pool, user).await;

    let sealed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND data_type = 'bytea' \
         AND is_nullable = 'NO' AND column_default IS NULL AND ( \
          (table_name = 'user_settings' AND column_name = 'instructions') OR \
          (table_name = 'personas' AND column_name IN ('name','icon','purpose','instructions')))",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(sealed, 5, "even an empty string needs its own seal");

    let checks = [
        ("tool_servers", "enabled", g.tool_server, "true"),
        (
            "tool_servers",
            "tools_review_required",
            g.tool_server,
            "false",
        ),
        ("tool_servers", "approval", g.tool_server, "ask"),
        ("tool_servers", "tool_modes::text", g.tool_server, "{}"),
        ("tool_servers", "shared", g.tool_server, "false"),
        ("tool_servers", "credentials", g.tool_server, "per_user"),
        ("personas", "pinned", g.persona, "false"),
        ("personas", "privileged", g.persona, "false"),
        ("personas", "kind", g.assistant, "assistant"),
        ("personas", "builtin_tools::text", g.persona, "{files}"),
        ("personas", "coalesce(reasoning, 'null')", g.persona, "null"),
        ("schedules", "enabled", g.schedule, "true"),
        ("schedules", "consecutive_failures", g.schedule, "0"),
        ("schedules", "on_ask", g.schedule, "deny"),
        ("schedules", "on_missed", g.schedule, "run"),
        ("chats", "pinned", g.chat, "false"),
        ("chats", "voice_replies", g.chat, "false"),
        (
            "chats",
            "coalesce(builtin_tools::text, 'null')",
            g.chat,
            "null",
        ),
        ("files", "included", g.persona_file, "true"),
    ];
    for (table, expression, id, expected) in checks {
        assert_eq!(
            value(&pool, table, expression, id).await,
            expected,
            "{table}.{expression}"
        );
    }

    let seq: Vec<i64> =
        sqlx::query_scalar("SELECT seq FROM messages WHERE chat_id = $1 ORDER BY seq")
            .bind(g.chat)
            .fetch_all(&pool)
            .await
            .expect("messages read");
    assert_eq!(seq.len(), 2);
    assert!(seq[0] < seq[1], "seq orders messages as written");
    let manual = format!(
        "INSERT INTO messages (seq, created_at, updated_at, id, user_id, chat_id, role, status, parts) \
         VALUES (1, now(), now(), '{}', '{}', '{}', 'user', 'complete', '[]')",
        Uuid::now_v7(),
        g.user,
        g.chat
    );
    assert!(
        fixtures::failure(&pool, &manual).await.is_some(),
        "seq is generated always"
    );
}

/// `expression` of the row of `table` with `id`, as text.
async fn value(pool: &DbPool, table: &str, expression: &str, id: Uuid) -> String {
    let sql = format!("SELECT ({expression})::text FROM {table} WHERE id = $1");
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_one(pool)
        .await
        .expect("value read")
}
