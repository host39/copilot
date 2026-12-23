//! Statistics use cases.

use std::sync::Arc;

use chrono::Duration;

use crate::domains::statistics::entities::Statistics;
use crate::domains::statistics::ports::StatisticsRepository;
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::constants::{STATISTICS_DAYS_MAX, STATISTICS_FULL_PERCENT, STATISTICS_ROWS};
use crate::shared::errors::{DomainError, DomainResult};

#[derive(Clone)]
pub struct StatisticsService {
    store: Arc<dyn StatisticsRepository>,
    clock: Arc<dyn Clock>,
}

impl StatisticsService {
    pub fn new(store: Arc<dyn StatisticsRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { store, clock }
    }

    /// The caller's own answers of the last `days` that were not deleted.
    pub async fn get(&self, actor: &Actor, days: u32) -> DomainResult<Statistics> {
        if !(1..=STATISTICS_DAYS_MAX).contains(&days) {
            let message = format!("Ask for 1 to {STATISTICS_DAYS_MAX} days.");
            return Err(DomainError::validation(message).with_field("days"));
        }
        let (user, store) = (actor.user_id, &self.store);
        let since = self.clock.now() - Duration::days(days.into());
        let groups = store.answers(user, since).await?;
        let tools = store.tool_calls(user, since, STATISTICS_ROWS).await?;
        let full = store
            .full_chats(user, since, STATISTICS_FULL_PERCENT, STATISTICS_ROWS)
            .await?;
        Ok(Statistics::of(&groups, tools, full))
    }
}
