//! Admission for sealed search. Each branch acquires once, before taking a
//! database connection. Two independent branches can run side by side while
//! bounding CPU work and the number of open page snapshots across requests.

use copilot_core::{DomainError, DomainResult};
use tokio::sync::{Semaphore, SemaphorePermit};

static SCANS: Semaphore = Semaphore::const_new(2);

pub(super) async fn acquire() -> DomainResult<SemaphorePermit<'static>> {
    SCANS
        .acquire()
        .await
        .map_err(|error| DomainError::internal("database.search.closed", error))
}
