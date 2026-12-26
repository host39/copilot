//! Plaintext rows to records and back. All statements are made from the layout in
//! `copilot-core` ([`RecordKind::parts`]), so a column is named in one place. `$1` is the user.

use copilot_core::{Missing, RecordKind, RecordPart, Reference, UserId};
use sqlx::PgConnection;

/// The order in which rows are written: each table after the ones its rows name. A reference to a
/// later table, or to its own, is set at the end.
const ORDER: [&str; 24] = [
    "user_settings",
    "retention",
    "tool_servers",
    "plugin_sources",
    "plugins",
    "personas",
    "persona_tool_servers",
    "persona_plugins",
    "persona_access",
    "schedules",
    "chats",
    "persona_access_chats",
    "chat_tool_servers",
    "chat_tool_approvals",
    "chat_access",
    "chat_access_chats",
    "memories",
    "chat_memories_off",
    "messages",
    "chat_summaries",
    "notes",
    "turn_contexts",
    "files",
    "file_scans",
];

/// Tables whose rows belong to a file, not to a user.
const UNOWNED: [&str; 1] = ["file_scans"];

fn position(table: &str) -> usize {
    let found = ORDER.iter().position(|name| *name == table);
    // Connections and models are the operator's and always there.
    found.unwrap_or_default()
}

/// Whether the row that `reference` names is written only after the ones of `table`.
fn is_later(table: &str, reference: &Reference) -> bool {
    ORDER.contains(&reference.table) && position(reference.table) >= position(table)
}

/// Rows that other people's shared servers are part of stay behind: nothing in an encrypted
/// account can use them.
fn is_private(part: &RecordPart) -> &'static str {
    if part.table == "tool_servers" {
        " AND NOT plain.shared"
    } else if part.columns.contains(&"tool_server_id") {
        " AND plain.tool_server_shared IS NOT TRUE"
    } else {
        ""
    }
}

/// The rows of a part, which for scanned pages are in two places. A page that came back from an
/// encrypted account and was read again since is in both.
fn source(part: &RecordPart) -> &'static str {
    if part.table == "file_scans" {
        "(SELECT file_id, page, content FROM document_pages WHERE scanned \
         UNION ALL SELECT file_id, page, content FROM file_scans scan \
         WHERE NOT EXISTS (SELECT FROM document_pages page \
         WHERE page.file_id = scan.file_id AND page.page = scan.page))"
    } else {
        part.table
    }
}

fn object(part: &RecordPart) -> String {
    let columns = part.columns.iter();
    let pairs: Vec<String> = columns
        .map(|column| format!("'{column}', plain.\"{column}\""))
        .collect();
    format!("jsonb_build_object({})", pairs.join(", "))
}

/// The records of a kind with an id after `$2`, at most `$3` and up to `$4` bytes of them.
pub(super) fn export(kind: RecordKind) -> String {
    let (main, others) = kind.parts().split_first().expect("a kind with rows");
    let mut rows = format!(
        "jsonb_build_object('{}', jsonb_build_array({}))",
        main.table,
        object(main)
    );
    for part in others {
        rows.push_str(&format!(
            " || COALESCE((SELECT jsonb_build_object('{table}', jsonb_agg({object})) \
             FROM {source} plain WHERE plain.{id} = main.id{private} HAVING count(*) > 0), '{{}}')",
            table = part.table,
            object = object(part),
            source = source(part),
            id = part.id,
            private = is_private(part),
        ));
    }
    // `plain` is the main row in its own object, `main` its id for the others.
    format!(
        "SELECT id, rows FROM ( \
           SELECT id, rows, sum(octet_length(rows::text)) OVER (ORDER BY id) AS bytes, \
             row_number() OVER (ORDER BY id) AS place FROM ( \
         SELECT main.id, {rows} AS rows FROM {table} plain, LATERAL (SELECT plain.{id} AS id) main \
         WHERE plain.user_id = $1 AND ($2::uuid IS NULL OR plain.{id} > $2){private} \
         ORDER BY plain.{id} LIMIT $3) next) page WHERE place = 1 OR bytes <= $4 ORDER BY id",
        table = main.table,
        id = main.id,
        private = is_private(main),
    )
}

/// How many plaintext records of a kind, whose number is `$2`, have no sealed one.
pub(super) fn unsealed(kind: RecordKind) -> String {
    let main = &kind.parts()[0];
    format!(
        "SELECT count(*) FROM {table} plain WHERE plain.user_id = $1{private} \
         AND NOT EXISTS (SELECT FROM sealed_records sealed \
         WHERE sealed.user_id = $1 AND sealed.kind = $2 AND sealed.id = plain.{id})",
        table = main.table,
        id = main.id,
        private = is_private(main),
    )
}

/// The rows of a part in the records that were kept aside, as `plain`, with the record's id.
fn staged(kind: RecordKind, part: &RecordPart) -> String {
    format!(
        "opening_records opened, jsonb_populate_recordset(NULL::{table}, \
         opened.rows -> '{table}') plain WHERE opened.user_id = $1 AND opened.kind = {number}",
        table = part.table,
        number = kind.number(),
    )
}

/// Finds the row that a column of `plain` names, if it is there and the user's own.
fn target(reference: &Reference) -> String {
    let (table, column) = (reference.table, reference.column);
    let owner = if ORDER.contains(&table) {
        " AND target.user_id = $1"
    } else {
        ""
    };
    format!("SELECT target.id FROM {table} target WHERE target.id = plain.\"{column}\"{owner}")
}

fn insert(kind: RecordKind, part: &RecordPart, slots: u64) -> String {
    let main = &kind.parts()[0];
    let is_main = main.table == part.table;
    let mut columns = Vec::new();
    let mut values = Vec::new();
    if !UNOWNED.contains(&part.table) {
        columns.push("user_id".to_owned());
        values.push("$1".to_owned());
    }
    // The id of a turn context is made from its other columns.
    if part.id != "user_id" && part.table != "turn_contexts" {
        columns.push(part.id.to_owned());
        values.push("opened.id".to_owned());
    }
    let mut filter = String::new();
    // Each database counts the order of messages itself.
    for column in part.columns.iter().filter(|column| **column != "seq") {
        let reference = part.references.iter().find(|item| item.column == *column);
        columns.push(format!("\"{column}\""));
        // The window sees only schedules whose persona survived. Keep the first enabled
        // schedules by id, regardless of the order in which batches arrived.
        if part.table == "schedules" && matches!(*column, "enabled" | "next_run_at") {
            let off = if *column == "enabled" {
                "false"
            } else {
                "NULL"
            };
            values.push(format!(
                "CASE WHEN count(*) FILTER (WHERE plain.enabled) OVER (ORDER BY opened.id) > {slots} \
                 THEN {off} ELSE plain.{column} END"
            ));
            continue;
        }
        values.push(match reference {
            Some(reference) if reference.missing == Missing::Clear => {
                if is_later(part.table, reference) {
                    "NULL".to_owned()
                } else {
                    format!("({})", target(reference))
                }
            }
            _ => format!("plain.\"{column}\""),
        });
        if let Some(reference) = reference.filter(|item| item.missing == Missing::Drop) {
            filter.push_str(&format!(
                " AND (plain.\"{column}\" IS NULL OR EXISTS ({}))",
                target(reference)
            ));
        }
    }
    if !is_main {
        filter.push_str(&format!(
            " AND EXISTS (SELECT FROM {} main WHERE main.{} = opened.id AND main.user_id = $1)",
            main.table, main.id
        ));
    }
    let order = if part.columns.contains(&"seq") {
        " ORDER BY plain.seq, opened.id"
    } else {
        ""
    };
    format!(
        "INSERT INTO {table} ({columns}) SELECT {values} FROM {staged}{filter}{order}",
        table = part.table,
        columns = columns.join(", "),
        values = values.join(", "),
        staged = staged(kind, part),
    )
}

/// Sets a reference that could not be there yet when its row was written.
fn link(kind: RecordKind, part: &RecordPart, reference: &Reference) -> String {
    format!(
        "UPDATE {table} written SET \"{column}\" = ({target}) FROM {staged} \
         AND written.{id} = opened.id AND written.user_id = $1",
        table = part.table,
        column = reference.column,
        target = target(reference),
        staged = staged(kind, part),
        id = part.id,
    )
}

/// Every statement that moves rows to their tables, in order.
fn statements(slots: u64) -> Vec<String> {
    let kinds = RecordKind::PLAIN.into_iter();
    let mut parts: Vec<_> = kinds
        .flat_map(|kind| kind.parts().iter().map(move |part| (kind, part)))
        .collect();
    parts.sort_by_key(|(_, part)| position(part.table));
    let mut statements: Vec<_> = parts
        .iter()
        .map(|(kind, part)| insert(*kind, part, slots))
        .collect();
    for (kind, part) in parts {
        for reference in part.references {
            if reference.missing == Missing::Clear && is_later(part.table, reference) {
                statements.push(link(kind, part, reference));
            }
        }
    }
    statements
}

/// Moves everything that was kept aside to its tables. `false` when a file has no content or
/// another one than its record says.
pub(super) async fn import(
    connection: &mut PgConnection,
    user: UserId,
    slots: u64,
) -> Result<bool, sqlx::Error> {
    for sql in statements(slots) {
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(user.uuid())
            .execute(&mut *connection)
            .await?;
    }
    sqlx::query(
        "INSERT INTO file_contents (file_id, bytes) SELECT files.id, opened.bytes \
         FROM opening_files opened JOIN files ON files.id = opened.id \
         WHERE opened.user_id = $1 AND files.user_id = $1 \
         AND files.size_bytes = octet_length(opened.bytes) \
         AND files.sha256 = sha256(opened.bytes)",
    )
    .bind(user.uuid())
    .execute(&mut *connection)
    .await?;
    sqlx::query_scalar(
        "SELECT NOT EXISTS (SELECT FROM files WHERE user_id = $1 \
         AND NOT EXISTS (SELECT FROM file_contents content WHERE content.file_id = files.id))",
    )
    .bind(user.uuid())
    .fetch_one(connection)
    .await
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::types::DbPool;

    #[test]
    fn every_part_has_its_place_and_what_drops_a_row_comes_before_it() {
        let mut count = 0;
        for part in RecordKind::PLAIN.iter().flat_map(|kind| kind.parts()) {
            count += 1;
            assert!(ORDER.contains(&part.table), "{}", part.table);
            for reference in part.references {
                let is_drop = reference.missing == Missing::Drop;
                assert!(
                    !(is_drop && is_later(part.table, reference)),
                    "{reference:?}"
                );
            }
        }
        assert_eq!(count, ORDER.len());
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn restore_writes_scans_only_for_owned_files(pool: DbPool) {
        let mut connection = pool.acquire().await.unwrap();
        sqlx::raw_sql(
            "CREATE TEMP TABLE files (id uuid PRIMARY KEY, user_id uuid);
             CREATE TEMP TABLE file_scans (file_id uuid REFERENCES files, page integer, content text);
             CREATE TEMP TABLE opening_records (id uuid, user_id uuid, kind smallint, rows jsonb);",
        )
        .execute(&mut *connection)
        .await
        .unwrap();

        let (owner, other) = (Uuid::now_v7(), Uuid::now_v7());
        let (owned_file, other_file, missing_file) =
            (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
        sqlx::query("INSERT INTO files (id, user_id) VALUES ($1, $2), ($3, $4)")
            .bind(owned_file)
            .bind(owner)
            .bind(other_file)
            .bind(other)
            .execute(&mut *connection)
            .await
            .unwrap();

        let kind = RecordKind::File;
        sqlx::query(
            "INSERT INTO opening_records (id, user_id, kind, rows)
             SELECT id, $1, $2, '{\"file_scans\":[{\"page\":1,\"content\":\"A page.\"}]}'::jsonb
             FROM unnest($3::uuid[]) AS id",
        )
        .bind(owner)
        .bind(kind.number())
        .bind([owned_file, other_file, missing_file])
        .execute(&mut *connection)
        .await
        .unwrap();

        let scans = &kind.parts()[1];
        sqlx::query(sqlx::AssertSqlSafe(insert(kind, scans, 0)))
            .bind(owner)
            .execute(&mut *connection)
            .await
            .unwrap();
        let restored: Vec<Uuid> = sqlx::query_scalar("SELECT file_id FROM file_scans")
            .fetch_all(&mut *connection)
            .await
            .unwrap();
        assert_eq!(restored, [owned_file]);
    }
}
