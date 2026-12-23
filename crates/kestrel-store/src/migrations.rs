//! `Meta.key` identifies the setting; `Meta.value` holds its text representation.

use rusqlite::Connection;

use crate::{StoreError, aliases, extensions, favorites, preferences, quicklinks, snippets, usage};

const VERSION: u64 = 5;

pub(crate) fn check_version(conn: &Connection) -> Result<u64, StoreError> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='meta')",
        [],
        |r| r.get(0),
    )?;
    if !exists {
        return Ok(0);
    }
    let version: String = conn
        .query_row(
            "SELECT value FROM meta WHERE key='schema_version'",
            [],
            |r| r.get(0),
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                StoreError::Damaged("missing schema_version".into())
            }
            other => other.into(),
        })?;
    let found = version
        .parse()
        .map_err(|_| StoreError::Damaged(format!("invalid schema_version: {version}")))?;
    if found > VERSION {
        return Err(StoreError::NewerSchemaVersion {
            found,
            supported: VERSION,
        });
    }
    Ok(found)
}

pub(crate) fn initialize(conn: &mut Connection) -> Result<(), StoreError> {
    conn.pragma_update(None, "foreign_keys", true)?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let version = check_version(&tx)?;
    if version == 0 {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT",
        )?;
        tx.execute_batch(preferences::SCHEMA)?;
        tx.execute_batch(usage::SCHEMA)?;
        tx.execute_batch(aliases::SCHEMA)?;
    }
    if version < 2 {
        tx.execute_batch(snippets::SCHEMA)?;
    }
    if version < 3 {
        tx.execute_batch(quicklinks::SCHEMA)?;
    }
    if version < 4 {
        tx.execute_batch(extensions::SCHEMA)?;
    }
    if version < 5 {
        tx.execute_batch(favorites::SCHEMA)?;
    }
    if version < VERSION {
        tx.execute(
            "INSERT OR REPLACE INTO meta(key,value) VALUES('schema_version',?1)",
            [VERSION.to_string()],
        )?;
    }
    tx.commit()?;
    Ok(())
}
