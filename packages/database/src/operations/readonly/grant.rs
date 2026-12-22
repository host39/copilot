//! Creates the `readonly` role and limits it to `SELECT` on registered tables.

use sqlx::{AssertSqlSafe, PgConnection};

use crate::operations::describe::SCHEMA_TABLES;
use crate::operations::migrate::AUTH_SCHEMA;
use crate::types::DbPool;

pub const READONLY_ROLE: &str = "readonly";
const STATEMENT_TIMEOUT: &str = "30s";

/// Hands the password to the server as a bound value, readable until the transaction ends. sqlx
/// logs the text of every statement at `debug`, and of slow ones at `warn`, but never the bound
/// values.
const HOLD_PASSWORD: &str = "SELECT set_config('migrate.role_password', $1, true)";

#[derive(Debug, thiserror::Error)]
pub enum GrantError {
    #[error("database.readonly.invalid-identifier")]
    InvalidIdentifier,
    #[error("database.readonly.unknown-omitted-column")]
    UnknownOmittedColumn,
    #[error("database.readonly.no-selectable-columns")]
    NoSelectableColumns,
    #[error("database.readonly.query.failed")]
    Query(#[from] sqlx::Error),
}

/// `GRANT SELECT` for one table, limited to the columns that are not omitted.
fn select_grant(
    table: &str,
    all_columns: &[String],
    omitted_columns: &[&str],
) -> Result<String, GrantError> {
    let quoted_table = quote(table)?;
    if omitted_columns.is_empty() {
        return Ok(format!(
            "GRANT SELECT ON TABLE {quoted_table} TO {READONLY_ROLE};"
        ));
    }

    if omitted_columns
        .iter()
        .any(|omitted| !all_columns.iter().any(|column| column == omitted))
    {
        return Err(GrantError::UnknownOmittedColumn);
    }

    let selectable = all_columns
        .iter()
        .filter(|column| !omitted_columns.contains(&column.as_str()))
        .map(|column| quote(column))
        .collect::<Result<Vec<_>, _>>()?;
    if selectable.is_empty() {
        return Err(GrantError::NoSelectableColumns);
    }

    Ok(format!(
        "GRANT SELECT ({}) ON {quoted_table} TO {READONLY_ROLE};",
        selectable.join(", ")
    ))
}

/// Sets the password of `role`, one of this crate's constants. Run it in a transaction.
pub(crate) async fn set_password(
    connection: &mut PgConnection,
    role: &str,
    password: &str,
) -> Result<(), GrantError> {
    sqlx::query(HOLD_PASSWORD)
        .bind(password)
        .execute(&mut *connection)
        .await?;
    let statement = format!(
        "DO $$\nBEGIN\n  EXECUTE format('ALTER USER {role} WITH PASSWORD %L', current_setting('migrate.role_password'));\nEND\n$$;"
    );
    sqlx::raw_sql(AssertSqlSafe(statement))
        .execute(connection)
        .await?;
    Ok(())
}

/// Statements that create or update the role. `table_grants` sit between the blanket revoke and
/// the default privileges.
fn statements(database: &str, table_grants: Vec<String>) -> Result<Vec<String>, GrantError> {
    let quoted_database = quote(database)?;
    let role = READONLY_ROLE;

    let mut statements = vec![
        format!(
            "DO $$\nBEGIN\n  IF NOT EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = '{role}') THEN\n    CREATE USER {role}\n      NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS;\n  END IF;\nEND\n$$;"
        ),
        format!("GRANT CONNECT ON DATABASE {quoted_database} TO {role};"),
        format!("GRANT USAGE ON SCHEMA public TO {role};"),
        // Also revokes every column grant on those tables.
        format!("REVOKE SELECT ON ALL TABLES IN SCHEMA public FROM {role};"),
        // rsauth's accounts, password hashes, and sessions: never readable.
        format!("REVOKE ALL ON ALL TABLES IN SCHEMA {AUTH_SCHEMA} FROM {role};"),
        format!("REVOKE ALL ON SCHEMA {AUTH_SCHEMA} FROM {role};"),
    ];
    statements.extend(table_grants);
    statements.extend([
        format!("GRANT SELECT ON ALL SEQUENCES IN SCHEMA public TO {role};"),
        format!("ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT ON SEQUENCES TO {role};"),
        format!("ALTER ROLE {role} SET default_transaction_read_only = on;"),
        format!("ALTER ROLE {role} SET statement_timeout = '{STATEMENT_TIMEOUT}';"),
        "REVOKE ALL ON FUNCTION pg_catalog.pg_sleep(double precision) FROM PUBLIC;".to_owned(),
        "REVOKE ALL ON FUNCTION pg_catalog.pg_terminate_backend(integer, bigint) FROM PUBLIC;"
            .to_owned(),
        format!("REVOKE ALL ON FUNCTION pg_catalog.pg_sleep(double precision) FROM {role};"),
        format!(
            "REVOKE ALL ON FUNCTION pg_catalog.pg_terminate_backend(integer, bigint) FROM {role};"
        ),
    ]);
    Ok(statements)
}

/// Applies every statement for the tables in `SCHEMA_TABLES`.
pub async fn grant(pool: &DbPool, database: &str, password: &str) -> Result<(), GrantError> {
    let mut table_grants = Vec::with_capacity(SCHEMA_TABLES.len());
    for table in SCHEMA_TABLES {
        let omitted: Vec<&str> = table
            .omitted_columns
            .iter()
            .map(|column| column.name)
            .collect();
        let columns = if omitted.is_empty() {
            Vec::new()
        } else {
            columns(pool, table.name).await?
        };
        table_grants.push(select_grant(table.name, &columns, &omitted)?);
    }

    let mut transaction = pool.begin().await?;
    for statement in statements(database, table_grants)? {
        sqlx::raw_sql(AssertSqlSafe(statement))
            .execute(&mut *transaction)
            .await?;
    }
    set_password(&mut transaction, READONLY_ROLE, password).await?;
    transaction.commit().await?;
    Ok(())
}

async fn columns(pool: &DbPool, table: &str) -> Result<Vec<String>, GrantError> {
    let names = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = $1 ORDER BY ordinal_position",
    )
    .bind(table)
    .fetch_all(pool)
    .await?;
    Ok(names)
}

pub(crate) fn quote(identifier: &str) -> Result<String, GrantError> {
    let mut chars = identifier.chars();
    let valid_start = chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_');
    if valid_start && chars.all(|rest| rest.is_ascii_alphanumeric() || rest == '_') {
        Ok(format!("\"{identifier}\""))
    } else {
        Err(GrantError::InvalidIdentifier)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sql() -> String {
        statements("copilot", Vec::new()).expect("valid").join("\n")
    }

    fn names(columns: &[&str]) -> Vec<String> {
        columns.iter().map(|column| (*column).to_owned()).collect()
    }

    #[test]
    fn creates_readonly_user() {
        assert!(sql().contains("CREATE USER readonly"));
    }

    #[test]
    fn includes_read_only_grants_and_session_limits() {
        let sql = sql();
        assert!(sql.contains("GRANT CONNECT ON DATABASE \"copilot\" TO readonly"));
        assert!(sql.contains("REVOKE SELECT ON ALL TABLES IN SCHEMA public FROM readonly"));
        assert!(sql.contains("REVOKE ALL ON ALL TABLES IN SCHEMA auth FROM readonly"));
        assert!(sql.contains("REVOKE ALL ON SCHEMA auth FROM readonly"));
        assert!(!sql.contains("GRANT SELECT ON TABLES"));
        assert!(sql.contains("default_transaction_read_only = on"));
        assert!(sql.contains("statement_timeout = '30s'"));
        assert!(
            sql.contains(
                "REVOKE ALL ON FUNCTION pg_catalog.pg_sleep(double precision) FROM PUBLIC"
            )
        );
    }

    #[test]
    fn grants_only_non_omitted_columns() {
        let statement = select_grant("users", &names(&["id", "token"]), &["token"]).expect("valid");
        assert_eq!(statement, "GRANT SELECT (\"id\") ON \"users\" TO readonly;");
    }

    #[test]
    fn grants_full_table_when_nothing_is_omitted() {
        let statement = select_grant("teams", &names(&["id"]), &[]).expect("valid");
        assert_eq!(statement, "GRANT SELECT ON TABLE \"teams\" TO readonly;");
    }

    #[test]
    fn rejects_unknown_omitted_columns() {
        let error = select_grant("users", &names(&["id"]), &["token"]).expect_err("invalid");
        assert_eq!(
            error.to_string(),
            "database.readonly.unknown-omitted-column"
        );
    }

    #[test]
    fn rejects_omitting_every_column() {
        let error = select_grant("users", &names(&["token"]), &["token"]).expect_err("invalid");
        assert_eq!(error.to_string(), "database.readonly.no-selectable-columns");
    }

    #[test]
    fn rejects_invalid_identifiers() {
        let error = select_grant("bad-name", &names(&["id"]), &["id"]).expect_err("invalid");
        assert_eq!(error.to_string(), "database.readonly.invalid-identifier");
    }
}
