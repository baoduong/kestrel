//! data-model.md: `Extension.id` survives updates; `schema_version` describes the
//! manifest, while `enabled` and `last_error` belong to the local installation.
//! `ExtensionPreference.value` is always NULL for a Keychain declaration.

use std::{collections::BTreeMap, fs, io, path::PathBuf};

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use crate::{Store, StoreError};

pub(crate) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS extensions (
    id TEXT PRIMARY KEY CHECK(id GLOB '*.*' AND id NOT GLOB '*[^a-z0-9.-]*'
        AND id NOT GLOB '.*' AND id NOT GLOB '*.' AND id NOT GLOB '*..*'),
    name TEXT NOT NULL CHECK(name <> ''), version TEXT NOT NULL, install_path TEXT NOT NULL,
    schema_version INTEGER NOT NULL CHECK(schema_version = 1),
    enabled INTEGER NOT NULL DEFAULT 1 CHECK(enabled IN (0,1)),
    installed_at INTEGER NOT NULL DEFAULT (unixepoch()), last_error TEXT
) STRICT;
CREATE TABLE IF NOT EXISTS extension_preferences (
    extension_id TEXT NOT NULL REFERENCES extensions(id) ON DELETE CASCADE,
    pref_id TEXT NOT NULL CHECK(pref_id <> '' AND pref_id NOT GLOB '*[^a-z0-9_]*'),
    kind TEXT NOT NULL CHECK(kind IN ('string','integer','boolean','enum','path','secret')),
    value TEXT CHECK(kind <> 'secret' OR value IS NULL),
    updated_at INTEGER NOT NULL DEFAULT (unixepoch()), PRIMARY KEY(extension_id,pref_id)
) STRICT;
CREATE TABLE IF NOT EXISTS extension_cleanup (
    extension_id TEXT NOT NULL, pref_id TEXT NOT NULL, PRIMARY KEY(extension_id,pref_id)
) STRICT";

#[derive(Clone, Copy, Debug)]
pub struct ExtensionDraft<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub version: &'a str,
    pub install_path: &'a str,
    pub schema_version: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub install_path: String,
    pub schema_version: i64,
    pub enabled: bool,
    pub installed_at: i64,
    pub last_error: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub enum PublicKind {
    String,
    Integer,
    Boolean,
    Enum,
    Path,
}

impl PublicKind {
    const fn label(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Integer => "integer",
            Self::Boolean => "boolean",
            Self::Enum => "enum",
            Self::Path => "path",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum PreferenceKind {
    Public(PublicKind),
    Secret,
}

/// Delete one account, or every account under the supplied service. Implementations
/// must treat an absent item as success: a crash may replay a completed deletion.
/// `delete_items` runs inside this module's write transaction, so it must not
/// call back into the `Store`. These take `&self` through
/// `Transaction::new_unchecked`, which gives up the compile-time guarantee
/// that transactions are not nested — the guarantee that made them `&mut`,
/// and the reason removal could not be offered from a window holding an
/// `Rc<Store>`. Nothing in the launcher nests them: the only closure passed
/// here deletes Keychain items and touches no database.
pub type DeleteKeychainItems<'a> = dyn FnMut(&str, Option<&str>) -> Result<(), StoreError> + 'a;

impl Store {
    /// Replaces the manifest for this ID. Unchanged declarations retain their values.
    ///
    /// # Errors
    /// Rejects invalid declarations, database errors and unfinished external cleanup.
    /// If credential deletion fails, retry with `finish_extension_cleanup`.
    pub fn install_or_update_extension(
        &mut self,
        draft: ExtensionDraft<'_>,
        declarations: &[(&str, PreferenceKind)],
        delete_items: &mut DeleteKeychainItems<'_>,
    ) -> Result<(), StoreError> {
        if self.extension_data_root.is_none() {
            return Err(StoreError::TemporaryExtensionStore);
        }
        let id = draft.id;
        if !id.contains('.')
            || !id.split('.').all(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
        {
            return Err(StoreError::InvalidExtensionId(id.into()));
        }
        if draft.schema_version != 1 {
            return Err(StoreError::UnsupportedManifestVersion(draft.schema_version));
        }
        let mut incoming = BTreeMap::new();
        for &(key, kind) in declarations {
            let kind = match kind {
                PreferenceKind::Public(k) => k.label(),
                PreferenceKind::Secret => "secret",
            };
            if incoming.insert(key, kind).is_some() {
                return Err(StoreError::DuplicateExtensionPreference(key.into()));
            }
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM extension_cleanup WHERE extension_id=?1)",
            [id],
            |r| r.get(0),
        )? {
            return Err(StoreError::ExtensionCleanupPending(id.into()));
        }
        tx.execute("INSERT INTO extensions(id,name,version,install_path,schema_version) VALUES(?1,?2,?3,?4,?5)
            ON CONFLICT(id) DO UPDATE SET name=excluded.name,version=excluded.version,install_path=excluded.install_path,schema_version=excluded.schema_version",
            params![id,draft.name,draft.version,draft.install_path,draft.schema_version])?;
        let existing = tx
            .prepare("SELECT pref_id,kind FROM extension_preferences WHERE extension_id=?1")?
            .query_map([id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut cleanup = false;
        for (key, kind) in existing {
            if incoming.get(key.as_str()) == Some(&kind.as_str()) {
                incoming.remove(key.as_str());
            } else {
                tx.execute(
                    "DELETE FROM extension_preferences WHERE extension_id=?1 AND pref_id=?2",
                    params![id, key],
                )?;
                if kind == "secret" {
                    tx.execute(
                        "INSERT INTO extension_cleanup VALUES(?1,?2)",
                        params![id, key],
                    )?;
                    cleanup = true;
                }
            }
        }
        for (key, kind) in incoming {
            tx.execute(
                "INSERT INTO extension_preferences(extension_id,pref_id,kind) VALUES(?1,?2,?3)",
                params![id, key, kind],
            )?;
        }
        tx.commit()?;
        if cleanup {
            self.finish_extension_cleanup(id, delete_items)?;
        }
        Ok(())
    }

    /// # Errors
    /// Reports database errors. Pending credential changes keep an extension out of discovery.
    pub fn list_extensions(&self) -> Result<Vec<Extension>, StoreError> {
        Ok(self.conn.prepare("SELECT * FROM extensions WHERE id NOT IN (SELECT extension_id FROM extension_cleanup) ORDER BY name,id")?.query_map([], |r| Ok(Extension {
            id:r.get("id")?,name:r.get("name")?,version:r.get("version")?,install_path:r.get("install_path")?,schema_version:r.get("schema_version")?,enabled:r.get("enabled")?,installed_at:r.get("installed_at")?, last_error:r.get("last_error")?,
        }))?.collect::<rusqlite::Result<_>>()?)
    }

    /// # Errors
    /// Rejects stale or secret declarations without changing their type or value.
    pub fn set_public_extension_preference(
        &self,
        id: &str,
        key: &str,
        kind: PublicKind,
        value: &str,
    ) -> Result<(), StoreError> {
        if self.conn.execute("UPDATE extension_preferences SET value=?1,updated_at=unixepoch() WHERE extension_id=?2 AND pref_id=?3 AND kind=?4 AND extension_id NOT IN (SELECT extension_id FROM extension_cleanup)",params![value,id,key,kind.label()])? == 0 { return Err(StoreError::PublicPreferenceMismatch); }
        Ok(())
    }

    /// # Errors
    /// Reports database errors when reading the locally stored value.
    pub fn extension_preference_value(
        &self,
        id: &str,
        key: &str,
    ) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM extension_preferences WHERE extension_id=?1 AND pref_id=?2",
                params![id, key],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
    }

    /// Turns an extension on or off without uninstalling it.
    ///
    /// The schema has carried an `enabled` column since the table was
    /// created, and nothing could write it: an extension could be installed
    /// or destroyed, with nothing in between. Disabling is what the owner
    /// wants when something misbehaves but its preferences and secrets are
    /// worth keeping.
    ///
    /// # Errors
    /// Rejects a missing extension, and reports database errors.
    pub fn set_extension_enabled(&self, id: &str, enabled: bool) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE extensions SET enabled=?2 WHERE id=?1",
            params![id, i64::from(enabled)],
        )?;
        if changed == 0 {
            return Err(StoreError::ExtensionNotFound(id.into()));
        }
        Ok(())
    }

    /// The directory an extension may write to, created on demand.
    ///
    /// `uninstall_extension` deletes exactly this path, so it is the only
    /// place an extension's data can live and still be removed with it
    /// (FR-051). Until this existed nothing could ask for it, so the
    /// launcher handed every extension its own install folder as the data
    /// directory the contract promised: notes, caches and state were
    /// written into the owner's copy of the extension's source, where
    /// uninstall never looked.
    ///
    /// # Errors
    /// Returns an error for a store with no path of its own, and any error
    /// from creating the directory.
    pub fn extension_data_dir(&self, id: &str) -> Result<PathBuf, StoreError> {
        let root = self
            .extension_data_root
            .as_ref()
            .ok_or(StoreError::TemporaryExtensionStore)?;
        let dir = root.join(id);
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// # Errors
    /// Rejects a missing extension. Failed external deletion leaves a durable cleanup request.
    pub fn uninstall_extension(
        &self,
        id: &str,
        delete_items: &mut DeleteKeychainItems<'_>,
    ) -> Result<(), StoreError> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        if tx.execute("DELETE FROM extensions WHERE id=?1", [id])? == 0 {
            return Err(StoreError::ExtensionNotFound(id.into()));
        }
        // An empty account cannot be a preference ID and means sweep the entire service.
        tx.execute("DELETE FROM extension_cleanup WHERE extension_id=?1", [id])?;
        tx.execute("INSERT INTO extension_cleanup VALUES(?1,'')", [id])?;
        tx.commit()?;
        self.finish_extension_cleanup(id, delete_items)
    }

    /// # Errors
    /// Reports database errors while discovering interrupted updates and uninstalls on startup.
    pub fn pending_extension_cleanup(&self) -> Result<Vec<String>, StoreError> {
        Ok(self
            .conn
            .prepare("SELECT DISTINCT extension_id FROM extension_cleanup ORDER BY extension_id")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// # Errors
    /// Propagates filesystem, database and credential deletion errors; retrying is safe.
    pub fn finish_extension_cleanup(
        &self,
        id: &str,
        delete_items: &mut DeleteKeychainItems<'_>,
    ) -> Result<(), StoreError> {
        let root = self
            .extension_data_root
            .as_ref()
            .ok_or(StoreError::TemporaryExtensionStore)?;
        // Keep the writer lock until acknowledgment: an old retry must never delete
        // files or credentials belonging to a new installation of the same ID.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let service = format!("com.kestrel.ext.{id}");
        let mut stmt = tx.prepare(
            "SELECT pref_id FROM extension_cleanup WHERE extension_id=?1 ORDER BY pref_id",
        )?;
        for key in stmt.query_map([id], |r| r.get::<_, String>(0))? {
            let key = key?;
            if key.is_empty() {
                delete_items(&service, None)?;
                match fs::remove_dir_all(root.join(id)) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    result => result?,
                }
            } else {
                delete_items(&service, Some(&key))?;
            }
        }
        drop(stmt);
        tx.execute("DELETE FROM extension_cleanup WHERE extension_id=?1", [id])?;
        tx.commit()?;
        Ok(())
    }
}
