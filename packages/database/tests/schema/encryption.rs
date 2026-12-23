//! An account on its way to sealed records and back (docs/adr/013-encrypted-accounts.md): nothing
//! readable stays behind, everything returns as it was, and no column is forgotten.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bytes::Bytes;
use copilot_core::{
    Outcome, Phase, PlainRecord, RecordKind, RecordPage as Page, ScheduleRepository, SealedChange,
    SealedFile, SealedRepository, SystemClock, UserId,
};
use copilot_database::{DbPool, PgStore};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::fixtures::{self, Graph, TABLES, UNOWNED};

/// Columns that no record has: the owner, what sharing a tool server adds, the order of messages
/// in one database, and what the server finds out about a document by reading it.
const LEFT_OUT: &[(&str, &[&str])] = &[
    (
        "",
        &["user_id", "tool_server_owner_id", "tool_server_shared"],
    ),
    ("tool_servers", &["shared", "audience", "credentials"]),
    (
        "files",
        &[
            "text_bytes",
            "blank_pages",
            "unscanned_pages",
            "scan_requested",
            "read_failure",
        ],
    ),
];

/// Tables with nothing to seal: the operator's, what can be made again, a sign-in in progress,
/// access to other people's tool servers, and the sealed records themselves.
const NOT_SEALED: &[&str] = &[
    "document_pages",
    "file_chunks",
    "file_contents",
    "file_indexes",
    "model_grants",
    "models",
    "oauth_flows",
    "opening_files",
    "opening_records",
    "plugin_modules",
    "provider_deployments",
    "providers",
    "sealed_accounts",
    "sealed_files",
    "sealed_records",
    "tool_server_credentials",
    "tool_server_grants",
];

/// One record at a time, so the next page has to go on where this one ends.
const PAGE: Page = Page {
    records: 10,
    bytes: 1,
};

fn store(pool: &DbPool) -> PgStore {
    PgStore::new(pool.clone(), Arc::new(SystemClock))
}

async fn plain(store: &PgStore, user: UserId) -> Vec<PlainRecord> {
    let mut all = Vec::new();
    for kind in RecordKind::PLAIN {
        let mut after = None;
        loop {
            let page = store
                .plain(user, kind, after, PAGE)
                .await
                .expect("exported");
            let Some(last) = page.last() else { break };
            after = Some(last.id);
            all.extend(page);
        }
    }
    all
}

/// The records as they are compared: a message without its place, which each database counts.
fn comparable(records: Vec<PlainRecord>) -> BTreeMap<(i16, Uuid), Value> {
    let entries = records.into_iter().map(|record| {
        let mut rows = record.rows;
        if let Some(message) = rows.pointer_mut("/messages/0") {
            message["seq"].take();
        }
        ((record.kind.number(), record.id), rows)
    });
    entries.collect()
}

/// Seals everything, with the plaintext as "ciphertext" that the server never looks into.
async fn seal(store: &PgStore, user: UserId, records: &[PlainRecord]) {
    let changes: Vec<SealedChange> = records
        .iter()
        .map(|record| SealedChange {
            base: 0,
            kind: record.kind.number(),
            id: record.id,
            kid: "key".to_owned(),
            sealed: record.rows.to_string().into_bytes(),
        })
        .collect();
    let written = store.write(user, &changes).await.expect("written");
    assert!(written.expect("sealing").iter().all(Option::is_some));
}

async fn seal_files(store: &PgStore, user: UserId, graph: &Graph) {
    for id in [graph.project_file, graph.chat_file] {
        let file = SealedFile {
            kid: "key".to_owned(),
            sealed: Bytes::from_static(b"hello"),
        };
        let stored = store.put_file(user, id, &file, 100).await;
        assert_eq!(stored.expect("stored"), Outcome::Done);
    }
}

async fn rows(pool: &DbPool, user: Uuid) -> BTreeMap<&'static str, i64> {
    let mut counts = BTreeMap::new();
    for table in TABLES.iter().filter(|table| !UNOWNED.contains(table)) {
        let count = fixtures::count(pool, table, "user_id = $1", user).await;
        counts.insert(*table, count);
    }
    counts
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn every_column_is_sealed_or_left_out_on_purpose(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let mut layout = BTreeSet::new();
    let mut tables = BTreeSet::new();
    for part in RecordKind::PLAIN.iter().flat_map(|kind| kind.parts()) {
        tables.insert(part.table);
        layout.insert((part.table.to_owned(), part.id.to_owned()));
        for column in part.columns {
            layout.insert((part.table.to_owned(), (*column).to_owned()));
        }
    }
    let columns: Vec<(String, String)> = sqlx::query_as(
        "SELECT table_name::text, column_name::text FROM information_schema.columns \
         WHERE table_schema = 'public' AND NOT table_name = ANY($1) AND table_name <> '_sqlx_migrations'",
    )
    .bind(NOT_SEALED)
    .fetch_all(&pool)
    .await
    .expect("columns listed");
    for (table, column) in &columns {
        let is_left_out = LEFT_OUT
            .iter()
            .any(|(of, names)| (of.is_empty() || of == table) && names.contains(&column.as_str()));
        let is_sealed = layout.contains(&(table.clone(), column.clone()));
        assert!(is_sealed || is_left_out, "{table}.{column}");
    }
    let known: BTreeSet<&str> = NOT_SEALED.iter().copied().chain(tables).collect();
    assert_eq!(known, TABLES.iter().copied().collect());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn an_account_is_sealed_and_comes_back_as_it_was(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let id = fixtures::user(&pool).await;
    let other = fixtures::user(&pool).await;
    let graph = Graph::insert(&pool, id).await;
    let others = Graph::insert(&pool, other).await;
    fixtures::share(&pool, &others, &graph).await;
    sqlx::query("UPDATE chats SET forked_from_id = $1 WHERE id = $2")
        .bind(graph.standalone)
        .bind(graph.chat)
        .execute(&pool)
        .await
        .expect("forked");
    let kept = rows(&pool, other).await;
    let (store, user) = (store(&pool), UserId::new(id));

    assert!(store.shares(UserId::new(other)).await.unwrap());
    assert!(!store.shares(user).await.unwrap());
    assert!(store.seal(user).await.unwrap());
    let due = store.due(chrono::Utc::now(), 10, &[], &[]).await.unwrap();
    let owners: Vec<UserId> = due.iter().map(|schedule| schedule.user_id()).collect();
    assert_eq!(
        owners,
        [UserId::new(other)],
        "a frozen schedule does not run"
    );

    let records = plain(&store, user).await;
    let missing = store.unsealed(user).await.unwrap();
    assert_eq!(
        missing,
        records.len() as u64 + 2,
        "all records and two files"
    );
    assert!(
        !records.iter().any(|record| {
            record
                .rows
                .to_string()
                .contains(&others.tool_server.to_string())
        }),
        "nothing names another person's tool server"
    );
    seal(&store, user, &records).await;
    seal_files(&store, user, &graph).await;
    assert_eq!(store.unsealed(user).await.unwrap(), 0);
    let (_, size) = store.file(user, graph.chat_file).await.unwrap().unwrap();
    assert_eq!(size, 5);
    let piece = store.piece(user, graph.chat_file, 1, 3).await.unwrap();
    assert_eq!(&piece[..], b"ell");
    assert!(store.finish_seal(user).await.unwrap());
    for (table, count) in rows(&pool, id).await {
        let stays = matches!(
            table,
            "sealed_accounts"
                | "sealed_records"
                | "sealed_files"
                | "opening_files"
                | "opening_records"
                | "model_grants"
                | "tool_server_grants"
        );
        assert_eq!(count > 0, stays, "{table}");
    }

    // All of it was sent in one go, in no order that helps.
    let version = store.state(user).await.unwrap().unwrap().version;
    assert!(
        !store.open(user, version - 1).await.unwrap(),
        "a change was missed"
    );
    assert!(store.open(user, version).await.unwrap());
    let mut mixed = records.clone();
    mixed.reverse();
    assert!(store.stage(user, &mixed).await.unwrap());
    let early = store.finish_open(user, version).await.unwrap();
    assert_eq!(early, Outcome::Invalid, "the files are missing");
    for file in [graph.project_file, graph.chat_file] {
        let hello = Bytes::from_static(b"hello");
        let full = store.stage_file(user, file, hello.clone(), 4).await;
        assert_eq!(full.unwrap(), Outcome::Full);
        let staged = store.stage_file(user, file, hello, 10).await;
        assert_eq!(staged.unwrap(), Outcome::Done);
    }
    let done = store.finish_open(user, version).await.unwrap();
    assert_eq!(done, Outcome::Done);
    let back = comparable(plain(&store, user).await);
    assert_eq!(back, comparable(records));
    sqlx::query(
        "INSERT INTO document_pages (file_id, page, scanned, content) \
         VALUES ($1, 2, true, 'Scanned')",
    )
    .bind(graph.chat_file)
    .execute(&pool)
    .await
    .expect("read again");
    let again = comparable(plain(&store, user).await);
    assert_eq!(again, back, "a page that was read again is there once");
    let state = store.state(user).await.unwrap().unwrap();
    assert_eq!(state.phase, Phase::Opened);
    let order: Vec<String> =
        sqlx::query_scalar("SELECT role FROM messages WHERE chat_id = $1 ORDER BY seq")
            .bind(graph.chat)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(order, ["user", "assistant"]);
    assert_eq!(rows(&pool, other).await, kept);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn what_names_something_gone_is_dropped_or_cleared(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let id = fixtures::user(&pool).await;
    let graph = Graph::insert(&pool, id).await;
    let (store, user) = (store(&pool), UserId::new(id));
    assert!(store.seal(user).await.unwrap());
    let records = plain(&store, user).await;
    seal(&store, user, &records).await;
    seal_files(&store, user, &graph).await;
    assert!(store.finish_seal(user).await.unwrap());
    let version = store.state(user).await.unwrap().unwrap().version;
    assert!(store.open(user, version).await.unwrap());
    // Another device deleted the project while this one wrote into it.
    let rest: Vec<PlainRecord> = records
        .into_iter()
        .filter(|record| record.id != graph.project)
        .collect();
    assert!(store.stage(user, &rest).await.unwrap());
    let done = store.finish_open(user, version).await.unwrap();
    assert_eq!(done, Outcome::Done);
    for (table, left) in [
        ("projects", 0),
        ("schedules", 0),
        ("memories", 0),
        ("files", 0),
        ("messages", 0),
        ("tool_servers", 1),
        ("chats", 1),
    ] {
        let count = fixtures::count(&pool, table, "user_id = $1", id).await;
        assert_eq!(count, left, "{table}");
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn rows_that_break_a_rule_change_nothing(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let id = fixtures::user(&pool).await;
    let (store, user) = (store(&pool), UserId::new(id));
    assert!(store.seal(user).await.unwrap());
    assert!(store.finish_seal(user).await.unwrap());
    assert!(store.open(user, 0).await.unwrap());
    let memory = |source: &str| PlainRecord {
        kind: RecordKind::Memory,
        id: Uuid::now_v7(),
        rows: json!({ "memories": [{
            "created_at": "2026-12-22T00:00:00Z", "updated_at": "2026-12-22T00:00:00Z",
            "accepted": true, "enabled": true, "source": source, "content": "Vegetarian.",
        }] }),
    };
    let records = [memory("user"), memory("nobody")];
    assert!(store.stage(user, &records).await.unwrap());
    let refused = store.finish_open(user, 0).await.unwrap();
    assert_eq!(refused, Outcome::Invalid);
    assert_eq!(
        fixtures::count(&pool, "memories", "user_id = $1", id).await,
        0
    );
    let state = store.state(user).await.unwrap().unwrap();
    assert_eq!(
        state.phase,
        Phase::Opening,
        "still to be finished or undone"
    );
    assert!(store.cancel_open(user).await.unwrap());
    assert_eq!(
        fixtures::count(&pool, "opening_records", "user_id = $1", id).await,
        0
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn one_of_two_changes_of_a_version_is_accepted(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let user = UserId::new(fixtures::user(&pool).await);
    let store = store(&pool);
    let change = |base: i64, sealed: &[u8]| SealedChange {
        base,
        kind: 9,
        id: Uuid::nil(),
        kid: "key".to_owned(),
        sealed: sealed.to_vec(),
    };
    assert_eq!(
        store.write(user, &[change(0, b"a")]).await.unwrap(),
        None,
        "not encrypted"
    );
    assert!(store.seal(user).await.unwrap());
    let first = store
        .write(user, &[change(0, b"a")])
        .await
        .unwrap()
        .unwrap();
    let base = first[0].expect("accepted");
    let changes = [change(base, b"b")];
    let (one, two) = tokio::join!(store.write(user, &changes), store.write(user, &changes));
    let accepted = [one.unwrap().unwrap()[0], two.unwrap().unwrap()[0]];
    assert_eq!(accepted.iter().flatten().count(), 1, "{accepted:?}");
    let records = store.records(user, base, PAGE).await.unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].sealed, b"b");
}
