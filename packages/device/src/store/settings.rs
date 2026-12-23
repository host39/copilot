//! The person's settings.

use async_trait::async_trait;
use copilot_core::{DomainResult, SettingsRepository, UserId, UserSettings};
use copilot_records::rows::SettingsRow;

use crate::store::Store;
use crate::store::db::fields;

#[async_trait]
impl SettingsRepository for Store {
    async fn get(&self, _user: UserId) -> DomainResult<Option<UserSettings>> {
        let row: Option<SettingsRow> = self
            .read("device.settings.get.failed", |db| {
                db.one("SELECT * FROM user_settings", [])
            })
            .await?;
        Ok(row.map(UserSettings::from))
    }

    async fn save(&self, settings: &UserSettings) -> DomainResult<()> {
        let row = SettingsRow::from(settings);
        self.write("device.settings.save.failed", move |db| {
            let columns = [
                "updated_at",
                "summarize_chats",
                "memories",
                "propose_memories",
                "search",
                "documents",
                "specialists",
                "plugins",
                "statistics",
                "instructions",
            ];
            db.upsert("user_settings", "user_id", &fields(row)?, &columns)
        })
        .await
    }
}
