//! `SealedRepository` on Postgres: sealed records and files (`sealed_*`), and the way between
//! them and the plaintext tables ([`plain`]).

mod content;
mod plain;

use std::collections::HashMap;

use async_trait::async_trait;
use bytes::Bytes;
use copilot_core::{
    DomainResult, EncryptionService, Outcome, Phase, PlainRecord, RecordKind, RecordPage as Page,
    SealedChange, SealedFile, SealedQuota, SealedRecord, SealedRepository, SealedState, UserId,
};
use copilot_records::values::text;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed};
use crate::repositories::tool_identity;

const WRITE: &str = "database.encryption.write.failed";
const PHASE: &str = "database.encryption.phase.failed";
const PLAIN: &str = "database.encryption.plain.failed";

/// True for a row `$alias` of a user whose plaintext may change. While a device seals it, the
/// background work leaves it alone.
macro_rules! changeable {
    ($alias:literal) => {
        concat!(
            "NOT EXISTS (SELECT FROM sealed_accounts sealing WHERE sealing.user_id = ",
            $alias,
            ".user_id AND sealing.phase = 'sealing')"
        )
    };
}
pub(crate) use changeable;

const DELETE_SEALED: [&str; 2] = [
    "DELETE FROM sealed_records WHERE user_id = $1",
    "DELETE FROM sealed_files WHERE user_id = $1",
];
const DELETE_OPENING: [&str; 2] = [
    "DELETE FROM opening_records WHERE user_id = $1",
    "DELETE FROM opening_files WHERE user_id = $1",
];
/// What else there is goes with these. Grants stay: they are the administrators'.
const DELETE_PLAINTEXT: [&str; 10] = [
    "DELETE FROM chats WHERE user_id = $1",
    "DELETE FROM personas WHERE user_id = $1",
    "DELETE FROM schedules WHERE user_id = $1",
    "DELETE FROM memories WHERE user_id = $1",
    "DELETE FROM plugins WHERE user_id = $1",
    "DELETE FROM plugin_sources WHERE user_id = $1",
    "DELETE FROM tool_server_credentials WHERE user_id = $1",
    "DELETE FROM tool_servers WHERE user_id = $1 AND NOT shared",
    "DELETE FROM user_settings WHERE user_id = $1",
    "DELETE FROM retention WHERE user_id = $1",
];

#[derive(sqlx::FromRow)]
struct RecordRow {
    version: i64,
    kind: i16,
    id: Uuid,
    kid: String,
    sealed: Vec<u8>,
}

async fn run(
    connection: &mut PgConnection,
    user: UserId,
    statements: &[&'static str],
) -> DomainResult<()> {
    for sql in statements {
        sqlx::query(*sql)
            .bind(user.uuid())
            .execute(&mut *connection)
            .await
            .map_err(failed(PHASE))?;
    }
    Ok(())
}

impl PgStore {
    /// Moves the account on when it is in the phase `from`, together with `statements`.
    async fn move_on(
        &self,
        user: UserId,
        from: Phase,
        to: Phase,
        statements: &[&'static str],
    ) -> DomainResult<bool> {
        let mut transaction = self.pool().begin().await.map_err(failed(PHASE))?;
        let moved =
            sqlx::query("UPDATE sealed_accounts SET phase = $3 WHERE user_id = $1 AND phase = $2")
                .bind(user.uuid())
                .bind(from.as_str())
                .bind(to.as_str())
                .execute(&mut *transaction)
                .await
                .map_err(failed(PHASE))?;
        if moved.rows_affected() == 0 {
            return Ok(false);
        }
        run(&mut transaction, user, statements).await?;
        transaction.commit().await.map_err(failed(PHASE))?;
        Ok(true)
    }
}

/// Locks the account until the transaction ends, so one write at a time checks the quota.
async fn lock(
    connection: &mut PgConnection,
    user: UserId,
    phases: &[Phase],
) -> DomainResult<Option<i64>> {
    let phases: Vec<&str> = phases.iter().map(|phase| phase.as_str()).collect();
    sqlx::query_scalar(
        "SELECT version FROM sealed_accounts WHERE user_id = $1 AND phase = ANY($2) FOR UPDATE",
    )
    .bind(user.uuid())
    .bind(phases)
    .fetch_optional(connection)
    .await
    .map_err(failed(PHASE))
}

/// Count payloads, key ids and a fixed charge for each row, even an empty one.
/// Both writers hold the sealed account lock. A file being replaced is excluded.
async fn usage(
    connection: &mut PgConnection,
    user: UserId,
    file: Option<Uuid>,
) -> DomainResult<u64> {
    let used: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(bytes), 0)::bigint FROM ( \
           SELECT octet_length(sealed) + octet_length(kid) + $3 AS bytes \
           FROM sealed_records WHERE user_id = $1 UNION ALL \
           SELECT octet_length(sealed) + octet_length(kid) + $3 \
           FROM sealed_files WHERE user_id = $1 AND id IS DISTINCT FROM $2 \
         ) stored",
    )
    .bind(user.uuid())
    .bind(file)
    .bind(SealedQuota::ROW_BYTES)
    .fetch_one(connection)
    .await
    .map_err(failed(WRITE))?;
    Ok(used.unsigned_abs())
}

#[async_trait]
impl SealedRepository for PgStore {
    async fn state(&self, user: UserId) -> DomainResult<Option<SealedState>> {
        let row: Option<(String, i64)> =
            sqlx::query_as("SELECT phase, version FROM sealed_accounts WHERE user_id = $1")
                .bind(user.uuid())
                .fetch_optional(self.pool())
                .await
                .map_err(failed("database.encryption.state.failed"))?;
        row.map(|(phase, version)| {
            let phase = text(&phase, "database.encryption.phase.invalid")?;
            Ok(SealedState { phase, version })
        })
        .transpose()
    }

    async fn records(
        &self,
        user: UserId,
        version: i64,
        page: Page,
    ) -> DomainResult<Vec<SealedRecord>> {
        let rows: Vec<RecordRow> = sqlx::query_as(
            "SELECT version, kind, id, kid, sealed FROM ( \
               SELECT *, sum(octet_length(sealed)) OVER (ORDER BY version) AS bytes, \
                 row_number() OVER (ORDER BY version) AS place FROM ( \
                 SELECT * FROM sealed_records WHERE user_id = $1 AND version > $2 \
                 ORDER BY version LIMIT $3 \
               ) next \
             ) page WHERE place = 1 OR bytes <= $4 ORDER BY version",
        )
        .bind(user.uuid())
        .bind(version)
        .bind(i64::from(page.records))
        .bind(page.bytes.cast_signed())
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.encryption.records.failed"))?;
        Ok(rows
            .into_iter()
            .map(|row| SealedRecord {
                version: row.version,
                kind: row.kind,
                id: row.id,
                kid: row.kid,
                sealed: row.sealed,
            })
            .collect())
    }

    async fn write(
        &self,
        user: UserId,
        changes: &[SealedChange],
        quota: SealedQuota,
    ) -> DomainResult<Option<Vec<Option<i64>>>> {
        let mut transaction = self.pool().begin().await.map_err(failed(WRITE))?;
        // The row is locked until the end, so versions appear in the order in which they are taken
        // and nobody reads past one that is still to come.
        let last: Option<i64> = sqlx::query_scalar(
            "UPDATE sealed_accounts SET version = version + $2 \
             WHERE user_id = $1 AND phase IN ('sealing', 'sealed') RETURNING version",
        )
        .bind(user.uuid())
        .bind(changes.len() as i64)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(failed(WRITE))?;
        let Some(last) = last else {
            return Ok(None);
        };
        let kinds: Vec<i16> = changes.iter().map(|change| change.kind).collect();
        let ids: Vec<Uuid> = changes.iter().map(|change| change.id).collect();
        let known: Vec<(i16, Uuid, i64, i32)> = sqlx::query_as(
            "SELECT kind, id, version, octet_length(sealed) + octet_length(kid) + $4 \
             FROM sealed_records \
             JOIN unnest($2::smallint[], $3::uuid[]) AS wanted (kind, id) USING (kind, id) \
             WHERE user_id = $1",
        )
        .bind(user.uuid())
        .bind(&kinds)
        .bind(&ids)
        .bind(SealedQuota::ROW_BYTES)
        .fetch_all(&mut *transaction)
        .await
        .map_err(failed(WRITE))?;
        let known: HashMap<_, _> = known
            .into_iter()
            .map(|(kind, id, version, size)| ((kind, id), (version, size)))
            .collect();

        let mut version = last - changes.len() as i64;
        let mut versions = Vec::with_capacity(changes.len());
        let mut accepted = Vec::with_capacity(changes.len());
        let mut replaced = 0;
        let mut incoming = 0;
        let mut adds = false;
        for change in changes {
            let stored = known.get(&(change.kind, change.id));
            if stored.is_none_or(|(base, _)| *base == change.base) {
                adds |= stored.is_none();
                replaced += stored.map_or(0, |(_, size)| u64::from(size.unsigned_abs()));
                incoming +=
                    (change.sealed.len() + change.kid.len()) as u64 + SealedQuota::ROW_BYTES as u64;
                version += 1;
                versions.push(Some(version));
                accepted.push((version, change));
            } else {
                versions.push(None);
            }
        }
        if incoming > replaced {
            let used = usage(&mut transaction, user, None).await?;
            if used + (incoming - replaced) > quota.record_limit(adds) {
                return Err(quota.full());
            }
        }
        let (mut taken, mut ids, mut kinds, mut kids, mut sealed) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (version, change) in accepted {
            taken.push(version);
            ids.push(change.id);
            kinds.push(change.kind);
            kids.push(change.kid.as_str());
            sealed.push(change.sealed.as_slice());
        }
        sqlx::query(
            "INSERT INTO sealed_records (updated_at, version, user_id, id, kind, kid, sealed) \
             SELECT $7, version, $1, id, kind, kid, sealed \
             FROM unnest($2::bigint[], $3::uuid[], $4::smallint[], $5::text[], $6::bytea[]) \
               AS new (version, id, kind, kid, sealed) \
             ON CONFLICT (user_id, kind, id) DO UPDATE SET updated_at = excluded.updated_at, \
               version = excluded.version, kid = excluded.kid, sealed = excluded.sealed",
        )
        .bind(user.uuid())
        .bind(taken)
        .bind(ids)
        .bind(kinds)
        .bind(kids)
        .bind(sealed)
        .bind(self.now())
        .execute(&mut *transaction)
        .await
        .map_err(failed(WRITE))?;
        transaction.commit().await.map_err(failed(WRITE))?;
        Ok(Some(versions))
    }

    async fn file(&self, user: UserId, id: Uuid) -> DomainResult<Option<(String, u64)>> {
        let row: Option<(String, i64)> = sqlx::query_as(
            "SELECT kid, octet_length(sealed)::bigint FROM sealed_files \
             WHERE user_id = $1 AND id = $2",
        )
        .bind(user.uuid())
        .bind(id)
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.encryption.file.failed"))?;
        Ok(row.map(|(kid, size)| (kid, size.unsigned_abs())))
    }

    async fn piece(&self, user: UserId, id: Uuid, offset: u64, length: u64) -> DomainResult<Bytes> {
        let place = |value: u64| i32::try_from(value).unwrap_or(i32::MAX);
        let piece: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT substring(sealed FROM $3 FOR $4) FROM sealed_files \
             WHERE user_id = $1 AND id = $2",
        )
        .bind(user.uuid())
        .bind(id)
        .bind(place(offset.saturating_add(1)))
        .bind(place(length))
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.encryption.file.failed"))?;
        Ok(piece.unwrap_or_default().into())
    }

    async fn put_file(
        &self,
        user: UserId,
        id: Uuid,
        file: &SealedFile,
        quota: u64,
    ) -> DomainResult<Outcome> {
        let mut transaction = self.pool().begin().await.map_err(failed(WRITE))?;
        let phases = [Phase::Sealing, Phase::Sealed];
        if lock(&mut transaction, user, &phases).await?.is_none() {
            return Ok(Outcome::Changed);
        }
        let used = usage(&mut transaction, user, Some(id)).await?;
        if used + (file.sealed.len() + file.kid.len()) as u64 + SealedQuota::ROW_BYTES as u64
            > quota
        {
            return Ok(Outcome::Full);
        }
        sqlx::query(
            "INSERT INTO sealed_files (updated_at, user_id, id, kid, sealed) \
             VALUES ($1, $2, $3, $4, $5) \
             ON CONFLICT (user_id, id) DO UPDATE SET updated_at = excluded.updated_at, \
               kid = excluded.kid, sealed = excluded.sealed",
        )
        .bind(self.now())
        .bind(user.uuid())
        .bind(id)
        .bind(&file.kid)
        .bind(file.sealed.as_ref())
        .execute(&mut *transaction)
        .await
        .map_err(failed(WRITE))?;
        transaction.commit().await.map_err(failed(WRITE))?;
        Ok(Outcome::Done)
    }

    async fn delete_file(&self, user: UserId, id: Uuid) -> DomainResult<bool> {
        let mut transaction = self.pool().begin().await.map_err(failed(WRITE))?;
        let phases = [Phase::Sealing, Phase::Sealed];
        if lock(&mut transaction, user, &phases).await?.is_none() {
            return Ok(false);
        }
        sqlx::query("DELETE FROM sealed_files WHERE user_id = $1 AND id = $2")
            .bind(user.uuid())
            .bind(id)
            .execute(&mut *transaction)
            .await
            .map_err(failed(WRITE))?;
        transaction.commit().await.map_err(failed(WRITE))?;
        Ok(true)
    }

    async fn shares(&self, user: UserId) -> DomainResult<bool> {
        sqlx::query_scalar("SELECT EXISTS (SELECT FROM tool_servers WHERE user_id = $1 AND shared)")
            .bind(user.uuid())
            .fetch_one(self.pool())
            .await
            .map_err(failed(PLAIN))
    }

    async fn seal(&self, user: UserId) -> DomainResult<bool> {
        let mut transaction = self.pool().begin().await.map_err(failed(PHASE))?;
        // A sign-in to a tool server under way would add to what is being sealed.
        let flows = ["DELETE FROM oauth_flows WHERE user_id = $1"];
        run(&mut transaction, user, &flows).await?;
        let started = sqlx::query(
            "INSERT INTO sealed_accounts (version, user_id, phase) VALUES (0, $1, 'sealing') \
             ON CONFLICT (user_id) DO UPDATE SET phase = 'sealing' \
             WHERE sealed_accounts.phase IN ('sealing', 'opened')",
        )
        .bind(user.uuid())
        .execute(&mut *transaction)
        .await
        .map_err(failed(PHASE))?;
        if started.rows_affected() == 0 {
            return Ok(false);
        }
        run(&mut transaction, user, &DELETE_SEALED).await?;
        transaction.commit().await.map_err(failed(PHASE))?;
        Ok(true)
    }

    async fn plain(
        &self,
        user: UserId,
        kind: RecordKind,
        after: Option<Uuid>,
        page: Page,
    ) -> DomainResult<Vec<PlainRecord>> {
        let rows: Vec<(Uuid, serde_json::Value)> =
            sqlx::query_as(sqlx::AssertSqlSafe(plain::export(kind)))
                .bind(user.uuid())
                .bind(after)
                .bind(i64::from(page.records))
                .bind(page.bytes.cast_signed())
                .fetch_all(self.pool())
                .await
                .map_err(failed(PLAIN))?;
        let mut records = Vec::with_capacity(rows.len());
        let mut bytes = 0;
        for (id, rows) in rows {
            let mut record = PlainRecord { kind, id, rows };
            // SQL bounds the stored page. Escaping opened text can increase its JSON size.
            if content::open(self, user, &mut record)? {
                bytes += record.rows.to_string().len() as u64;
                if !records.is_empty() && bytes > page.bytes {
                    break;
                }
            }
            records.push(record);
        }
        Ok(records)
    }

    async fn unsealed(&self, user: UserId) -> DomainResult<u64> {
        let mut missing = 0;
        let records = RecordKind::PLAIN.map(|kind| (kind.number(), plain::unsealed(kind)));
        let files = "SELECT count(*) FROM files plain WHERE user_id = $1 AND $2 = 0 \
             AND NOT EXISTS (SELECT FROM sealed_files sealed \
             WHERE sealed.user_id = $1 AND sealed.id = plain.id)";
        for (kind, sql) in records.into_iter().chain([(0, files.to_owned())]) {
            let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .bind(user.uuid())
                .bind(kind)
                .fetch_one(self.pool())
                .await
                .map_err(failed(PLAIN))?;
            missing += count.unsigned_abs();
        }
        Ok(missing)
    }

    async fn finish_seal(&self, user: UserId) -> DomainResult<bool> {
        self.move_on(user, Phase::Sealing, Phase::Sealed, &DELETE_PLAINTEXT)
            .await
    }

    async fn cancel_seal(&self, user: UserId) -> DomainResult<bool> {
        self.move_on(user, Phase::Sealing, Phase::Opened, &DELETE_SEALED)
            .await
    }

    async fn open(&self, user: UserId, version: i64) -> DomainResult<bool> {
        let mut transaction = self.pool().begin().await.map_err(failed(PHASE))?;
        let opened = sqlx::query(
            "UPDATE sealed_accounts SET phase = 'opening' \
             WHERE user_id = $1 AND version = $2 AND phase IN ('sealed', 'opening')",
        )
        .bind(user.uuid())
        .bind(version)
        .execute(&mut *transaction)
        .await
        .map_err(failed(PHASE))?;
        if opened.rows_affected() == 0 {
            return Ok(false);
        }
        run(&mut transaction, user, &DELETE_OPENING).await?;
        transaction.commit().await.map_err(failed(PHASE))?;
        Ok(true)
    }

    async fn stage(
        &self,
        user: UserId,
        records: &[PlainRecord],
        quota: SealedQuota,
    ) -> DomainResult<bool> {
        let mut transaction = self.pool().begin().await.map_err(failed(WRITE))?;
        let phases = [Phase::Opening];
        if lock(&mut transaction, user, &phases).await?.is_none() {
            return Ok(false);
        }
        let ids: Vec<Uuid> = records.iter().map(|record| record.id).collect();
        let kinds: Vec<i16> = records.iter().map(|record| record.kind.number()).collect();
        let (staged, bytes): (Vec<_>, Vec<_>) = records
            .iter()
            .map(|record| content::stage(self, user, record))
            .collect::<DomainResult<_>>()?;
        let rows: Vec<&serde_json::Value> = staged.iter().map(AsRef::as_ref).collect();
        sqlx::query(
            "INSERT INTO opening_records (user_id, id, kind, rows, logical_bytes) \
             SELECT $1, id, kind, rows, logical_bytes FROM \
               unnest($2::uuid[], $3::smallint[], $4::jsonb[], $5::integer[]) \
               AS new (id, kind, rows, logical_bytes) \
             ON CONFLICT (user_id, kind, id) DO UPDATE \
             SET rows = excluded.rows, logical_bytes = excluded.logical_bytes",
        )
        .bind(user.uuid())
        .bind(ids)
        .bind(kinds)
        .bind(rows)
        .bind(bytes)
        .execute(&mut *transaction)
        .await
        .map_err(failed(WRITE))?;
        let staged: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(COALESCE(logical_bytes, pg_column_size(rows)) + $2), 0)::bigint \
             FROM opening_records WHERE user_id = $1",
        )
        .bind(user.uuid())
        .bind(SealedQuota::ROW_BYTES)
        .fetch_one(&mut *transaction)
        .await
        .map_err(failed(WRITE))?;
        if staged.unsigned_abs() > quota.staging_bytes(0) {
            let used = usage(&mut transaction, user, None).await?;
            if staged.unsigned_abs() > quota.staging_bytes(used) {
                return Err(quota.full());
            }
        }
        transaction.commit().await.map_err(failed(WRITE))?;
        Ok(true)
    }

    async fn stage_file(
        &self,
        user: UserId,
        id: Uuid,
        bytes: Bytes,
        quota: u64,
    ) -> DomainResult<Outcome> {
        let mut transaction = self.pool().begin().await.map_err(failed(WRITE))?;
        let phases = [Phase::Opening];
        if lock(&mut transaction, user, &phases).await?.is_none() {
            return Ok(Outcome::Changed);
        }
        let used: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(octet_length(bytes)), 0)::bigint FROM opening_files \
             WHERE user_id = $1 AND id <> $2",
        )
        .bind(user.uuid())
        .bind(id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(failed(WRITE))?;
        if used.unsigned_abs() + bytes.len() as u64 > quota {
            return Ok(Outcome::Full);
        }
        sqlx::query(
            "INSERT INTO opening_files (user_id, id, bytes) VALUES ($1, $2, $3) \
             ON CONFLICT (user_id, id) DO UPDATE SET bytes = excluded.bytes",
        )
        .bind(user.uuid())
        .bind(id)
        .bind(bytes.as_ref())
        .execute(&mut *transaction)
        .await
        .map_err(failed(WRITE))?;
        transaction.commit().await.map_err(failed(WRITE))?;
        Ok(Outcome::Done)
    }

    async fn finish_open(&self, user: UserId, version: i64) -> DomainResult<Outcome> {
        let mut transaction = self.pool().begin().await.map_err(failed(PHASE))?;
        let phases = [Phase::Opening];
        if lock(&mut transaction, user, &phases).await? != Some(version) {
            return Ok(Outcome::Changed);
        }
        let (personas, enabled): (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM personas WHERE user_id = $1) \
                  + (SELECT count(*) FROM opening_records WHERE user_id = $1 AND kind = $2), \
                    (SELECT count(*) FROM schedules WHERE user_id = $1 AND enabled)",
        )
        .bind(user.uuid())
        .bind(RecordKind::Persona.number())
        .fetch_one(&mut *transaction)
        .await
        .map_err(failed(PHASE))?;
        let slots =
            EncryptionService::restore_slots(personas.unsigned_abs(), enabled.unsigned_abs())?;
        tool_identity::lock(&mut transaction, user).await?;
        match plain::import(&mut transaction, user, slots).await {
            Ok(true) => {}
            Ok(false) => return Ok(Outcome::Invalid),
            Err(error) => {
                let Some(code) = refusal(&error) else {
                    return Err(failed(PHASE)(error));
                };
                // Not the message, which can repeat a value.
                tracing::warn!(code, "database.encryption.open.refused");
                return Ok(Outcome::Invalid);
            }
        }
        if !tool_identity::slugs(self, &mut transaction, user).await?
            || !tool_identity::repositories(self, &mut transaction, user).await?
        {
            return Ok(Outcome::Invalid);
        }
        run(&mut transaction, user, &DELETE_OPENING).await?;
        run(&mut transaction, user, &DELETE_SEALED).await?;
        sqlx::query("UPDATE sealed_accounts SET phase = 'opened' WHERE user_id = $1")
            .bind(user.uuid())
            .execute(&mut *transaction)
            .await
            .map_err(failed(PHASE))?;
        transaction.commit().await.map_err(failed(PHASE))?;
        Ok(Outcome::Done)
    }

    async fn cancel_open(&self, user: UserId) -> DomainResult<bool> {
        self.move_on(user, Phase::Opening, Phase::Sealed, &DELETE_OPENING)
            .await
    }

    async fn forget(&self, user: UserId) -> DomainResult<()> {
        run(
            &mut *self.pool().acquire().await.map_err(failed(PHASE))?,
            user,
            &["DELETE FROM sealed_accounts WHERE user_id = $1"],
        )
        .await
    }
}

/// The SQLSTATE with which Postgres refused the values (classes 22 and 23). `None` when it failed.
fn refusal(error: &sqlx::Error) -> Option<String> {
    let code = error.as_database_error()?.code()?;
    (code.starts_with("22") || code.starts_with("23")).then(|| code.into_owned())
}
