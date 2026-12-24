//! Rows as JSON. The declared types of the columns are the ones of Postgres and say how a value
//! is stored: times as text that sorts, bytes as they are, and lists and JSON as text. An
//! expression has no declared type, so its name carries it: `AS "unread [boolean]"`.

use std::collections::HashMap;

use chrono::{DateTime, SecondsFormat, Utc};
use copilot_core::{RecordKind, UserId};
use copilot_records::bytea;
use rusqlite::types::{Value as Stored, ValueRef};
use rusqlite::{Connection, OptionalExtension, Params, Row, params, params_from_iter};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::store::error::{StoreError, StoreResult};

pub(super) type Fields = Map<String, Value>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Text,
    Time,
    Bytes,
    Bool,
    Json,
}

impl Kind {
    fn declared(name: Option<&str>) -> Self {
        match name.map(str::to_ascii_lowercase).as_deref() {
            Some("timestamptz") => Self::Time,
            Some("bytea") => Self::Bytes,
            Some("boolean") => Self::Bool,
            Some("json") => Self::Json,
            // Numbers and text are the same on both sides.
            _ => Self::Text,
        }
    }

    fn to_json(self, name: &str, value: ValueRef<'_>) -> StoreResult<Value> {
        let invalid = || StoreError::Value(name.to_owned());
        Ok(match (self, value) {
            (_, ValueRef::Null) => Value::Null,
            (Self::Bool, ValueRef::Integer(number)) => Value::Bool(number != 0),
            (_, ValueRef::Integer(number)) => number.into(),
            (_, ValueRef::Real(number)) => number.into(),
            (_, ValueRef::Blob(bytes)) => Value::String(bytea::to_text(bytes)),
            (kind, ValueRef::Text(text)) => {
                let text = std::str::from_utf8(text).map_err(|_| invalid())?;
                match kind {
                    Self::Json => serde_json::from_str(text)?,
                    _ => Value::String(text.to_owned()),
                }
            }
        })
    }

    fn to_stored(self, name: &str, value: &Value) -> StoreResult<Stored> {
        let invalid = || StoreError::Value(name.to_owned());
        Ok(match (self, value) {
            (_, Value::Null) => Stored::Null,
            (Self::Json, value) => Stored::Text(value.to_string()),
            (Self::Time, Value::String(text)) => {
                let at = DateTime::parse_from_rfc3339(text).map_err(|_| invalid())?;
                Stored::Text(time(at.to_utc()))
            }
            (Self::Bytes, Value::String(text)) => {
                Stored::Blob(bytea::from_text(text).ok_or_else(invalid)?)
            }
            (Self::Bool, Value::Bool(value)) => Stored::Integer((*value).into()),
            (Self::Text, Value::String(text)) => Stored::Text(text.clone()),
            (Self::Text, Value::Number(number)) => match number.as_i64() {
                Some(number) => Stored::Integer(number),
                None => Stored::Real(number.as_f64().ok_or_else(invalid)?),
            },
            _ => return Err(invalid()),
        })
    }
}

/// How a time is stored: always as long, so that text sorts by time.
pub(super) fn time(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Micros, true)
}

/// A list as a parameter, for `IN (SELECT value FROM json_each(?1))`.
pub(super) fn list<T: ToString>(items: impl IntoIterator<Item = T>) -> String {
    let items = items
        .into_iter()
        .map(|item| Value::String(item.to_string()));
    Value::Array(items.collect()).to_string()
}

/// The fields of a row, by column.
pub(super) fn fields(row: impl Serialize) -> StoreResult<Fields> {
    match serde_json::to_value(row)? {
        Value::Object(fields) => Ok(fields),
        _ => Err(StoreError::Value("row".to_owned())),
    }
}

/// An open transaction.
pub(super) struct Db<'a> {
    connection: &'a Connection,
    user: UserId,
}

impl<'a> Db<'a> {
    pub(super) fn new(connection: &'a Connection, user: UserId) -> Self {
        Self { connection, user }
    }

    /// Every row, with the owner that the row types ask for.
    pub(super) fn all<T: DeserializeOwned>(
        &self,
        sql: &str,
        params: impl Params,
    ) -> StoreResult<Vec<T>> {
        let mut statement = self.connection.prepare_cached(sql)?;
        let columns: Vec<(String, Kind)> = statement
            .columns()
            .map(|column| match column.name().split_once(" [") {
                Some((name, kind)) => (
                    name.to_owned(),
                    Kind::declared(Some(kind.trim_end_matches(']'))),
                ),
                None => (column.name().to_owned(), Kind::declared(column.decl_type())),
            })
            .collect();
        let mut rows = statement.query(params)?;
        let mut all = Vec::new();
        while let Some(row) = rows.next()? {
            let mut fields = Fields::new();
            fields.insert("user_id".to_owned(), self.user.to_string().into());
            for (index, (name, kind)) in columns.iter().enumerate() {
                fields.insert(name.clone(), kind.to_json(name, row.get_ref(index)?)?);
            }
            all.push(serde_json::from_value(Value::Object(fields))?);
        }
        Ok(all)
    }

    pub(super) fn one<T: DeserializeOwned>(
        &self,
        sql: &str,
        params: impl Params,
    ) -> StoreResult<Option<T>> {
        Ok(self.all(sql, params)?.pop())
    }

    /// One value, for example of an aggregate.
    pub(super) fn value<T: rusqlite::types::FromSql>(
        &self,
        sql: &str,
        params: impl Params,
    ) -> StoreResult<Option<T>> {
        let read = |row: &Row<'_>| row.get(0);
        let mut statement = self.connection.prepare_cached(sql)?;
        Ok(statement.query_row(params, read).optional()?)
    }

    pub(super) fn values<T: rusqlite::types::FromSql>(
        &self,
        sql: &str,
        params: impl Params,
    ) -> StoreResult<Vec<T>> {
        self.map(sql, params, |row| row.get(0))
    }

    /// What `read` makes of every row.
    pub(super) fn map<T>(
        &self,
        sql: &str,
        params: impl Params,
        read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> StoreResult<Vec<T>> {
        let mut statement = self.connection.prepare_cached(sql)?;
        let rows = statement.query_map(params, read)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub(super) fn execute(&self, sql: &str, params: impl Params) -> StoreResult<usize> {
        Ok(self.connection.prepare_cached(sql)?.execute(params)?)
    }

    fn kinds(&self, table: &str) -> StoreResult<HashMap<String, Kind>> {
        let sql = format!("SELECT * FROM {table} LIMIT 0");
        let statement = self.connection.prepare_cached(&sql)?;
        let columns = statement.columns();
        let kinds = columns.map(|column| {
            let kind = Kind::declared(column.decl_type());
            (column.name().to_owned(), kind)
        });
        Ok(kinds.collect())
    }

    /// Inserts the fields that `table` has columns for.
    pub(super) fn insert(&self, table: &str, row: &Fields) -> StoreResult<()> {
        self.add(table, row, "").map(drop)
    }

    /// Inserts the row unless it is there.
    pub(super) fn insert_new(&self, table: &str, row: &Fields) -> StoreResult<()> {
        self.add(table, row, " ON CONFLICT DO NOTHING").map(drop)
    }

    /// Dates a record no server has seen before any change, so what another device made of it
    /// wins.
    pub(super) fn give_way(&self, kind: RecordKind, id: Uuid) -> StoreResult<()> {
        self.execute(
            "UPDATE records SET changed_at = ?1 WHERE kind = ?2 AND id = ?3 AND version = 0",
            params![time(DateTime::UNIX_EPOCH), kind.number(), id.to_string()],
        )?;
        Ok(())
    }

    /// Inserts the row, or writes `columns` of the one with the same `key`.
    pub(super) fn upsert(
        &self,
        table: &str,
        key: &str,
        row: &Fields,
        columns: &[&str],
    ) -> StoreResult<()> {
        let set: Vec<String> = columns
            .iter()
            .map(|column| format!("\"{column}\" = excluded.\"{column}\""))
            .collect();
        let conflict = if set.is_empty() {
            format!(" ON CONFLICT ({key}) DO NOTHING")
        } else {
            format!(" ON CONFLICT ({key}) DO UPDATE SET {}", set.join(", "))
        };
        self.add(table, row, &conflict).map(drop)
    }

    fn add(&self, table: &str, row: &Fields, conflict: &str) -> StoreResult<usize> {
        let kinds = self.kinds(table)?;
        let mut names = Vec::new();
        let mut values = Vec::new();
        for (name, value) in row {
            if let Some(kind) = kinds.get(name) {
                names.push(format!("\"{name}\""));
                values.push(kind.to_stored(name, value)?);
            }
        }
        let places = vec!["?"; names.len()].join(", ");
        let names = names.join(", ");
        let sql = format!("INSERT INTO {table} ({names}) VALUES ({places}){conflict}");
        self.execute(&sql, params_from_iter(values))
    }

    /// Writes `columns` of the row whose `key` is the one in `row`. `false` when it is gone.
    pub(super) fn update(
        &self,
        table: &str,
        key: &str,
        row: &Fields,
        columns: &[&str],
    ) -> StoreResult<bool> {
        let kinds = self.kinds(table)?;
        let mut values = Vec::new();
        for name in columns.iter().chain([&key]) {
            let missing = || StoreError::Value((*name).to_owned());
            let kind = kinds.get(*name).ok_or_else(missing)?;
            values.push(kind.to_stored(name, row.get(*name).ok_or_else(missing)?)?);
        }
        let set: Vec<String> = columns
            .iter()
            .map(|column| format!("\"{column}\" = ?"))
            .collect();
        let sql = format!("UPDATE {table} SET {} WHERE \"{key}\" = ?", set.join(", "));
        Ok(self.execute(&sql, params_from_iter(values))? > 0)
    }
}
