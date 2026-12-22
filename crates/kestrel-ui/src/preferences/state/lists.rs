//! Excluded applications and folders (FR-014), and snippet-expansion
//! exclusions (FR-032): three lists sharing one shape and one widget
//! (`list_editor.rs`), kept as distinct preferences because they govern
//! different features.

use kestrel_store::{Store, StoreError};
use serde_json::Value;

const EXCLUDED_APP_IDS_KEY: &str = "search.excluded_app_ids";
const EXCLUDED_FOLDERS_KEY: &str = "search.excluded_folders";

/// Which exclusion list a `ListSection` edits.
///
/// `ExpansionExclusions` reuses `kestrel_store`'s own typed helpers, already
/// shipping with a pre-populated default (FR-032); the other two are new
/// keys with no default, since FR-014 names no application or folder Kestrel
/// should exclude out of the box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StringListKind {
    ExcludedApplications,
    ExcludedFolders,
    ExpansionExclusions,
}

impl StringListKind {
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::ExcludedApplications => "Excluded Applications",
            Self::ExcludedFolders => "Excluded Folders",
            Self::ExpansionExclusions => "Don't Expand Snippets In",
        }
    }

    /// Placeholder text for the add-entry field, naming the expected shape
    /// so a validation error is never the first thing the owner sees.
    #[must_use]
    pub const fn placeholder(self) -> &'static str {
        match self {
            Self::ExcludedApplications | Self::ExpansionExclusions => "Bundle identifier",
            Self::ExcludedFolders => "/absolute/path",
        }
    }

    /// Checks and normalizes one entry before it is added.
    ///
    /// # Errors
    /// Names what is wrong with `raw` so the owner can fix it immediately,
    /// rather than silently discarding an entry that will never match
    /// anything.
    pub fn validate(self, raw: &str) -> Result<String, &'static str> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("enter a value before adding it");
        }
        match self {
            Self::ExcludedApplications | Self::ExpansionExclusions => Ok(trimmed.to_owned()),
            Self::ExcludedFolders if trimmed.starts_with('/') => Ok(trimmed.to_owned()),
            Self::ExcludedFolders => {
                Err("folder exclusions need an absolute path, starting with /")
            }
        }
    }
}

#[must_use]
pub fn read_string_list(store: &Store, kind: StringListKind) -> Vec<String> {
    match kind {
        StringListKind::ExcludedApplications => read_plain_list(store, EXCLUDED_APP_IDS_KEY),
        StringListKind::ExcludedFolders => read_plain_list(store, EXCLUDED_FOLDERS_KEY),
        StringListKind::ExpansionExclusions => store.expansion_exclusions().unwrap_or_default(),
    }
}

/// # Errors
/// Reports database errors.
pub fn write_string_list(
    store: &Store,
    kind: StringListKind,
    entries: &[String],
) -> Result<(), StoreError> {
    match kind {
        StringListKind::ExcludedApplications => {
            write_plain_list(store, EXCLUDED_APP_IDS_KEY, entries)
        }
        StringListKind::ExcludedFolders => write_plain_list(store, EXCLUDED_FOLDERS_KEY, entries),
        StringListKind::ExpansionExclusions => store.set_expansion_exclusions(entries),
    }
}

fn read_plain_list(store: &Store, key: &str) -> Vec<String> {
    store
        .preference(key)
        .ok()
        .flatten()
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|entry| entry.as_str().map(ToOwned::to_owned))
        .collect()
}

fn write_plain_list(store: &Store, key: &str, entries: &[String]) -> Result<(), StoreError> {
    let value = Value::Array(entries.iter().cloned().map(Value::String).collect());
    store.set_preference(key, &value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kestrel_store::Store;
    use tempfile::TempDir;

    fn store() -> (TempDir, Store) {
        let dir = TempDir::new().unwrap();
        let store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
        (dir, store)
    }

    #[test]
    fn excluded_applications_and_folders_are_independent_lists() {
        let (_dir, store) = store();
        write_string_list(
            &store,
            StringListKind::ExcludedApplications,
            &["com.example.app".to_owned()],
        )
        .unwrap();
        assert_eq!(
            read_string_list(&store, StringListKind::ExcludedApplications),
            vec!["com.example.app".to_owned()]
        );
        assert_eq!(
            read_string_list(&store, StringListKind::ExcludedFolders),
            Vec::<String>::new()
        );
    }

    #[test]
    fn expansion_exclusions_reuse_kestrel_stores_own_typed_helper_and_its_defaults() {
        let (_dir, store) = store();
        // Unset: the defaults kestrel-store ships pre-populated (FR-032),
        // not an empty list — proving this goes through the real helper
        // rather than a second, independent mechanism.
        assert_eq!(
            read_string_list(&store, StringListKind::ExpansionExclusions),
            kestrel_store::DEFAULT_EXPANSION_EXCLUSIONS
                .iter()
                .map(|s| (*s).to_owned())
                .collect::<Vec<_>>()
        );
        write_string_list(&store, StringListKind::ExpansionExclusions, &[]).unwrap();
        assert_eq!(store.expansion_exclusions().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_folder_exclusion_must_be_an_absolute_path() {
        assert!(
            StringListKind::ExcludedFolders
                .validate("Applications")
                .is_err()
        );
        assert_eq!(
            StringListKind::ExcludedFolders
                .validate("/Applications/Old")
                .unwrap(),
            "/Applications/Old"
        );
    }

    #[test]
    fn an_empty_or_blank_entry_is_rejected_for_every_list_kind() {
        for kind in [
            StringListKind::ExcludedApplications,
            StringListKind::ExcludedFolders,
            StringListKind::ExpansionExclusions,
        ] {
            assert!(kind.validate("").is_err());
            assert!(kind.validate("   ").is_err());
        }
    }
}
