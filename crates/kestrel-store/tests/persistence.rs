use std::{fs, process::Command};

use kestrel_store::{Recovery, SnippetDraft, Store, StoreError};
use rusqlite::Connection;
use serde_json::json;
use tempfile::tempdir;

#[test]
fn creates_parent_and_enables_wal() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("Kestrel/kestrel.db");
    let store = Store::open_at(&path).unwrap();
    assert!(store.recovery().is_none());
    let mode: String = Connection::open(path)
        .unwrap()
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
}

#[test]
fn committed_preferences_survive_abrupt_process_exit() {
    const CHILD_DB: &str = "KESTREL_DURABILITY_TEST_CHILD_DB";
    if let Some(path) = std::env::var_os(CHILD_DB) {
        let store = Store::open_at(&path).unwrap();
        for i in 0..8 {
            store
                .set_preference(&i.to_string(), &json!([i, true]))
                .unwrap();
        }
        let writer = Connection::open(path).unwrap();
        writer
            .execute_batch("BEGIN IMMEDIATE; UPDATE preferences SET value='null' WHERE key='0'")
            .unwrap();
        std::process::exit(73);
    }
    let dir = tempdir().unwrap();
    let path = dir.path().join("kestrel.db");
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "committed_preferences_survive_abrupt_process_exit",
        ])
        .env(CHILD_DB, &path)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73));
    let reopened = Store::open_at(path).unwrap();
    for i in 0..8 {
        assert_eq!(
            reopened.preference(&i.to_string()).unwrap(),
            Some(json!([i, true]))
        );
    }
}

#[test]
fn selection_rolls_back_if_either_the_override_or_pruning_fails() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("kestrel.db");
    let mut store = Store::open_at(&path).unwrap();
    store.record_selection("old", "history", 0).unwrap();
    let inspect = Connection::open(&path).unwrap();
    for trigger in [
        "BEFORE INSERT ON usage WHEN NEW.query='exact'",
        "BEFORE DELETE ON usage",
    ] {
        inspect
            .execute_batch(&format!(
                "CREATE TRIGGER fault {trigger} BEGIN SELECT RAISE(ABORT,'fault'); END"
            ))
            .unwrap();
        assert!(store.record_selection("new", "exact", 10_000_000).is_err());
        assert_eq!(store.usage_for_query("exact").unwrap(), []);
        let global = store.usage_for_query("").unwrap();
        assert_eq!(global.len(), 1);
        assert_eq!(global[0].item_id, "old");
        assert_eq!(store.usage_for_query("history").unwrap().len(), 1);
        inspect.execute_batch("DROP TRIGGER fault").unwrap();
    }
}

#[test]
fn decay_updates_both_keys_once_and_prunes_only_below_floor() {
    const WEEK: i64 = 604_800;
    let dir = tempdir().unwrap();
    let mut store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
    store.record_selection("expired", "before", 0).unwrap();
    store.record_selection("keep", "Exact", WEEK).unwrap();
    store.record_selection("keep", "Exact", 2 * WEEK).unwrap();
    let exact = store.usage_for_query("Exact").unwrap();
    assert_eq!(exact.len(), 1);
    assert!((exact[0].score - 1.5).abs() < f64::EPSILON);
    assert_eq!(exact[0].last_used_at, 2 * WEEK);
    assert_eq!(store.usage_for_query("exact").unwrap(), []);
    store.record_selection("empty", "", 7 * WEEK).unwrap();
    assert_eq!(store.usage_for_query("before").unwrap(), []);
    assert_eq!(store.usage_for_query("Exact").unwrap(), exact);
    let globals = store.usage_for_query("").unwrap();
    assert_eq!(globals.len(), 2);
    for (item, expected) in [("keep", 1.5), ("empty", 1.0)] {
        let row = globals.iter().find(|r| r.item_id == item).unwrap();
        assert!((row.score - expected).abs() < f64::EPSILON);
    }
}

#[test]
fn folded_alias_conflict_preserves_original_target() {
    let dir = tempdir().unwrap();
    let store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
    store.add_alias("Straße", "first").unwrap();
    assert!(matches!(
        store.add_alias("STRASSE", "other"),
        Err(StoreError::DuplicateAlias(_))
    ));
    assert_eq!(
        store.resolve_alias("strasse").unwrap().as_deref(),
        Some("first")
    );
    for invalid in ["", " prefix", "suffix\t"] {
        assert!(matches!(
            store.add_alias(invalid, "x"),
            Err(StoreError::InvalidAlias)
        ));
    }
}

#[test]
fn newer_schema_is_named_and_left_intact() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("kestrel.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT); INSERT INTO meta VALUES('schema_version','99')").unwrap();
    assert!(matches!(
        Store::open_at(path),
        Err(StoreError::NewerSchemaVersion {
            found: 99,
            supported: 4
        })
    ));
    let version: String = conn
        .query_row(
            "SELECT value FROM meta WHERE key='schema_version'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(version, "99");
}

#[test]
fn corrupted_file_is_preserved_and_replaced_with_a_durable_empty_store() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("kestrel.db");
    fs::write(&path, b"damaged database").unwrap();
    let mut store = Store::open_at(&path).unwrap();
    let Some(Recovery::Replaced { backup, .. }) = store.recovery() else {
        panic!("missing backup location")
    };
    assert_eq!(
        fs::read(backup.join("kestrel.db")).unwrap(),
        b"damaged database"
    );
    assert_eq!(store.preference("new").unwrap(), None);
    assert_eq!(store.list_snippets().unwrap(), []);
    let snippet = store
        .create_snippet(SnippetDraft {
            name: "After recovery",
            body: "Saved",
            keyword: None,
            group_label: None,
        })
        .unwrap();
    store.set_preference("new", &json!({"limit":8})).unwrap();
    drop(store);
    let reopened = Store::open_at(path).unwrap();
    assert!(reopened.recovery().is_none());
    assert_eq!(reopened.list_snippets().unwrap(), [snippet]);
    assert_eq!(
        reopened.preference("new").unwrap(),
        Some(json!({"limit":8}))
    );
}

#[test]
fn inaccessible_path_reports_temporary_storage_and_remains_usable() {
    let dir = tempdir().unwrap();
    let parent = dir.path().join("file");
    fs::write(&parent, "obstruction").unwrap();
    let store = Store::open_at(parent.join("kestrel.db")).unwrap();
    assert!(matches!(store.recovery(), Some(Recovery::Temporary { .. })));
    store.add_alias("e", "editor").unwrap();
    assert_eq!(store.resolve_alias("e").unwrap().as_deref(), Some("editor"));
    assert_eq!(fs::read_to_string(parent).unwrap(), "obstruction");
}

#[test]
fn expansion_settings_default_safely_and_survive_reopen() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("kestrel.db");
    let store = Store::open_at(&path).unwrap();

    // An install nobody has configured must already decline the applications
    // research found unreliable; this is the property FR-032 depends on.
    assert!(store.expansion_enabled().unwrap());
    let shipped = store.expansion_exclusions().unwrap();
    assert!(shipped.iter().any(|id| id == "com.microsoft.VSCode"));
    assert_eq!(
        shipped.len(),
        kestrel_store::DEFAULT_EXPANSION_EXCLUSIONS.len()
    );

    store.set_expansion_enabled(false).unwrap();
    store
        .set_expansion_exclusions(&["com.example.Editor".to_owned()])
        .unwrap();
    drop(store);

    let reopened = Store::open_at(&path).unwrap();
    assert!(!reopened.expansion_enabled().unwrap());
    assert_eq!(
        reopened.expansion_exclusions().unwrap(),
        ["com.example.Editor"]
    );

    // Clearing the list is a deliberate choice, so the shipped defaults must
    // not quietly come back and start declining applications again.
    reopened.set_expansion_exclusions(&[]).unwrap();
    assert_eq!(
        reopened.expansion_exclusions().unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn aliases_can_be_listed_and_removed_by_the_name_they_were_given() {
    let dir = tempdir().unwrap();
    let store = Store::open_at(dir.path().join("kestrel.db")).unwrap();

    store.add_alias("Mail", "com.apple.mail").unwrap();
    store.add_alias("Straße", "com.example.street").unwrap();

    // Stored folded, which is also the form that matches what is typed.
    assert_eq!(
        store.list_aliases().unwrap(),
        [
            ("mail".to_owned(), "com.apple.mail".to_owned()),
            ("strasse".to_owned(), "com.example.street".to_owned()),
        ]
    );

    // Removal folds too, so an alias goes away when named the way it was
    // assigned rather than the way it ended up stored.
    store.remove_alias("STRASSE").unwrap();
    assert_eq!(
        store.list_aliases().unwrap(),
        [("mail".to_owned(), "com.apple.mail".to_owned())]
    );
}

#[test]
fn removing_an_alias_that_was_never_assigned_says_so() {
    let dir = tempdir().unwrap();
    let store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
    // Reporting success would tell the owner something was removed when
    // nothing was, and they would stop looking for why it still matches.
    assert!(matches!(
        store.remove_alias("absent"),
        Err(StoreError::UnknownAlias(_))
    ));
}
