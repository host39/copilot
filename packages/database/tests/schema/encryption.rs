//! An account on its way to sealed records and back (docs/adr/013-encrypted-accounts.md): nothing
//! readable stays behind, everything returns as it was, and no column is forgotten.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bytes::Bytes;
use copilot_core::testing::FakeCipher;
use copilot_core::{
    Outcome, Phase, PlainRecord, RecordKind, RecordPage as Page, ScheduleRepository, SealedChange,
    SealedFile, SealedQuota, SealedRepository, SystemClock, UserId,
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

const QUOTA: SealedQuota = SealedQuota { max_storage_mb: 1 };

fn store(pool: &DbPool) -> PgStore {
    PgStore::new(
        pool.clone(),
        Arc::new(SystemClock),
        Arc::new(FakeCipher::new()),
    )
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
    let written = store.write(user, &changes, QUOTA).await.expect("written");
    assert!(written.expect("sealing").iter().all(Option::is_some));
}

async fn seal_files(store: &PgStore, user: UserId, graph: &Graph) {
    for id in [graph.persona_file, graph.chat_file] {
        let file = SealedFile {
            kid: "key".to_owned(),
            sealed: Bytes::from_static(b"hello"),
        };
        let stored = store.put_file(user, id, &file, QUOTA.bytes()).await;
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
        .bind(graph.elsewhere)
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
    // Only the text parts are authoritative, even after a device supplied a stale projection.
    let message = mixed
        .iter_mut()
        .find(|row| row.kind == RecordKind::Message)
        .unwrap();
    message.rows["messages"][0]["text_content"] = Value::String("stale projection".to_owned());
    assert!(store.stage(user, &mixed, QUOTA).await.unwrap());
    let early = store.finish_open(user, version).await.unwrap();
    assert_eq!(early, Outcome::Invalid, "the files are missing");
    for file in [graph.persona_file, graph.chat_file] {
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
    // Another device deleted the persona while this one wrote into it.
    let rest: Vec<PlainRecord> = records
        .into_iter()
        .filter(|record| record.id != graph.persona)
        .collect();
    assert!(store.stage(user, &rest, QUOTA).await.unwrap());
    let done = store.finish_open(user, version).await.unwrap();
    assert_eq!(done, Outcome::Done);
    for (table, left) in [
        ("personas", 1),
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
async fn staging_bills_portable_text_before_sealing_and_rolls_back_bad_replacements(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let user = UserId::new(fixtures::user(&pool).await);
    let store = store(&pool);
    assert!(store.seal(user).await.unwrap());
    assert!(store.finish_seal(user).await.unwrap());
    assert!(store.open(user, 0).await.unwrap());
    // At zero MB, the fixed overhead gives a 2 KiB staging budget.
    let quota = SealedQuota { max_storage_mb: 0 };
    let settings = |text: Value| PlainRecord {
        kind: RecordKind::Settings,
        id: user.uuid(),
        rows: json!({"user_settings": [{"instructions": text}]}),
    };
    let first = settings(json!("s".repeat(1300)));
    let bytes = first.rows.to_string().len();
    assert!(store.stage(user, &[first], quota).await.unwrap());
    let malformed = store
        .stage(user, &[settings(json!(42))], quota)
        .await
        .unwrap_err();
    assert_eq!(malformed.code(), "VALIDATION_ERROR");
    let large = settings(json!("s".repeat(2200)));
    let full = store.stage(user, &[large], quota).await.unwrap_err();
    assert_eq!(full.code(), "STORAGE_FULL");
    let remaining: i32 =
        sqlx::query_scalar("SELECT logical_bytes FROM opening_records WHERE user_id = $1")
            .bind(user.uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(usize::try_from(remaining).unwrap(), bytes);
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
    assert!(store.stage(user, &records, QUOTA).await.unwrap());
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
        store.write(user, &[change(0, b"a")], QUOTA).await.unwrap(),
        None,
        "not encrypted"
    );
    assert!(store.seal(user).await.unwrap());
    let first = store
        .write(user, &[change(0, b"a")], QUOTA)
        .await
        .unwrap()
        .unwrap();
    let base = first[0].expect("accepted");
    let changes = [change(base, b"b")];
    let (one, two) = tokio::join!(
        store.write(user, &changes, QUOTA),
        store.write(user, &changes, QUOTA)
    );
    let accepted = [one.unwrap().unwrap()[0], two.unwrap().unwrap()[0]];
    assert_eq!(accepted.iter().flatten().count(), 1, "{accepted:?}");
    let records = store.records(user, base, PAGE).await.unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].sealed, b"b");
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn restore_limits_active_schedules(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let user = UserId::new(fixtures::user(&pool).await);
    let store = store(&pool);
    assert!(store.seal(user).await.unwrap());
    assert!(store.finish_seal(user).await.unwrap());
    assert!(store.open(user, 0).await.unwrap());
    let persona = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO personas (created_at, updated_at, id, user_id, name, icon, purpose, instructions) \
         VALUES (now(), now(), $1, $2, $3, $4, $5, $6)",
    )
    .bind(persona)
    .bind(user.uuid())
    .bind(fixtures::persona_text(user.uuid(), persona, "name", "Work"))
    .bind(fixtures::persona_text(user.uuid(), persona, "icon", ""))
    .bind(fixtures::persona_text(user.uuid(), persona, "purpose", ""))
    .bind(fixtures::persona_text(user.uuid(), persona, "instructions", ""))
    .execute(&pool)
    .await
    .unwrap();
    // A schedule that is already on keeps its place, even with a later id.
    let existing = Uuid::from_u128(22);
    sqlx::query(
        "INSERT INTO schedules (created_at, updated_at, id, user_id, persona_id, name, cron, \
         timezone, prompt, created_by) VALUES (now(), now(), $1, $2, $3, $4, $5, $6, $7, 'user')",
    )
    .bind(existing)
    .bind(user.uuid())
    .bind(persona)
    .bind(fixtures::schedule_text(
        user.uuid(),
        existing,
        "name",
        "Existing",
    ))
    .bind(fixtures::schedule_text(
        user.uuid(),
        existing,
        "cron",
        "0 9 * * *",
    ))
    .bind(fixtures::schedule_text(
        user.uuid(),
        existing,
        "timezone",
        "UTC",
    ))
    .bind(fixtures::schedule_text(
        user.uuid(),
        existing,
        "prompt",
        "News",
    ))
    .execute(&pool)
    .await
    .unwrap();
    let schedule = |index: u128| PlainRecord {
        kind: RecordKind::Schedule,
        id: Uuid::from_u128(index),
        rows: json!({"schedules": [{
            "created_at": "2026-12-22T00:00:00Z", "updated_at": "2026-12-22T00:00:00Z",
            "next_run_at": "2026-12-23T09:00:00Z", "enabled": true, "consecutive_failures": 0,
            "name": "Daily", "persona_id": persona, "cron": "0 9 * * *", "timezone": "UTC",
            "prompt": "News", "on_ask": "deny", "on_missed": "run", "created_by": "user"
        }]}),
    };
    let records: Vec<_> = (1..=21).rev().map(schedule).collect();
    for batch in records.chunks(7) {
        assert!(store.stage(user, batch, QUOTA).await.unwrap());
    }
    assert_eq!(store.finish_open(user, 0).await.unwrap(), Outcome::Done);
    assert_eq!(store.count_enabled(user).await.unwrap(), 20);
    let disabled: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM schedules WHERE user_id = $1 AND NOT enabled AND next_run_at IS NULL ORDER BY id",
    )
    .bind(user.uuid())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(disabled, [Uuid::from_u128(20), Uuid::from_u128(21)]);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn restore_preserves_excess_assistants(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let user = UserId::new(fixtures::user(&pool).await);
    let store = store(&pool);
    assert!(store.seal(user).await.unwrap());
    let records: Vec<_> = (0..101)
        .map(|_| PlainRecord {
            kind: RecordKind::Persona,
            id: Uuid::now_v7(),
            rows: json!({"personas": [{
                "created_at": "2026-12-22T00:00:00Z", "updated_at": "2026-12-22T00:00:00Z",
                "pinned": false, "privileged": false, "kind": "assistant", "name": "Work",
                "icon": "", "purpose": "", "instructions": "", "builtin_tools": []
            }]}),
        })
        .collect();
    seal(&store, user, &records).await;
    assert!(store.finish_seal(user).await.unwrap());
    let version = store.state(user).await.unwrap().unwrap().version;
    assert!(store.open(user, version).await.unwrap());
    for batch in records.chunks(50) {
        assert!(store.stage(user, batch, QUOTA).await.unwrap());
    }
    let error = store.finish_open(user, version).await.unwrap_err();
    assert_eq!(error.code(), "PERSONA_LIMIT");
    assert_eq!(
        fixtures::count(&pool, "personas", "user_id = $1", user.uuid()).await,
        0
    );
    assert!(store.cancel_open(user).await.unwrap());
    assert_eq!(
        fixtures::count(&pool, "sealed_records", "user_id = $1", user.uuid()).await,
        101
    );
    assert!(store.open(user, version).await.unwrap());
    assert!(store.stage(user, &records[..100], QUOTA).await.unwrap());
    assert_eq!(
        store.finish_open(user, version).await.unwrap(),
        Outcome::Done
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn full_storage_allows_recovery(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let user = UserId::new(fixtures::user(&pool).await);
    let store = store(&pool);
    assert!(store.seal(user).await.unwrap());
    assert!(store.finish_seal(user).await.unwrap());
    let file = SealedFile {
        kid: "key".into(),
        sealed: Bytes::from(vec![0; 1024]),
    };
    let id = Uuid::now_v7();
    let put = |id| store.put_file(user, id, &file, QUOTA.bytes());
    assert_eq!(put(id).await.unwrap(), Outcome::Done);
    let change = |id, base, size| SealedChange {
        base,
        id,
        kind: RecordKind::Memory.number(),
        kid: "key".into(),
        sealed: vec![0; size],
    };
    let record = Uuid::now_v7();
    let size = QUOTA.bytes() as usize
        - file.sealed.len()
        - 2 * (SealedQuota::ROW_BYTES as usize + file.kid.len());
    let write = async |change| store.write(user, &[change], QUOTA).await;
    let accepted = write(change(record, 0, size)).await.unwrap().unwrap();
    let base = accepted[0].unwrap();
    assert_eq!(put(Uuid::now_v7()).await.unwrap(), Outcome::Full);
    assert_eq!(
        write(change(Uuid::now_v7(), 0, 1))
            .await
            .unwrap_err()
            .code(),
        "STORAGE_FULL"
    );
    assert_eq!(
        write(change(record, base, size + 64 * 1024 + 1))
            .await
            .unwrap_err()
            .code(),
        "STORAGE_FULL"
    );
    assert_eq!(store.state(user).await.unwrap().unwrap().version, base);
    let accepted = write(change(record, base, size + 1))
        .await
        .unwrap()
        .unwrap();
    // A deletion on a device replaces the record with a small sealed note.
    let tombstone = change(record, accepted[0].unwrap(), 80);
    let accepted = write(tombstone).await.unwrap().unwrap();
    assert!(store.delete_file(user, id).await.unwrap());
    let version = accepted[0].unwrap();
    assert!(store.open(user, version).await.unwrap());
    assert_eq!(
        store.finish_open(user, version).await.unwrap(),
        Outcome::Done
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn concurrent_writes_share_storage(pool: DbPool) {
    fixtures::migrated(&pool).await;
    let user = UserId::new(fixtures::user(&pool).await);
    let store = store(&pool);
    assert!(store.seal(user).await.unwrap());
    let half = QUOTA.bytes() as usize / 2;
    let file = SealedFile {
        kid: "key".into(),
        sealed: Bytes::from(vec![0; half]),
    };
    let changes = [SealedChange {
        base: 0,
        id: Uuid::now_v7(),
        kind: RecordKind::Memory.number(),
        kid: "key".into(),
        sealed: vec![0; half],
    }];
    let (records, file) = tokio::join!(
        store.write(user, &changes, QUOTA),
        store.put_file(user, Uuid::now_v7(), &file, QUOTA.bytes()),
    );
    match file.unwrap() {
        Outcome::Done => assert_eq!(records.unwrap_err().code(), "STORAGE_FULL"),
        Outcome::Full => assert_eq!(records.unwrap(), Some(vec![Some(1)])),
        unexpected => panic!("unexpected file outcome {unexpected:?}"),
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn restore_validates_every_chunk_and_the_full_digest_before_committing(pool: DbPool) {
    use copilot_core::{FileId, FileRepository};
    use sha2::{Digest, Sha256};

    fixtures::migrated(&pool).await;
    let id = fixtures::user(&pool).await;
    let graph = Graph::insert(&pool, id).await;
    let (store, user) = (store(&pool), UserId::new(id));
    assert!(store.seal(user).await.unwrap());
    let mut records = plain(&store, user).await;
    seal(&store, user, &records).await;
    seal_files(&store, user, &graph).await;
    assert!(store.finish_seal(user).await.unwrap());
    let version = store.state(user).await.unwrap().unwrap().version;
    assert!(store.open(user, version).await.unwrap());

    let file = graph.chat_file;
    let bytes = Bytes::from(vec![42; 3 * 512 * 1024 + 17]);
    let size = bytes.len() as u64;
    let record = records
        .iter_mut()
        .find(|r| r.kind == RecordKind::File && r.id == file)
        .unwrap();
    let metadata = &mut record.rows["files"][0];
    metadata["size_bytes"] = json!(size);
    metadata["sha256"] = json!(copilot_records::bytea::to_text(&Sha256::digest(&bytes)));
    assert!(store.stage(user, &records, QUOTA).await.unwrap());

    let hello = Bytes::from_static(b"hello");
    let quota = size + hello.len() as u64;
    assert_eq!(
        store
            .stage_file(user, graph.persona_file, hello, quota)
            .await
            .unwrap(),
        Outcome::Done
    );
    let put = async |data: Bytes| store.stage_file(user, file, data, quota).await.unwrap();
    let mut wrong = bytes.to_vec();
    wrong[bytes.len() - 1] ^= 1;
    assert_eq!(put(wrong.into()).await, Outcome::Done);
    assert_eq!(
        store.finish_open(user, version).await.unwrap(),
        Outcome::Invalid
    );
    assert_eq!(
        fixtures::count(&pool, "file_contents", "user_id = $1", id).await,
        0
    );

    // Replacing a larger staged file also removes its old tail, atomically.
    assert_eq!(put(Bytes::from_static(b"x")).await, Outcome::Done);
    assert_eq!(
        fixtures::count(&pool, "opening_files", "file_id = $1", file).await,
        1
    );
    assert_eq!(put(bytes.clone()).await, Outcome::Done);
    sqlx::query("UPDATE opening_files SET part = 4 WHERE file_id = $1 AND part = 2")
        .bind(file)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        store.finish_open(user, version).await.unwrap(),
        Outcome::Invalid
    );
    assert_eq!(put(bytes.clone()).await, Outcome::Done);
    assert_eq!(put(vec![1; bytes.len() + 1].into()).await, Outcome::Full);
    assert_eq!(
        store.finish_open(user, version).await.unwrap(),
        Outcome::Done
    );
    assert_eq!(
        fixtures::count(&pool, "opening_files", "user_id = $1", id).await,
        0
    );
    assert_eq!(
        FileRepository::content(&store, user, FileId::new(file))
            .await
            .unwrap(),
        Some(bytes)
    );
}
