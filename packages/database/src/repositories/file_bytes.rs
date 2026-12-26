//! Normal and staged file bytes. A file's chunks share a transaction.
//! Read only the requested chunks and authenticate their original placement.

use std::ops::Range;

use bytes::Bytes;
use copilot_core::{DomainResult, UserId};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::repositories::content::unreadable;
use crate::repositories::store::{PgStore, failed};

// Persisted chunk size. An ordinary 512 KiB download needs one aligned chunk
// or two adjacent chunks. Even a full read loads less than 2 MiB of ciphertext
// at once, including the 1 KiB per chunk reserved by both SQL constraints.
const CHUNK: usize = 512 * 1024;
const PAGE: usize = 3;
const COLUMN: &str = "bytes_sealed";
const KEY: &str = "database.file-contents.failed";

#[derive(Clone, Copy)]
pub(super) enum Table {
    Stored,
    Opening,
}

impl Table {
    fn name(self) -> &'static str {
        match self {
            Self::Stored => "file_contents",
            Self::Opening => "opening_files",
        }
    }

    fn select(self) -> &'static str {
        match self {
            Self::Stored => {
                "SELECT part, id, bytes_sealed FROM file_contents \
                WHERE user_id = $1 AND file_id = $2 AND part >= $3 AND part < $4 ORDER BY part"
            }
            Self::Opening => {
                "SELECT part, id, bytes_sealed FROM opening_files \
                WHERE user_id = $1 AND file_id = $2 AND part >= $3 AND part < $4 ORDER BY part"
            }
        }
    }

    fn insert(self) -> &'static str {
        match self {
            Self::Stored => {
                "INSERT INTO file_contents (user_id, file_id, part, id, bytes_sealed) \
                VALUES ($1, $2, $3, $4, $5)"
            }
            Self::Opening => {
                "INSERT INTO opening_files (user_id, file_id, part, id, bytes_sealed, logical_bytes) \
                VALUES ($1, $2, $3, $4, $5, $6)"
            }
        }
    }
}

struct File<'a> {
    store: &'a PgStore,
    owner: UserId,
    table: Table,
    id: Uuid,
    size: usize,
}

impl File<'_> {
    // One authenticated empty block distinguishes an empty file from missing data.
    fn parts(&self) -> usize {
        self.size.div_ceil(CHUNK).max(1)
    }

    fn header(&self, part: usize) -> [u8; 28] {
        let mut bytes = [0; 28];
        bytes[..16].copy_from_slice(self.id.as_bytes());
        bytes[16..20].copy_from_slice(&(part as u32).to_be_bytes());
        bytes[20..].copy_from_slice(&(self.size as u64).to_be_bytes());
        bytes
    }

    async fn insert(&self, conn: &mut PgConnection, part: usize, bytes: &[u8]) -> DomainResult<()> {
        let id = Uuid::now_v7();
        let header = self.header(part);
        let mut block = Vec::with_capacity(header.len() + bytes.len());
        block.extend(header);
        block.extend_from_slice(bytes);
        let field = self.store.content(self.owner, self.table.name(), id);
        let sealed = field.seal_bytes(COLUMN, &block)?;
        let mut query = sqlx::query(self.table.insert())
            .bind(self.owner.uuid())
            .bind(self.id)
            .bind(part as i32)
            .bind(id)
            .bind(sealed);
        if matches!(self.table, Table::Opening) {
            query = query.bind(bytes.len() as i32);
        }
        query.execute(conn).await.map_err(failed(KEY))?;
        Ok(())
    }

    async fn page(
        &self,
        conn: &mut PgConnection,
        start: usize,
        stop: usize,
    ) -> DomainResult<Vec<Block>> {
        let end = (start + PAGE).min(stop);
        let rows: Vec<Block> = sqlx::query_as(self.table.select())
            .bind(self.owner.uuid())
            .bind(self.id)
            .bind(start as i32)
            .bind(end as i32)
            .fetch_all(conn)
            .await
            .map_err(failed(KEY))?;
        if rows.len() != end - start {
            return Err(unreadable());
        }
        Ok(rows)
    }

    fn open(&self, block: Block) -> DomainResult<Bytes> {
        let field = self.store.content(self.owner, self.table.name(), block.id);
        let plain = field.open_bytes(COLUMN, &block.bytes_sealed)?;
        let part = block.part as usize;
        let header = self.header(part);
        let expected = (self.size - part * CHUNK).min(CHUNK);
        if plain.len() != header.len() + expected || !plain.starts_with(&header) {
            return Err(unreadable());
        }
        Ok(Bytes::from(plain).slice(header.len()..))
    }

    /// Forks and restores write provisional rows in the caller's transaction.
    /// Any failed check rolls back every chunk, including earlier files.
    async fn transfer(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        digest: Option<&[u8]>,
    ) -> DomainResult<bool> {
        let destination = File {
            id,
            table: Table::Stored,
            ..*self
        };
        let mut hash = digest.map(|_| Sha256::new());
        for start in (0..self.parts()).step_by(PAGE) {
            for block in self.page(conn, start, self.parts()).await? {
                let part = block.part as usize;
                let bytes = self.open(block)?;
                if let Some(hash) = &mut hash {
                    hash.update(&bytes);
                }
                destination.insert(conn, part, &bytes).await?;
            }
        }
        Ok(match (hash, digest) {
            (Some(hash), Some(expected)) => hash.finalize().as_slice() == expected,
            _ => true,
        })
    }
}

#[derive(sqlx::FromRow)]
struct Block {
    part: i32,
    id: Uuid,
    bytes_sealed: Vec<u8>,
}

pub(super) async fn write(
    store: &PgStore,
    conn: &mut PgConnection,
    owner: UserId,
    table: Table,
    id: Uuid,
    bytes: &[u8],
) -> DomainResult<()> {
    let file = File {
        store,
        owner,
        table,
        id,
        size: bytes.len(),
    };
    for part in 0..file.parts() {
        let start = part * CHUNK;
        file.insert(conn, part, &bytes[start..(start + CHUNK).min(file.size)])
            .await?;
    }
    Ok(())
}

pub(super) async fn read(
    store: &PgStore,
    owner: UserId,
    id: Uuid,
    range: Range<u64>,
) -> DomainResult<Option<Bytes>> {
    let mut tx = store
        .pool()
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await
        .map_err(failed(KEY))?;
    let size: Option<i64> =
        sqlx::query_scalar("SELECT size_bytes FROM files WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(owner.uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(failed(KEY))?;
    let Some(size) = size else {
        return Ok(None);
    };
    let size = usize::try_from(size).map_err(|_| unreadable())?;
    let file = File {
        store,
        owner,
        table: Table::Stored,
        id,
        size,
    };
    let from = range.start.min(size as u64) as usize;
    let to = range.end.min(size as u64) as usize;
    let mut result = Vec::new();
    if from < to || size == 0 {
        let stop = to.div_ceil(CHUNK).max(1);
        for start in (from / CHUNK..stop).step_by(PAGE) {
            for block in file.page(&mut tx, start, stop).await? {
                let offset = block.part as usize * CHUNK;
                let bytes = file.open(block)?;
                result.extend_from_slice(
                    &bytes[from.saturating_sub(offset)..(to - offset).min(bytes.len())],
                );
            }
        }
    }
    tx.commit().await.map_err(failed(KEY))?;
    Ok(Some(Bytes::from(result)))
}

pub(super) async fn copy(
    store: &PgStore,
    conn: &mut PgConnection,
    owner: UserId,
    source: Uuid,
    target: Uuid,
) -> DomainResult<()> {
    let size: Option<i64> = sqlx::query_scalar(
        "SELECT f.size_bytes FROM files f JOIN files t ON t.id = $3 AND t.user_id = f.user_id \
         WHERE f.user_id = $1 AND f.id = $2 FOR SHARE OF f",
    )
    .bind(owner.uuid())
    .bind(source)
    .bind(target)
    .fetch_optional(&mut *conn)
    .await
    .map_err(failed(KEY))?;
    if let Some(size) = size {
        let file = File {
            store,
            owner,
            table: Table::Stored,
            id: source,
            size: usize::try_from(size).map_err(|_| unreadable())?,
        };
        file.transfer(conn, target, None).await?;
    }
    Ok(())
}

/// Staging is locked for the whole restore. Check length and completeness
/// before opening each file, then verify the exact digest before commit.
pub(super) async fn restore(
    store: &PgStore,
    conn: &mut PgConnection,
    owner: UserId,
) -> DomainResult<bool> {
    let mut after = None;
    loop {
        let rows: Vec<(Uuid, i64, Vec<u8>)> = sqlx::query_as(
            "SELECT id, size_bytes, sha256 FROM files f WHERE user_id = $1 \
             AND ($2::uuid IS NULL OR id > $2) ORDER BY id LIMIT 64",
        )
        .bind(owner.uuid())
        .bind(after)
        .fetch_all(&mut *conn)
        .await
        .map_err(failed(KEY))?;
        if rows.is_empty() {
            return Ok(true);
        }
        for (id, size, digest) in rows {
            let (total, count, last): (i64, i64, Option<i32>) = sqlx::query_as(
                "SELECT COALESCE(sum(logical_bytes), 0), count(*), max(part) \
                 FROM opening_files WHERE user_id = $1 AND file_id = $2",
            )
            .bind(owner.uuid())
            .bind(id)
            .fetch_one(&mut *conn)
            .await
            .map_err(failed(KEY))?;
            // Parts are unique and non-negative, so count and maximum prove continuity.
            let file = File {
                store,
                owner,
                table: Table::Opening,
                id,
                size: usize::try_from(size).map_err(|_| unreadable())?,
            };
            if total != size
                || count != file.parts() as i64
                || last.map(i64::from) != Some(count - 1)
                || !file.transfer(conn, id, Some(&digest)).await?
            {
                return Ok(false);
            }
            after = Some(id);
        }
    }
}
