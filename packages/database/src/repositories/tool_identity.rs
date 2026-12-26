//! Randomized ciphertext cannot enforce uniqueness. Serialize identity writes per owner
//! and compare only that owner's immutable keys before committing. Restore holds the same
//! lock and checks all three sets, including links that may be dropped by foreign keys.

use std::collections::HashSet;

use copilot_core::{DomainResult, Slug, UserId};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed};

pub(super) async fn lock(db: &mut PgConnection, user: UserId) -> DomainResult<()> {
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended('copilot.tool.identity.' || $1::text, 0))",
    )
    .bind(user.uuid().to_string())
    .execute(db)
    .await
    .map_err(failed("database.tools.identity.lock.failed"))?;
    Ok(())
}

pub(super) async fn slugs(
    store: &PgStore,
    db: &mut PgConnection,
    user: UserId,
) -> DomainResult<bool> {
    let rows: Vec<(Uuid, Vec<u8>)> =
        sqlx::query_as("SELECT id, slug FROM tool_servers WHERE user_id = $1")
            .bind(user.uuid())
            .fetch_all(db)
            .await
            .map_err(failed("database.tools.slugs.failed"))?;
    let mut seen = HashSet::new();
    for (id, sealed) in rows {
        let slug = store
            .content(user, "tool_servers", id)
            .open("slug", &sealed)?;
        if Slug::parse(&slug).is_err() || slug.trim() != slug || !seen.insert(slug) {
            return Ok(false);
        }
    }
    Ok(true)
}

#[derive(sqlx::FromRow)]
struct Address {
    id: Uuid,
    url: Vec<u8>,
    revision: Option<Vec<u8>>,
    kind: Option<String>,
    key: Option<Vec<u8>>,
}

pub(super) async fn repositories(
    store: &PgStore,
    db: &mut PgConnection,
    user: UserId,
) -> DomainResult<bool> {
    let rows: Vec<Address> = sqlx::query_as(
        "SELECT id, url, revision, kind, NULL::bytea AS key FROM plugin_sources WHERE user_id = $1 \
         UNION ALL SELECT id, url, revision, NULL, key FROM plugins WHERE user_id = $1",
    )
    .bind(user.uuid())
    .fetch_all(db)
    .await
    .map_err(failed("database.plugins.addresses.failed"))?;
    let mut seen = HashSet::new();
    for row in rows {
        let table = if row.kind.is_some() {
            "plugin_sources"
        } else {
            "plugins"
        };
        let fields = store.content(user, table, row.id);
        let url = fields.open("url", &row.url)?;
        let revision = row
            .revision
            .map(|value| fields.open("revision", &value))
            .transpose()?;
        let key = row
            .key
            .map(|value| fields.open("key", &value))
            .transpose()?;
        if !seen.insert((row.kind, url, revision, key)) {
            return Ok(false);
        }
    }
    Ok(true)
}
