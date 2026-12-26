//! The data of an encrypted account on this device: the core's repositories over SQLCipher.
//!
//! The tables have the names and columns of the server's Postgres, without the owner, because a
//! database belongs to one account. Rows are moved as JSON (`db`), so the row types and the
//! records are the ones the server uses. `records` has a row for each thing that is synchronized
//! and knows what the server does not have yet; triggers keep it.

mod chats;
mod connections;
mod db;
mod documents;
mod error;
mod files;
mod memories;
mod messages;
mod notes;
mod personas;
mod plugins;
mod providers;
mod records;
mod retention;
mod retrieval;
mod schedules;
mod settings;
mod statistics;
mod sync;
#[cfg(test)]
mod tests;
mod threads;
mod tools;
mod vectors;

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, PoisonError};
use std::time::Duration;

use copilot_core::{ChatRepositories, Clock, DomainError, DomainResult, FileId, UserId};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use tokio::sync::{Mutex, MutexGuard, Notify, Semaphore, oneshot};

use crate::store::db::Db;
pub use crate::store::error::{StoreError, StoreResult};
pub use crate::store::sync::{Content, Incoming, Outgoing, Server, Standing, Tables, Task};

const SCHEMA: &str = include_str!("schema.sql");
/// Goes up with every change of the schema. Never replace another version: it may have unsent work.
const VERSION: i64 = 12;
/// Requests that read at once.
const READERS: usize = 3;
/// What each connection keeps decrypted in memory, in KiB.
const CACHE: i64 = if cfg!(target_os = "android") {
    16_000
} else {
    64_000
};
/// The journal goes back to this size after a large write.
const JOURNAL: i64 = 64 * 1024 * 1024;

/// How long to wait for the changes of other devices. Without the server there are none.
const EXCHANGE: Duration = Duration::from_secs(10);

/// The key of the database file.
pub type StoreKey = [u8; 32];

#[derive(Clone)]
pub struct Store {
    /// The owner of everything in it.
    user: UserId,
    clock: Arc<dyn Clock>,
    writer: Arc<Mutex<Connection>>,
    readers: Arc<Readers>,
    changed: Arc<Notify>,
    /// Who waits for the changes of other devices.
    waiting: Arc<std::sync::Mutex<Vec<Waiting>>>,
    /// Files that the server has no content of, since the app started. They are not asked for again
    /// and again.
    absent: Arc<std::sync::Mutex<HashSet<FileId>>>,
    /// What a device cannot do alone.
    server: Arc<OnceLock<Arc<dyn Server>>>,
    /// Held while records go to the server and come from it.
    turn: Arc<Mutex<()>>,
}

/// Tells whoever waits, by going, that an exchange with the server is over.
pub type Waiting = oneshot::Sender<()>;

struct Readers {
    idle: std::sync::Mutex<Vec<Connection>>,
    free: Semaphore,
}

impl Store {
    /// Includes sidecars left over from an interrupted write, even without the main file.
    pub(crate) fn present(path: &Path) -> io::Result<bool> {
        let mut found = false;
        for file in Self::files(path) {
            match fs::symlink_metadata(&file) {
                Ok(metadata) if metadata.is_file() && (found || file == path) => found = true,
                Ok(_) => return Err(io::Error::from(ErrorKind::InvalidData)),
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(found)
    }

    /// Makes a new database only in an empty slot.
    pub fn new(
        path: &Path,
        key: &StoreKey,
        user: UserId,
        clock: Arc<dyn Clock>,
    ) -> StoreResult<Self> {
        if Self::present(path)? {
            return Err(StoreError::Value("occupied".to_owned()));
        }
        File::create_new(path)?;
        Self::start(path, key, user, clock, true)
    }

    /// Opens an existing database only. A missing file or an empty database is an error.
    pub fn open(
        path: &Path,
        key: &StoreKey,
        user: UserId,
        clock: Arc<dyn Clock>,
    ) -> StoreResult<Self> {
        // Even closing a writable SQLite handle can checkpoint a pending WAL.
        Self::verify(path, key)?;
        Self::start(path, key, user, clock, false)
    }

    /// Check a local store before accepting a remote end of encryption.
    pub(crate) fn verify(path: &Path, key: &StoreKey) -> StoreResult<()> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = connect(path, key, flags)?;
        Self::version(&connection, VERSION)
    }

    fn version(connection: &Connection, expected: i64) -> StoreResult<()> {
        let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version != expected {
            return Err(StoreError::Value("user_version".to_owned()));
        }
        Ok(())
    }

    fn start(
        path: &Path,
        key: &StoreKey,
        user: UserId,
        clock: Arc<dyn Clock>,
        fresh: bool,
    ) -> StoreResult<Self> {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut writer = connect(path, key, flags)?;
        Self::version(&writer, if fresh { 0 } else { VERSION })?;
        writer.pragma_update(None, "journal_mode", "wal")?;
        // A crash of the app loses nothing. After a power cut the last changes may be gone.
        writer.pragma_update(None, "synchronous", "normal")?;
        writer.pragma_update(None, "journal_size_limit", JOURNAL)?;
        // What a first load wrote may still be beside the database, where reading it is slow.
        writer.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        if fresh {
            let transaction = writer.transaction()?;
            transaction.execute_batch(SCHEMA)?;
            transaction.execute_batch(&records::triggers())?;
            transaction.pragma_update(None, "user_version", VERSION)?;
            transaction.commit()?;
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let idle = (0..READERS)
            .map(|_| connect(path, key, flags))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            user,
            clock,
            writer: Arc::new(Mutex::new(writer)),
            readers: Arc::new(Readers {
                idle: std::sync::Mutex::new(idle),
                free: Semaphore::new(READERS),
            }),
            changed: Arc::default(),
            waiting: Arc::default(),
            absent: Arc::default(),
            server: Arc::default(),
            turn: Arc::default(),
        })
    }

    /// The files that a database at `path` consists of.
    pub fn files(path: &Path) -> [PathBuf; 4] {
        ["", "-wal", "-shm", "-journal"].map(|suffix| {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            PathBuf::from(name)
        })
    }

    /// Only the first one counts.
    pub fn set_server(&self, server: Arc<dyn Server>) {
        let _ = self.server.set(server);
    }

    /// Keeps the records between this device and the server to the caller.
    pub async fn turn(&self) -> MutexGuard<'_, ()> {
        self.turn.lock().await
    }

    pub fn chat_repositories(&self) -> ChatRepositories {
        ChatRepositories::shared(Arc::new(self.clone()))
    }

    /// Asks for an exchange with the server and waits until it is over, but not for long.
    pub async fn exchange(&self) {
        let (waiting, over) = oneshot::channel();
        self.waiting().push(waiting);
        self.changed.notify_one();
        let _ = tokio::time::timeout(EXCHANGE, over).await;
    }

    /// Those whom the next exchange counts for.
    pub fn take_waiting(&self) -> Vec<Waiting> {
        std::mem::take(&mut *self.waiting())
    }

    fn waiting(&self) -> std::sync::MutexGuard<'_, Vec<Waiting>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until something changes here that the server has to know, or somebody asks.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    /// Runs `work` on one state of the database.
    async fn read<T: Send + 'static>(
        &self,
        key: &'static str,
        work: impl FnOnce(&Db<'_>) -> StoreResult<T> + Send + 'static,
    ) -> DomainResult<T> {
        let failed = |error| DomainError::internal(key, error);
        let readers = Arc::clone(&self.readers);
        let _free = readers
            .free
            .acquire()
            .await
            .map_err(|error| DomainError::internal(key, error))?;
        let (pool, user) = (Arc::clone(&self.readers), self.user);
        let task = move || {
            let connection = pool.take().ok_or(rusqlite::Error::InvalidQuery)?;
            let result = connection
                .unchecked_transaction()
                .map_err(StoreError::from)
                .and_then(|transaction| work(&Db::new(&transaction, user)));
            pool.put(connection);
            result
        };
        let result = tokio::task::spawn_blocking(task).await;
        result.map_err(failed)?.map_err(|error| error.domain(key))
    }

    /// Runs `work`, all of it or, after an error, nothing. Wakes the sync.
    async fn write<T: Send + 'static>(
        &self,
        key: &'static str,
        work: impl FnOnce(&Db<'_>) -> StoreResult<T> + Send + 'static,
    ) -> DomainResult<T> {
        let result = self.write_quietly(key, work).await?;
        self.changed.notify_one();
        Ok(result)
    }

    /// Like [`write`](Self::write), for what the server knows already or never needs.
    async fn write_quietly<T: Send + 'static>(
        &self,
        key: &'static str,
        work: impl FnOnce(&Db<'_>) -> StoreResult<T> + Send + 'static,
    ) -> DomainResult<T> {
        let mut writer = Arc::clone(&self.writer).lock_owned().await;
        let user = self.user;
        let task = move || {
            let transaction = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let result = work(&Db::new(&transaction, user))?;
            transaction.commit()?;
            Ok::<_, StoreError>(result)
        };
        let result = tokio::task::spawn_blocking(task).await;
        result
            .map_err(|error| DomainError::internal(key, error))?
            .map_err(|error| error.domain(key))
    }
}

impl Readers {
    fn take(&self) -> Option<Connection> {
        let mut idle = self.idle.lock().ok()?;
        idle.pop()
    }

    fn put(&self, connection: Connection) {
        if let Ok(mut idle) = self.idle.lock() {
            idle.push(connection);
        }
    }
}

fn connect(path: &Path, key: &StoreKey, flags: OpenFlags) -> StoreResult<Connection> {
    let connection = Connection::open_with_flags(path, flags)?;
    // The key itself and not a password, so there is nothing to derive.
    let hex: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
    connection.pragma_update(None, "key", format!("x'{hex}'"))?;
    connection.pragma_update(None, "cache_size", -CACHE)?;
    connection.pragma_update(None, "temp_store", "memory")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    connection.busy_timeout(Duration::from_secs(10))?;
    connection.set_prepared_statement_cache_capacity(128);
    Ok(connection)
}
