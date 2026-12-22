//! `Preference.key` names a setting; `Preference.value` is JSON text.

use rusqlite::OptionalExtension;
use serde_json::Value;

use crate::{Store, StoreError};

pub(crate) const SCHEMA: &str = "CREATE TABLE preferences (key TEXT PRIMARY KEY, value TEXT NOT NULL CHECK(json_valid(value)), updated_at TEXT NOT NULL) STRICT";

impl Store {
    /// # Errors
    /// Returns a database error if the value cannot be committed.
    pub fn set_preference(&self, key: &str, value: &Value) -> Result<(), StoreError> {
        self.conn.execute("INSERT INTO preferences VALUES (?1,?2,unixepoch()) ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at", [key, &serde_json::to_string(value)?])?;
        Ok(())
    }

    /// # Errors
    /// Returns a database or decoding error for unreadable preferences.
    pub fn preference(&self, key: &str) -> Result<Option<Value>, StoreError> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT value FROM preferences WHERE key=?1", [key], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(json.map(|s| serde_json::from_str(&s)).transpose()?)
    }
}
