//! `Alias.alias` is the folded lookup key; `Alias.item_id` is the serialized target.

use caseless::default_case_fold_str;
use rusqlite::OptionalExtension;

use crate::{Store, StoreError};

pub(crate) const SCHEMA: &str = "CREATE TABLE aliases (alias TEXT PRIMARY KEY CHECK(alias <> '' AND alias = trim(alias)), item_id TEXT NOT NULL, created_at TEXT NOT NULL) STRICT";

impl Store {
    /// # Errors
    /// Rejects empty, padded or duplicate aliases, and reports database write errors.
    pub fn add_alias(&self, alias: &str, item_id: &str) -> Result<(), StoreError> {
        if alias.is_empty() || alias.trim() != alias {
            return Err(StoreError::InvalidAlias);
        }
        let folded = default_case_fold_str(alias);
        if self.conn.execute(
            "INSERT INTO aliases VALUES(?1,?2,unixepoch()) ON CONFLICT(alias) DO NOTHING",
            [&folded, item_id],
        )? == 0
        {
            return Err(StoreError::DuplicateAlias(alias.into()));
        }
        Ok(())
    }

    /// # Errors
    /// Returns a database error if the alias cannot be read.
    pub fn resolve_alias(&self, alias: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT item_id FROM aliases WHERE alias=?1",
                [default_case_fold_str(alias)],
                |r| r.get(0),
            )
            .optional()?)
    }
}
