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

/// Applications that draw their own text input instead of using the system's.
///
/// Research D-06 found expansion unreliable in these, and FR-029 says Kestrel
/// declines rather than attempts when it cannot be sure. Shipped pre-populated
/// so an owner who never opens preferences is never handed a mis-typed line
/// (FR-032); any entry can be removed to attempt expansion there anyway.
pub const DEFAULT_EXPANSION_EXCLUSIONS: &[&str] = &[
    "com.microsoft.VSCode",
    "com.visualstudio.code.oss",
    "com.tinyspeck.slackmacgap",
    "notion.id",
    "com.hnc.Discord",
    "com.figma.Desktop",
    "com.postmanlabs.mac",
    "com.spotify.client",
    "com.jetbrains.intellij",
    "com.google.Chrome",
    "com.brave.Browser",
];

const ENABLED_KEY: &str = "expansion.enabled";
const EXCLUSIONS_KEY: &str = "expansion.exclusions";

impl Store {
    /// Whether keyword expansion may run at all.
    ///
    /// # Errors
    /// Reports database errors. A stored value of the wrong shape is treated
    /// as unset rather than failing, so a hand-edited database cannot stop
    /// Kestrel from starting.
    pub fn expansion_enabled(&self) -> Result<bool, StoreError> {
        Ok(self
            .preference(ENABLED_KEY)?
            .as_ref()
            .and_then(Value::as_bool)
            .unwrap_or(true))
    }

    /// # Errors
    /// Reports database errors.
    pub fn set_expansion_enabled(&self, enabled: bool) -> Result<(), StoreError> {
        self.set_preference(ENABLED_KEY, &Value::Bool(enabled))
    }

    /// Bundle identifiers where expansion is declined.
    ///
    /// # Errors
    /// Reports database errors. Never stored means the shipped defaults, which
    /// is what keeps an untouched install safe.
    pub fn expansion_exclusions(&self) -> Result<Vec<String>, StoreError> {
        let Some(stored) = self.preference(EXCLUSIONS_KEY)? else {
            return Ok(DEFAULT_EXPANSION_EXCLUSIONS
                .iter()
                .map(|id| (*id).to_owned())
                .collect());
        };
        Ok(stored
            .as_array()
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| entry.as_str().map(ToOwned::to_owned))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// # Errors
    /// Reports database errors.
    pub fn set_expansion_exclusions(&self, excluded: &[String]) -> Result<(), StoreError> {
        let entries = excluded
            .iter()
            .map(|id| Value::String(id.clone()))
            .collect();
        self.set_preference(EXCLUSIONS_KEY, &Value::Array(entries))
    }
}
