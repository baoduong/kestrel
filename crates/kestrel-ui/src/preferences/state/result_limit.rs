//! How many results the list shows per query (FR-053).

use kestrel_store::{Store, StoreError};
use serde_json::Value;

const RESULT_LIMIT_KEY: &str = "result_limit";

/// Bounded by `results::VISIBLE_ROWS`: `ResultList` builds exactly that many
/// label rows at construction, so a stored value outside that range is not
/// a smaller feature request, it is a number the list physically cannot
/// render. `tests` below locks `MAX` to the real constant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ResultLimit(u8);

impl ResultLimit {
    /// Mirrors `crate::results::VISIBLE_ROWS`; kept as a literal rather than
    /// a `usize as u8` cast so this stays usable in a `const` position, and
    /// locked to the real constant by a test instead.
    pub const MAX: u8 = 8;
    pub const DEFAULT: Self = Self(Self::MAX);

    #[must_use]
    pub fn clamped(value: u8) -> Self {
        Self(value.clamp(1, Self::MAX))
    }

    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

#[must_use]
pub fn read_result_limit(store: &Store) -> ResultLimit {
    store
        .preference(RESULT_LIMIT_KEY)
        .ok()
        .flatten()
        .and_then(|value| value.as_u64())
        .and_then(|value| u8::try_from(value).ok())
        .map_or(ResultLimit::DEFAULT, ResultLimit::clamped)
}

/// # Errors
/// Reports database errors.
pub fn write_result_limit(store: &Store, limit: ResultLimit) -> Result<(), StoreError> {
    store.set_preference(RESULT_LIMIT_KEY, &Value::from(limit.get()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kestrel_store::Store;
    use serde_json::json;
    use tempfile::TempDir;

    fn store() -> (TempDir, Store) {
        let dir = TempDir::new().unwrap();
        let store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
        (dir, store)
    }

    #[test]
    fn result_limit_max_matches_the_result_lists_actual_row_count() {
        assert_eq!(usize::from(ResultLimit::MAX), crate::results::VISIBLE_ROWS);
    }

    #[test]
    fn result_limit_clamps_into_the_row_count_the_list_can_render() {
        assert_eq!(ResultLimit::clamped(0).get(), 1);
        assert_eq!(ResultLimit::clamped(1).get(), 1);
        assert_eq!(ResultLimit::clamped(8).get(), 8);
        assert_eq!(ResultLimit::clamped(200).get(), ResultLimit::MAX);
    }

    #[test]
    fn result_limit_round_trips_and_clamps_an_out_of_range_stored_value() {
        let (_dir, store) = store();
        assert_eq!(read_result_limit(&store), ResultLimit::DEFAULT);
        write_result_limit(&store, ResultLimit::clamped(3)).unwrap();
        assert_eq!(read_result_limit(&store).get(), 3);
        store.set_preference(RESULT_LIMIT_KEY, &json!(250)).unwrap();
        assert_eq!(read_result_limit(&store).get(), ResultLimit::MAX);
    }
}
