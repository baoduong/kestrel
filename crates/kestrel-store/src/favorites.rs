use rusqlite::{OptionalExtension, params};

use crate::{Store, StoreError};

/// `item_id` is the corpus identifier, the same string `usage` records, so a
/// favourite and a selection are talking about the same thing. `position`
/// keeps the owner's order rather than imposing alphabetical or recency:
/// a favourite is a place on a shelf, and a shelf that rearranges itself is
/// one you have to search.
pub(crate) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS favorites (
    item_id TEXT PRIMARY KEY,
    position INTEGER NOT NULL,
    added_at TEXT NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS favorites_position ON favorites(position)";

impl Store {
    /// Whether this item is one the owner pinned.
    ///
    /// # Errors
    /// Reports a database failure rather than guessing, because guessing
    /// `false` would silently offer to add something already there.
    pub fn is_favorite(&self, item_id: &str) -> Result<bool, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM favorites WHERE item_id=?1",
                [item_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Pins an item, or does nothing if it is already pinned.
    ///
    /// New favourites go to the end: the owner added it last and has no
    /// reason to expect it first.
    ///
    /// # Errors
    /// Any database failure.
    pub fn add_favorite(&self, item_id: &str, now: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO favorites(item_id, position, added_at)
             VALUES(?1, (SELECT COALESCE(MAX(position), -1) + 1 FROM favorites), ?2)",
            params![item_id, now],
        )?;
        Ok(())
    }

    /// Unpins an item. Removing one that is not there is success: the state
    /// the caller asked for is the state that holds.
    ///
    /// # Errors
    /// Any database failure.
    pub fn remove_favorite(&self, item_id: &str) -> Result<(), StoreError> {
        self.conn
            .execute("DELETE FROM favorites WHERE item_id=?1", [item_id])?;
        Ok(())
    }

    /// Flips an item's state and reports what it became, so the caller can
    /// say what happened without asking again.
    ///
    /// # Errors
    /// Any database failure.
    pub fn toggle_favorite(&self, item_id: &str, now: i64) -> Result<bool, StoreError> {
        if self.is_favorite(item_id)? {
            self.remove_favorite(item_id)?;
            Ok(false)
        } else {
            self.add_favorite(item_id, now)?;
            Ok(true)
        }
    }

    /// The pinned items in the owner's order.
    ///
    /// # Errors
    /// Any database failure.
    pub fn list_favorites(&self) -> Result<Vec<String>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT item_id FROM favorites ORDER BY position")?;
        Ok(stmt
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use crate::Store;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = Store::open_at(dir.path().join("kestrel.db")).expect("the store should open");
        (dir, store)
    }

    #[test]
    fn toggling_reports_what_it_became_and_survives_a_reopen() {
        let (dir, store) = store();
        let path = dir.path().join("kestrel.db");

        assert!(store.toggle_favorite("app:com.apple.Safari", 10).unwrap());
        assert!(store.is_favorite("app:com.apple.Safari").unwrap());
        drop(store);

        // Pinning something and finding it gone after a restart would be
        // worse than not having pinned it.
        let store = Store::open_at(&path).expect("the store should reopen");
        assert_eq!(store.list_favorites().unwrap(), ["app:com.apple.Safari"]);
        assert!(!store.toggle_favorite("app:com.apple.Safari", 20).unwrap());
        assert_eq!(store.list_favorites().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn favourites_keep_the_order_they_were_added_in() {
        // A shelf that rearranges itself is one you have to search, which
        // is what pinning exists to avoid.
        let (_dir, store) = store();
        for (index, id) in ["app:a", "app:b", "app:c"].iter().enumerate() {
            store
                .add_favorite(id, i64::try_from(index).unwrap())
                .unwrap();
        }
        assert_eq!(store.list_favorites().unwrap(), ["app:a", "app:b", "app:c"]);

        // Unpinning the middle one must not reshuffle the rest.
        store.remove_favorite("app:b").unwrap();
        assert_eq!(store.list_favorites().unwrap(), ["app:a", "app:c"]);
    }

    #[test]
    fn pinning_twice_is_not_two_entries() {
        let (_dir, store) = store();
        store.add_favorite("app:a", 1).unwrap();
        store.add_favorite("app:a", 2).unwrap();
        assert_eq!(store.list_favorites().unwrap().len(), 1);
    }
}
