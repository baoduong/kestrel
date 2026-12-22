//! data-model.md: `Quicklink.id` identifies a record independently of `Quicklink.name`;
//! `Quicklink.destination` is the template and `Quicklink.opens_with` its optional handler.

use rusqlite::{OptionalExtension, Row, params};

use crate::{Store, StoreError};
use kestrel_core::QuicklinkDestination;

pub(crate) const SCHEMA: &str = "CREATE TABLE quicklinks (
    id TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) ||
        '-4' || substr(hex(randomblob(2)),2) || '-' || substr('89ab',(random() & 3)+1,1) ||
        substr(hex(randomblob(2)),2) || '-' || hex(randomblob(6)))),
    name TEXT NOT NULL CHECK(name <> ''), destination TEXT NOT NULL, opens_with TEXT,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()), updated_at INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT";

#[derive(Debug, PartialEq, Eq)]
pub struct Quicklink {
    pub id: String,
    pub name: String,
    pub destination: String,
    pub opens_with: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct QuicklinkDraft<'a> {
    pub name: &'a str,
    pub destination: &'a str,
    pub opens_with: Option<&'a str>,
}

impl QuicklinkDraft<'_> {
    fn validate(&self) -> Result<(), StoreError> {
        if self.name.is_empty() {
            return Err(StoreError::InvalidQuicklinkName);
        }
        QuicklinkDestination::parse(self.destination)?;
        Ok(())
    }
}

impl Quicklink {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            name: row.get("name")?,
            destination: row.get("destination")?,
            opens_with: row.get("opens_with")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }
}

impl Store {
    /// # Errors
    /// Rejects invalid names or destinations and reports database errors.
    pub fn create_quicklink(&self, draft: QuicklinkDraft<'_>) -> Result<Quicklink, StoreError> {
        draft.validate()?;
        Ok(self.conn.query_row(
            "INSERT INTO quicklinks(name,destination,opens_with) VALUES(?1,?2,?3) RETURNING *",
            params![draft.name, draft.destination, draft.opens_with],
            Quicklink::from_row,
        )?)
    }

    /// # Errors
    /// As for creation; also rejects a missing quicklink.
    pub fn update_quicklink(
        &self,
        id: &str,
        draft: QuicklinkDraft<'_>,
    ) -> Result<Quicklink, StoreError> {
        draft.validate()?;
        self.conn.query_row(
            "UPDATE quicklinks SET name=?1,destination=?2,opens_with=?3,updated_at=unixepoch() WHERE id=?4 RETURNING *",
            params![draft.name, draft.destination, draft.opens_with, id], Quicklink::from_row,
        ).optional()?.ok_or_else(|| StoreError::QuicklinkNotFound(id.into()))
    }

    /// # Errors
    /// Reports database errors when looking up the quicklink.
    pub fn quicklink(&self, id: &str) -> Result<Option<Quicklink>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT * FROM quicklinks WHERE id=?1",
                [id],
                Quicklink::from_row,
            )
            .optional()?)
    }

    /// # Errors
    /// Reports database errors when reading the quicklinks.
    pub fn list_quicklinks(&self) -> Result<Vec<Quicklink>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM quicklinks ORDER BY name,id")?;
        Ok(stmt
            .query_map([], Quicklink::from_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// # Errors
    /// Rejects a missing quicklink and reports database errors.
    pub fn delete_quicklink(&self, id: &str) -> Result<(), StoreError> {
        if self
            .conn
            .execute("DELETE FROM quicklinks WHERE id=?1", [id])?
            == 0
        {
            return Err(StoreError::QuicklinkNotFound(id.into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: QuicklinkDraft<'static> = QuicklinkDraft {
        name: "Tìm kiếm",
        destination: "https://example.org/?q={query}",
        opens_with: Some("org.example.browser"),
    };

    #[test]
    fn upgrading_version_two_preserves_existing_data_and_persists_quicklinks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kestrel.db");
        let old = Store::open_at(&path).unwrap();
        old.add_alias("mail", "Mail.app").unwrap();
        old.conn
            .execute_batch(
                "DROP TABLE quicklinks; UPDATE meta SET value='2' WHERE key='schema_version'",
            )
            .unwrap();
        drop(old);
        let store = Store::open_at(&path).unwrap();
        assert_eq!(
            store.resolve_alias("mail").unwrap().as_deref(),
            Some("Mail.app")
        );
        let row = store.create_quicklink(SEARCH).unwrap();
        assert_eq!(row.name, SEARCH.name);
        assert_eq!(row.destination, SEARCH.destination);
        assert_eq!(row.opens_with.as_deref(), SEARCH.opens_with);
        drop(store);
        assert_eq!(
            Store::open_at(path).unwrap().list_quicklinks().unwrap(),
            [row]
        );
    }

    #[test]
    fn editing_and_deleting_a_link_use_its_id_even_when_names_match() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
        let original = store.create_quicklink(SEARCH).unwrap();
        let second = store.create_quicklink(SEARCH).unwrap();
        let edit = QuicklinkDraft {
            destination: "/Hồ sơ/{query}",
            opens_with: None,
            ..SEARCH
        };
        let updated = store.update_quicklink(&second.id, edit).unwrap();
        assert_eq!(updated.id, second.id);
        assert_eq!(updated.created_at, second.created_at);
        assert_eq!(updated.destination, edit.destination);
        assert_eq!(updated.opens_with, None);
        store.delete_quicklink(&second.id).unwrap();
        assert_eq!(store.quicklink(&second.id).unwrap(), None);
        assert_eq!(store.list_quicklinks().unwrap(), [original]);
        assert!(matches!(
            store.update_quicklink(&second.id, edit),
            Err(StoreError::QuicklinkNotFound(_))
        ));
    }

    #[test]
    fn invalid_drafts_cannot_create_or_overwrite_a_quicklink() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
        let row = store.create_quicklink(SEARCH).unwrap();
        assert!(matches!(
            store.create_quicklink(QuicklinkDraft { name: "", ..SEARCH }),
            Err(StoreError::InvalidQuicklinkName)
        ));
        for destination in ["relative/path", "/{query}/{query}"] {
            let draft = QuicklinkDraft {
                destination,
                ..SEARCH
            };
            assert!(matches!(
                store.create_quicklink(draft),
                Err(StoreError::InvalidQuicklinkDestination(_))
            ));
            assert!(matches!(
                store.update_quicklink(&row.id, draft),
                Err(StoreError::InvalidQuicklinkDestination(_))
            ));
        }
        assert_eq!(store.list_quicklinks().unwrap(), [row]);
    }
}
