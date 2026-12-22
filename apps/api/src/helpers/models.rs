//! Keeps the models of the providers file's connections current.

use std::sync::Arc;
use std::time::Duration;

use copilot_core::ProviderService;
use copilot_core::shared::constants::MODEL_REFRESH_SECS;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

/// Reads every provider's model list right away, then every `MODEL_REFRESH_SECS`, until
/// `shutdown` is cancelled.
pub fn refresh(providers: Arc<ProviderService>, shutdown: CancellationToken) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(MODEL_REFRESH_SECS));
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let forever = async {
            loop {
                interval.tick().await;
                providers.refresh().await;
            }
        };
        tokio::select! {
            () = shutdown.cancelled() => {}
            () = forever => {}
        }
    })
}
