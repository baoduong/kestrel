use std::{collections::BTreeSet, fs, io};

use kestrel_store::{
    Store, StoreError,
    extensions::{
        ExtensionDraft,
        PreferenceKind::{self, Public, Secret},
        PublicKind,
    },
};
use rusqlite::{Connection, ErrorCode};
use tempfile::tempdir;

const NOTES: ExtensionDraft<'static> = ExtensionDraft {
    id: "dev.example.notes",
    name: "Ghi chú tiếng Việt",
    version: "1.0.0",
    install_path: "/Extensions/Notes",
    schema_version: 1,
};
const PREFS: &[(&str, PreferenceKind)] =
    &[("title", Public(PublicKind::String)), ("token", Secret)];

fn unexpected_cleanup(_: &str, _: Option<&str>) -> Result<(), StoreError> {
    panic!("unexpected Keychain cleanup")
}

#[test]
fn upgrading_version_three_preserves_aliases_and_round_trips_a_vietnamese_extension_name() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("kestrel.db");
    let old = Store::open_at(&path).unwrap();
    old.add_alias("mail", "Mail.app").unwrap();
    drop(old);
    Connection::open(&path).unwrap().execute_batch("DROP TABLE extension_cleanup; DROP TABLE extension_preferences; DROP TABLE extensions; UPDATE meta SET value='3' WHERE key='schema_version'").unwrap();
    let mut store = Store::open_at(&path).unwrap();
    store
        .install_or_update_extension(NOTES, PREFS, &mut unexpected_cleanup)
        .unwrap();
    drop(store);
    let reopened = Store::open_at(path).unwrap();
    assert_eq!(
        reopened.resolve_alias("mail").unwrap().as_deref(),
        Some("Mail.app")
    );
    let rows = reopened.list_extensions().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, NOTES.name);
    assert!(rows[0].enabled);
    assert_eq!(rows[0].last_error, None);
}

#[test]
fn secret_declarations_reject_public_values_even_through_direct_sql() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("kestrel.db");
    let mut store = Store::open_at(&path).unwrap();
    store
        .install_or_update_extension(NOTES, PREFS, &mut unexpected_cleanup)
        .unwrap();
    assert!(matches!(
        store.set_public_extension_preference(NOTES.id, "token", PublicKind::String, "sample"),
        Err(StoreError::PublicPreferenceMismatch)
    ));
    let db = Connection::open(path).unwrap();
    let err = db
        .execute(
            "UPDATE extension_preferences SET value='sample' WHERE pref_id='token'",
            [],
        )
        .unwrap_err();
    assert_eq!(
        err.sqlite_error_code(),
        Some(ErrorCode::ConstraintViolation)
    );
    assert_eq!(
        db.query_row(
            "SELECT value FROM extension_preferences WHERE pref_id='token'",
            [],
            |r| r.get::<_, Option<String>>(0)
        )
        .unwrap(),
        None
    );
}

#[test]
fn an_update_keeps_matching_preferences_removes_obsolete_ones_and_resets_changed_types() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("kestrel.db");
    let mut store = Store::open_at(&path).unwrap();
    let initial = [
        PREFS[0],
        PREFS[1],
        ("limit", Public(PublicKind::String)),
        ("old", Public(PublicKind::String)),
        ("kept_secret", Secret),
        ("old_secret", Secret),
    ];
    store
        .install_or_update_extension(NOTES, &initial, &mut unexpected_cleanup)
        .unwrap();
    for key in ["title", "limit", "old"] {
        store
            .set_public_extension_preference(NOTES.id, key, PublicKind::String, "mới")
            .unwrap();
    }
    let mut accounts = BTreeSet::from([
        "token".to_owned(),
        "old_secret".into(),
        "kept_secret".into(),
    ]);
    let next = [
        PREFS[0],
        ("token", Public(PublicKind::String)),
        ("kept_secret", Secret),
        ("limit", Public(PublicKind::Integer)),
    ];
    store
        .install_or_update_extension(
            ExtensionDraft {
                version: "2.0.0",
                install_path: "/New",
                ..NOTES
            },
            &next,
            &mut |service, key| {
                assert_eq!(service, "com.kestrel.ext.dev.example.notes");
                accounts.remove(key.unwrap());
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(accounts, BTreeSet::from(["kept_secret".into()]));
    assert_eq!(
        store
            .extension_preference_value(NOTES.id, "title")
            .unwrap()
            .as_deref(),
        Some("mới")
    );
    assert_eq!(
        store.extension_preference_value(NOTES.id, "limit").unwrap(),
        None
    );
    assert!(matches!(
        store.set_public_extension_preference(NOTES.id, "old", PublicKind::String, "x"),
        Err(StoreError::PublicPreferenceMismatch)
    ));
    let rows = store.list_extensions().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].version, "2.0.0");
    assert_eq!(rows[0].install_path, "/New");
}

#[test]
fn interrupted_uninstall_stays_hidden_until_cleanup_finishes_and_reinstall_starts_fresh() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("kestrel.db");
    let mut store = Store::open_at(&path).unwrap();
    store
        .install_or_update_extension(NOTES, PREFS, &mut unexpected_cleanup)
        .unwrap();
    store
        .set_public_extension_preference(NOTES.id, "title", PublicKind::String, "private")
        .unwrap();
    let data = dir.path().join("ext").join(NOTES.id);
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("cached"), "cached").unwrap();
    assert!(matches!(
        store.uninstall_extension(NOTES.id, &mut |_, _| Err(io::Error::other("locked").into())),
        Err(StoreError::Io(_))
    ));
    drop(store);
    let mut store = Store::open_at(&path).unwrap();
    assert_eq!(store.list_extensions().unwrap(), []);
    assert_eq!(store.pending_extension_cleanup().unwrap(), [NOTES.id]);
    assert!(matches!(
        store.install_or_update_extension(NOTES, PREFS, &mut unexpected_cleanup),
        Err(StoreError::ExtensionCleanupPending(_))
    ));
    let mut accounts = BTreeSet::from(["token", "orphan"]);
    store
        .finish_extension_cleanup(NOTES.id, &mut |service, key| {
            assert_eq!(service, "com.kestrel.ext.dev.example.notes");
            assert_eq!(key, None);
            accounts.clear();
            Ok(())
        })
        .unwrap();
    assert!(accounts.is_empty());
    assert!(!data.exists());
    assert_eq!(
        store.pending_extension_cleanup().unwrap(),
        Vec::<String>::new()
    );
    store
        .install_or_update_extension(NOTES, PREFS, &mut unexpected_cleanup)
        .unwrap();
    assert_eq!(
        store.extension_preference_value(NOTES.id, "title").unwrap(),
        None
    );
}

#[test]
fn invalid_extension_identity_and_unsupported_manifest_versions_cannot_be_installed() {
    let dir = tempdir().unwrap();
    let mut store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
    for id in ["../escape", "name", "a..b", "Upper.case"] {
        assert!(matches!(
            store.install_or_update_extension(
                ExtensionDraft { id, ..NOTES },
                PREFS,
                &mut unexpected_cleanup
            ),
            Err(StoreError::InvalidExtensionId(_))
        ));
    }
    assert!(matches!(
        store.install_or_update_extension(
            ExtensionDraft {
                schema_version: 2,
                ..NOTES
            },
            PREFS,
            &mut unexpected_cleanup
        ),
        Err(StoreError::UnsupportedManifestVersion(2))
    ));
    assert_eq!(store.list_extensions().unwrap(), []);
}

#[test]
fn an_extension_can_be_disabled_and_re_enabled_without_losing_anything() {
    let dir = tempdir().unwrap();
    let mut store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
    store
        .install_or_update_extension(NOTES, PREFS, &mut unexpected_cleanup)
        .unwrap();

    let installed = |store: &Store| {
        store
            .list_extensions()
            .unwrap()
            .into_iter()
            .find(|e| e.id == NOTES.id)
            .expect("the extension should still be installed")
    };

    assert!(installed(&store).enabled, "a fresh install is enabled");

    store.set_extension_enabled(NOTES.id, false).unwrap();
    let off = installed(&store);
    assert!(!off.enabled);
    // Disabling is the middle ground between running and destroying, so what
    // the owner configured has to survive it.
    assert_eq!(off.name, "Ghi chú tiếng Việt");
    assert_eq!(
        store.extension_preference_value(NOTES.id, "title").unwrap(),
        None
    );

    store.set_extension_enabled(NOTES.id, true).unwrap();
    assert!(installed(&store).enabled);
}

#[test]
fn enabling_an_extension_that_is_not_installed_is_refused() {
    let dir = tempdir().unwrap();
    let store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
    assert!(matches!(
        store.set_extension_enabled("dev.example.absent", true),
        Err(StoreError::ExtensionNotFound(_))
    ));
}
