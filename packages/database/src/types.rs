use std::path::PathBuf;
use std::time::Duration;

use sqlx::PgPool;

/// Connection pool shared by repositories.
pub type DbPool = PgPool;

/// `Debug` prints the password as `***`, so a logged config never carries it.
#[derive(Clone, Eq, PartialEq)]
pub struct DbConfig {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub username: String,
    pub password: String,
    pub ssl: DbSsl,
    pub pool_max: u32,
    pub connection_timeout: Duration,
}

impl std::fmt::Debug for DbConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DbConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("database", &self.database)
            .field("username", &self.username)
            .field("password", &"***")
            .field("ssl", &self.ssl)
            .field("pool_max", &self.pool_max)
            .field("connection_timeout", &self.connection_timeout)
            .finish()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DbSsl {
    Disabled,
    /// Verify the server certificate and hostname, against `root_cert` when set or the bundled
    /// Mozilla roots otherwise.
    Enabled {
        root_cert: Option<PathBuf>,
    },
}

/// The password `migrate` gives the `copilot_server` role (`DB_SERVER_PASSWORD`).
#[derive(Clone, Eq, PartialEq)]
pub struct ServerRoleConfig {
    pub password: String,
}

impl std::fmt::Debug for ServerRoleConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ServerRoleConfig")
            .field("password", &"***")
            .finish()
    }
}

/// Credentials for the `readonly` role that `migrate` creates and grants.
#[derive(Clone, Eq, PartialEq)]
pub struct ReadonlyConfig {
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for ReadonlyConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReadonlyConfig")
            .field("username", &self.username)
            .field("password", &"***")
            .finish()
    }
}
