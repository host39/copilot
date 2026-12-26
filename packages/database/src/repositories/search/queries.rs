//! Sealed title and message scans under one read-only snapshot. SQL narrows the owner and
//! scope and pages ciphertext by row count and bytes. Only IDs and ordering keys survive a page.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use chrono::{DateTime, Utc};
#[cfg(feature = "retrieval")]
use copilot_core::{ChatFilter, ChatPassage, ChatScope};
use copilot_core::{ChatId, DomainResult, MessageId, SearchHit, UserId};
#[cfg(feature = "retrieval")]
use copilot_records::values::text;
use futures_util::TryStreamExt;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::repositories::scan;
use crate::repositories::search::ChatQuery;
#[cfg(feature = "retrieval")]
use crate::repositories::search::RetrievalQuery;
use crate::repositories::store::{PgStore, failed};

const SNAPSHOT: &str = "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY";
const ERROR: &str = "database.messages.search.failed";

/// Title matches are already in the final order. Stop as soon as the result is full.
async fn titles(
    store: &PgStore,
    tx: &mut Transaction<'_, Postgres>,
    user: UserId,
    query: &ChatQuery,
    limit: u32,
) -> DomainResult<Vec<SearchHit>> {
    let mut hits = Vec::new();
    let mut before: Option<(DateTime<Utc>, Uuid)> = None;
    loop {
        let mut rows = sqlx::query_as::<_, (Uuid, DateTime<Utc>, Vec<u8>)>(
            "WITH page AS (SELECT id, updated_at, title FROM chats WHERE user_id = $1 AND NOT ended \
               AND ($2::timestamptz IS NULL OR (updated_at, id) < ($2, $3::uuid)) \
               ORDER BY updated_at DESC, id DESC LIMIT 256), \
             sized AS (SELECT *, row_number() OVER w AS pos, sum(octet_length(title)) OVER w AS bytes \
               FROM page WINDOW w AS (ORDER BY updated_at DESC, id DESC)) \
             SELECT id, updated_at, title FROM sized WHERE pos = 1 OR bytes <= 2097152 \
             ORDER BY updated_at DESC, id DESC"
        ).bind(user.uuid()).bind(before.map(|it| it.0)).bind(before.map(|it| it.1)).fetch(&mut **tx);
        let start = before;
        while let Some((id, at, sealed)) = rows.try_next().await.map_err(failed(ERROR))? {
            before = Some((at, id));
            let title = store.content(user, "chats", id).open("title", &sealed)?;
            if query.matches(&title) {
                hits.push(SearchHit {
                    chat_id: ChatId::new(id),
                    chat_title: title.clone(),
                    message_id: None,
                    snippet: title,
                });
                if hits.len() == limit as usize {
                    return Ok(hits);
                }
            }
        }
        if before == start {
            return Ok(hits);
        }
        tokio::task::yield_now().await;
    }
}

#[derive(Default)]
struct Scope {
    reader: Option<Uuid>,
    persona: Option<Uuid>,
    chats: Option<Vec<Uuid>>,
    chat: Option<Uuid>,
    after: Option<DateTime<Utc>>,
    before: Option<DateTime<Utc>>,
}

/// Route search includes every stored message. Retrieval excludes the reader, incomplete
/// messages and tool output. Use the same authorization predicates to fetch the winning rows.
macro_rules! eligible {
    () => {
        " FROM messages m JOIN chats c ON c.id = m.chat_id \
          WHERE m.user_id = $1 AND c.user_id = $1 \
          AND ($2::uuid IS NULL OR (c.id <> $2 AND m.role IN ('user', 'assistant') AND m.status = 'complete')) \
          AND ($3::uuid IS NULL OR c.persona_id = $3) \
          AND ($4::uuid[] IS NULL OR c.id = ANY($4)) \
          AND ($5::uuid IS NULL OR c.id = $5) \
          AND ($6::timestamptz IS NULL OR m.created_at >= $6) \
          AND ($7::timestamptz IS NULL OR m.created_at < $7) "
    };
}

#[derive(sqlx::FromRow)]
struct Winner {
    id: Uuid,
    chat_id: Uuid,
    title: Vec<u8>,
    #[cfg(feature = "retrieval")]
    role: String,
    #[cfg(feature = "retrieval")]
    created_at: DateTime<Utc>,
    text_content: Vec<u8>,
}

impl Scope {
    async fn winner(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        user: UserId,
        id: Uuid,
    ) -> DomainResult<Winner> {
        sqlx::query_as(concat!(
            "SELECT m.chat_id, c.title, m.id, m.role, m.created_at, m.text_content",
            eligible!(),
            "AND m.id = $8"
        ))
        .bind(user.uuid())
        .bind(self.reader)
        .bind(self.persona)
        .bind(&self.chats)
        .bind(self.chat)
        .bind(self.after)
        .bind(self.before)
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .map_err(failed(ERROR))
    }

    /// Keep a larger permitted row on its own. Dropping this future closes the row
    /// stream, releases the permit and rolls back the snapshot. Yield between pages.
    async fn best<K: Ord>(
        &self,
        store: &PgStore,
        tx: &mut Transaction<'_, Postgres>,
        user: UserId,
        limit: u32,
        rank: impl Fn(&str, i64, DateTime<Utc>, Uuid, Uuid) -> Option<K>,
    ) -> DomainResult<Vec<K>> {
        let mut best = BinaryHeap::new();
        let mut before: Option<i64> = None;
        loop {
            let mut rows = sqlx::query_as::<_, (i64, Uuid, Uuid, DateTime<Utc>, Vec<u8>)>(concat!(
                "WITH page AS (SELECT m.seq, m.id, m.chat_id, m.created_at, m.text_content",
                eligible!(), "AND ($8::bigint IS NULL OR m.seq < $8) ORDER BY m.seq DESC LIMIT 256), \
                 sized AS (SELECT *, row_number() OVER w AS pos, sum(octet_length(text_content)) OVER w AS bytes \
                   FROM page WINDOW w AS (ORDER BY seq DESC)) \
                 SELECT seq, id, chat_id, created_at, text_content FROM sized \
                 WHERE pos = 1 OR bytes <= 2097152 ORDER BY seq DESC"
            )).bind(user.uuid()).bind(self.reader).bind(self.persona).bind(&self.chats)
                .bind(self.chat).bind(self.after).bind(self.before).bind(before).fetch(&mut **tx);
            let start = before;
            while let Some((seq, id, chat, at, sealed)) =
                rows.try_next().await.map_err(failed(ERROR))?
            {
                before = Some(seq);
                let body = store
                    .content(user, "messages", id)
                    .open("text_content", &sealed)?;
                if !body.is_empty()
                    && let Some(key) = rank(&body, seq, at, chat, id)
                {
                    best.push(Reverse(key));
                    if best.len() > limit as usize {
                        best.pop();
                    }
                }
            }
            if before == start {
                break;
            }
            tokio::task::yield_now().await;
        }
        Ok(best
            .into_sorted_vec()
            .into_iter()
            .map(|Reverse(key)| key)
            .collect())
    }
}

impl Winner {
    fn open(&self, store: &PgStore, user: UserId) -> DomainResult<(String, String)> {
        let title = store
            .content(user, "chats", self.chat_id)
            .open("title", &self.title)?;
        let body = store
            .content(user, "messages", self.id)
            .open("text_content", &self.text_content)?;
        Ok((title, body))
    }
}

pub(crate) async fn chats(
    store: &PgStore,
    user: UserId,
    query: &str,
    limit: u32,
) -> DomainResult<Vec<SearchHit>> {
    if limit == 0 || !query.chars().any(char::is_alphanumeric) {
        return Ok(Vec::new());
    }
    let _permit = scan::acquire().await?;
    let mut tx = store
        .pool()
        .begin_with(SNAPSHOT)
        .await
        .map_err(failed(ERROR))?;
    let query = ChatQuery::new(query);
    let mut hits = titles(store, &mut tx, user, &query, limit).await?;
    let scope = Scope::default();
    if hits.len() < limit as usize {
        // Scores are nonnegative finite floats. Their unsigned bits preserve order. As
        // in the original two SQL limits, use message ID at the first cutoff and chat ID
        // before message ID when merging the shortened page with the title results.
        let mut best = scope
            .best(store, &mut tx, user, limit, |body, _, at, chat, id| {
                query
                    .rank(body)
                    .map(|score| (score.to_bits(), at, id, chat))
            })
            .await?;
        best.sort_unstable_by_key(|&(score, at, id, chat)| Reverse((score, at, chat, id)));
        for (_, _, id, _) in best.into_iter().take(limit as usize - hits.len()) {
            let row = scope.winner(&mut tx, user, id).await?;
            let (title, body) = row.open(store, user)?;
            hits.push(SearchHit {
                chat_id: ChatId::new(row.chat_id),
                chat_title: title,
                message_id: Some(MessageId::new(id)),
                snippet: query.snippet(&body),
            });
        }
    }
    tx.commit().await.map_err(failed(ERROR))?;
    Ok(hits)
}

#[cfg(feature = "retrieval")]
pub(crate) async fn passages(
    store: &PgStore,
    user: UserId,
    reader: ChatId,
    scope: &ChatScope,
    filter: &ChatFilter,
    limit: u32,
) -> DomainResult<Vec<ChatPassage>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let (persona, chats) = match scope {
        ChatScope::Account => (None, None),
        ChatScope::Persona(id) => (Some(id.uuid()), None),
        ChatScope::Chats(ids) => (None, Some(ids.iter().map(|id| id.uuid()).collect())),
    };
    let scope = Scope {
        reader: Some(reader.uuid()),
        persona,
        chats,
        chat: filter.chat.map(ChatId::uuid),
        after: filter.after,
        before: filter.before,
    };
    let _permit = scan::acquire().await?;
    let mut tx = store
        .pool()
        .begin_with(SNAPSHOT)
        .await
        .map_err(failed(ERROR))?;
    let query = filter.query.as_deref().map(RetrievalQuery::new);
    let best = scope
        .best(store, &mut tx, user, limit, |body, seq, _, _, id| {
            let score = match &query {
                Some(query) => query.rank(body)?,
                None => 0.0,
            };
            Some((score.to_bits(), seq, id))
        })
        .await?;
    let mut hits = Vec::new();
    for (_, _, id) in best {
        let row = scope.winner(&mut tx, user, id).await?;
        let (title, body) = row.open(store, user)?;
        hits.push(ChatPassage {
            chat_id: ChatId::new(row.chat_id),
            chat_title: title,
            message_id: MessageId::new(id),
            role: text(&row.role, "database.messages.role.invalid")?,
            at: row.created_at,
            text: body,
        });
    }
    tx.commit().await.map_err(failed(ERROR))?;
    Ok(hits)
}
