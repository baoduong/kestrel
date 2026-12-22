use kestrel_store::{SnippetDraft, Store, StoreError};
use rusqlite::Connection;
use tempfile::tempdir;

const REPLY: SnippetDraft<'static> = SnippetDraft {
    name: "Standard reply",
    body: "Hello {cursor}!\nToday: {date}",
    keyword: Some("ré"),
    group_label: Some("Mail"),
};

#[test]
fn snippet_round_trip_and_edit_preserve_identity_and_creation_time() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("kestrel.db");
    let mut store = Store::open_at(&path).unwrap();
    let original = store.create_snippet(REPLY).unwrap();
    assert_eq!(original.name, REPLY.name);
    assert_eq!(original.body, REPLY.body);
    assert_eq!(original.keyword.as_deref(), REPLY.keyword);
    assert_eq!(original.group_label.as_deref(), REPLY.group_label);
    assert_eq!(original.created_at, original.updated_at);
    assert!(original.created_at > 0);
    let id = original.id.clone();
    drop(store);
    let mut reopened = Store::open_at(&path).unwrap();
    assert_eq!(reopened.snippet(&id).unwrap(), Some(original));
    Connection::open(path)
        .unwrap()
        .execute(
            "UPDATE snippets SET created_at=1,updated_at=2 WHERE id=?1",
            [&id],
        )
        .unwrap();
    let edit = reopened
        .update_snippet(
            &id,
            SnippetDraft {
                name: "Edited",
                body: "New text",
                group_label: None,
                ..REPLY
            },
        )
        .unwrap();
    assert_eq!(edit.id, id);
    assert_eq!(edit.created_at, 1);
    assert!(edit.updated_at > 2);
    assert_eq!(edit.keyword.as_deref(), REPLY.keyword);
    assert_eq!(edit.name, "Edited");
    assert_eq!(edit.body, "New text");
    assert_eq!(edit.group_label, None);
    assert_eq!(reopened.list_snippets().unwrap(), [edit]);
}

#[test]
fn conflicting_create_and_update_name_the_owner_and_leave_both_records_intact() {
    let dir = tempdir().unwrap();
    let mut store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
    let owner = store.create_snippet(REPLY).unwrap();
    let other = store
        .create_snippet(SnippetDraft {
            name: "Other",
            keyword: None,
            ..REPLY
        })
        .unwrap();
    let conflict = SnippetDraft {
        name: "Rejected",
        ..REPLY
    };
    for error in [
        store.create_snippet(conflict),
        store.update_snippet(&other.id, conflict),
    ] {
        let error = error.unwrap_err();
        assert!(matches!(error, StoreError::DuplicateSnippetKeyword { .. }));
        assert!(error.to_string().contains(REPLY.name));
    }
    assert_eq!(store.list_snippets().unwrap(), [other, owner]);
}

#[test]
fn invalid_names_and_keywords_are_rejected_without_saving() {
    let dir = tempdir().unwrap();
    let mut store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
    assert!(matches!(
        store.create_snippet(SnippetDraft { name: "", ..REPLY }),
        Err(StoreError::InvalidSnippetName)
    ));
    for keyword in ["", "a", "é", " ab", "a\tb", "ab\n", "a\u{a0}b"] {
        assert!(matches!(
            store.create_snippet(SnippetDraft {
                keyword: Some(keyword),
                ..REPLY
            }),
            Err(StoreError::InvalidSnippetKeyword)
        ));
    }
    assert_eq!(store.list_snippets().unwrap(), []);
}

#[test]
fn copies_share_content_but_have_independent_ids_and_unassigned_keywords() {
    let dir = tempdir().unwrap();
    let mut store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
    let source = store.create_snippet(REPLY).unwrap();
    let copy = store.duplicate_snippet(&source.id).unwrap();
    let second = store.duplicate_snippet(&copy.id).unwrap();
    assert_ne!(source.id, copy.id);
    assert_ne!(copy.id, second.id);
    assert_eq!(copy.name, source.name);
    assert_eq!(copy.body, source.body);
    assert_eq!(copy.group_label, source.group_label);
    assert_eq!(copy.keyword, None);
    assert_eq!(second.keyword, None);
    store.delete_snippet(&copy.id).unwrap();
    assert_eq!(store.snippet(&copy.id).unwrap(), None);
    assert_eq!(store.snippet(&source.id).unwrap(), Some(source));
    assert_eq!(store.snippet(&second.id).unwrap(), Some(second));
}

#[test]
fn upgrading_version_one_keeps_existing_records() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("kestrel.db");
    let old = Store::open_at(&path).unwrap();
    old.add_alias("mail", "Mail.app").unwrap();
    drop(old);
    Connection::open(&path)
        .unwrap()
        .execute_batch("DROP TABLE quicklinks; DROP TABLE snippets; UPDATE meta SET value='1' WHERE key='schema_version'")
        .unwrap();
    let mut upgraded = Store::open_at(path).unwrap();
    assert!(upgraded.recovery().is_none());
    assert_eq!(
        upgraded.resolve_alias("mail").unwrap().as_deref(),
        Some("Mail.app")
    );
    let snippet = upgraded.create_snippet(REPLY).unwrap();
    assert_eq!(upgraded.list_snippets().unwrap(), [snippet]);
}

#[test]
fn a_keyword_that_would_shadow_or_be_shadowed_is_rejected() {
    let dir = tempdir().unwrap();
    let mut store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
    store.create_snippet(REPLY).unwrap();
    store
        .create_snippet(SnippetDraft {
            name: "Signature",
            keyword: Some("kýtên"),
            ..REPLY
        })
        .unwrap();

    // "ré" already exists and would fire before this one ever completed.
    let longer = store
        .create_snippet(SnippetDraft {
            name: "Longer",
            keyword: Some("réponse"),
            ..REPLY
        })
        .unwrap_err();
    assert!(matches!(longer, StoreError::ShadowedSnippetKeyword { .. }));

    // The other direction: this one would shadow the existing "kýtên".
    let shorter = store
        .create_snippet(SnippetDraft {
            name: "Shorter",
            keyword: Some("ký"),
            ..REPLY
        })
        .unwrap_err();
    assert!(matches!(shorter, StoreError::ShadowedSnippetKeyword { .. }));

    // A keyword sharing no prefix is still accepted, so the check is not a
    // blanket refusal of anything that looks similar.
    store
        .create_snippet(SnippetDraft {
            name: "Address",
            keyword: Some("địachỉ"),
            ..REPLY
        })
        .unwrap();
}
