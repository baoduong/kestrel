//! Kestrel's own appearance, independent of the system setting (FR-053).

use kestrel_store::{Store, StoreError};
use serde_json::Value;

const APPEARANCE_KEY: &str = "appearance";

/// Spec.md's "small set of built-in presets" beyond light and dark names no
/// concrete preset anywhere in spec.md, research.md or data-model.md, so
/// only the three documented, concrete options are implemented here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppearanceMode {
    #[default]
    System,
    Light,
    Dark,
}

impl AppearanceMode {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    const fn storage_key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.storage_key() == raw)
    }
}

/// A stored value of the wrong shape falls back to the default rather than
/// failing, matching `expansion_enabled`'s resilience: a hand-edited
/// database must not stop Kestrel from starting.
#[must_use]
pub fn read_appearance(store: &Store) -> AppearanceMode {
    store
        .preference(APPEARANCE_KEY)
        .ok()
        .flatten()
        .and_then(|value| value.as_str().and_then(AppearanceMode::parse))
        .unwrap_or_default()
}

/// # Errors
/// Reports database errors.
pub fn write_appearance(store: &Store, mode: AppearanceMode) -> Result<(), StoreError> {
    store.set_preference(
        APPEARANCE_KEY,
        &Value::String(mode.storage_key().to_owned()),
    )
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
    fn appearance_falls_back_to_system_when_unset_or_malformed() {
        let (_dir, store) = store();
        assert_eq!(read_appearance(&store), AppearanceMode::System);
        store
            .set_preference(APPEARANCE_KEY, &json!("not-a-mode"))
            .unwrap();
        assert_eq!(read_appearance(&store), AppearanceMode::System);
    }

    #[test]
    fn appearance_round_trips_every_mode() {
        let (_dir, store) = store();
        for mode in AppearanceMode::ALL {
            write_appearance(&store, mode).unwrap();
            assert_eq!(read_appearance(&store), mode);
        }
    }
}
