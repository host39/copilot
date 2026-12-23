//! What a user wants removed, and what the rules see of each chat.

use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, CoveredMessages, MessageId, Removed, Retention, RetentionRules, StoredChat, UserId,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::values::{int, uint};

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct RetentionRow {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub starts_at: Option<DateTime<Utc>>,
    pub ran_at: Option<DateTime<Utc>>,
    pub chat_days: Option<i32>,
    pub message_days: Option<i32>,
    pub limit_mb: Option<i32>,
    pub removed_chats: i32,
    pub removed_messages: i32,
    pub user_id: Uuid,
}

impl From<RetentionRow> for Retention {
    fn from(row: RetentionRow) -> Self {
        Self {
            user_id: UserId::new(row.user_id),
            rules: RetentionRules {
                chat_days: uint(row.chat_days),
                message_days: uint(row.message_days),
                limit_mb: uint(row.limit_mb),
            },
            starts_at: row.starts_at,
            ran_at: row.ran_at,
            removed: Removed {
                chats: count(row.removed_chats),
                messages: count(row.removed_messages),
            },
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

impl From<&Retention> for RetentionRow {
    fn from(retention: &Retention) -> Self {
        let Retention { rules, removed, .. } = retention;
        Self {
            created_at: retention.created_at,
            updated_at: retention.updated_at,
            starts_at: retention.starts_at,
            ran_at: retention.ran_at,
            chat_days: int(rules.chat_days),
            message_days: int(rules.message_days),
            limit_mb: int(rules.limit_mb),
            removed_chats: int(Some(removed.chats)).unwrap_or_default(),
            removed_messages: int(Some(removed.messages)).unwrap_or_default(),
            user_id: retention.user_id.uuid(),
        }
    }
}

#[derive(Deserialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct StoredChatRow {
    pub id: Uuid,
    pub caller_chat_id: Option<Uuid>,
    pub used_at: DateTime<Utc>,
    pub pinned: bool,
    pub is_open: bool,
    pub bytes: i64,
}

impl From<StoredChatRow> for StoredChat {
    fn from(row: StoredChatRow) -> Self {
        Self {
            id: ChatId::new(row.id),
            caller: row.caller_chat_id.map(ChatId::new),
            used_at: row.used_at,
            pinned: row.pinned,
            is_open: row.is_open,
            bytes: u64::try_from(row.bytes).unwrap_or_default(),
        }
    }
}

#[derive(Deserialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct CoveredRow {
    pub chat_id: Uuid,
    pub first_kept: Uuid,
    pub covered: i64,
}

impl From<CoveredRow> for CoveredMessages {
    fn from(row: CoveredRow) -> Self {
        Self {
            chat_id: ChatId::new(row.chat_id),
            first_kept: MessageId::new(row.first_kept),
            count: u32::try_from(row.covered).unwrap_or(u32::MAX),
        }
    }
}

fn count(stored: i32) -> u32 {
    uint(Some(stored)).unwrap_or_default()
}
