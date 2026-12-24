//! What is synchronized. `records` has a row for each thing, which triggers keep: a change of any
//! of its rows counts, whoever made it, also a deletion that went along with another.

use copilot_core::{RecordKind, RecordPart};

pub(super) const ALL: [RecordKind; 14] = [
    RecordKind::Settings,
    RecordKind::Connection,
    RecordKind::ToolServer,
    RecordKind::PluginSource,
    RecordKind::Plugin,
    RecordKind::Persona,
    RecordKind::Schedule,
    RecordKind::Chat,
    RecordKind::Memory,
    RecordKind::Message,
    RecordKind::TurnContext,
    RecordKind::File,
    RecordKind::Retention,
    RecordKind::Note,
];

const CONNECTION: &[RecordPart] = &[RecordPart {
    table: "connections",
    id: "id",
    columns: &["created_at", "updated_at", "definition"],
    references: &[],
}];

/// With what two devices need to agree on, and a server does not have.
const NOTE: &[RecordPart] = &[RecordPart {
    columns: &[
        "starts_at",
        "ends_at",
        "created_at",
        "corrected_at",
        "chat_id",
        "deleted",
        "replaced",
        "content",
    ],
    ..RecordKind::Note.parts()[0]
}];

pub(super) fn parts(kind: RecordKind) -> &'static [RecordPart] {
    match kind {
        RecordKind::Connection => CONNECTION,
        RecordKind::Note => NOTE,
        _ => kind.parts(),
    }
}

/// The statements that make the triggers, from the layout of the records.
pub(super) fn triggers() -> String {
    let mut sql = String::new();
    for kind in ALL {
        for part in parts(kind) {
            let (table, id) = (part.table, part.id);
            let columns = part.columns.join(", ");
            for (event, name, row) in [
                ("INSERT".to_owned(), "insert", "new"),
                (format!("UPDATE OF {columns}"), "update", "new"),
                ("DELETE".to_owned(), "delete", "old"),
            ] {
                sql.push_str(&format!(
                    "CREATE TRIGGER {table}_record_{name} AFTER {event} ON {table} \
                     WHEN NOT EXISTS (SELECT 1 FROM quiet) BEGIN \
                     INSERT INTO records (changed_at, kind, id) \
                     VALUES (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now'), {number}, {row}.{id}) \
                     ON CONFLICT (kind, id) DO UPDATE SET changed_at = excluded.changed_at, \
                     rev = rev + 1, dirty = 1; END;\n",
                    number = kind.number(),
                ));
            }
        }
    }
    sql
}

pub(super) fn kind(number: i64) -> Option<RecordKind> {
    ALL.into_iter()
        .find(|kind| i64::from(kind.number()) == number)
}

/// The table with the thing itself, and the column with its id.
pub(super) fn main(kind: RecordKind) -> (&'static str, &'static str) {
    let part = &parts(kind)[0];
    (part.table, part.id)
}

/// What a reference to `table` names: the kind of its records, and the column with their id.
/// `None` for connections and models, which each device asks for itself.
pub(super) fn target(table: &str) -> Option<(RecordKind, &'static str)> {
    ALL.into_iter().find_map(|kind| {
        let part = parts(kind).iter().find(|part| part.table == table)?;
        Some((kind, part.id))
    })
}
