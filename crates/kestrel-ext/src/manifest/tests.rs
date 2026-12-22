use super::*;
use std::os::unix::fs::symlink;

const BASE: &str = "schema_version=1\nid='dev.example'\nname='Test'\nversion='1.0.0'\nexecutable='bin/tool'\n[[commands]]\nid='run'\ntitle='Tìm hóa đơn'\nmode='list'\n";

fn installation() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ext");
    fs::create_dir_all(root.join("bin")).unwrap();
    fs::write(root.join("bin/tool"), []).unwrap();
    fs::set_permissions(root.join("bin/tool"), fs::Permissions::from_mode(0o700)).unwrap();
    (dir, root)
}

#[test]
fn nested_files_validate_and_vietnamese_titles_survive_toml_round_trips() {
    let (_dir, root) = installation();
    let mut manifest = Manifest::parse(BASE).unwrap();
    manifest.icon = Some("bin/tool".into());
    manifest.validate(&root).unwrap();
    let copy = Manifest::parse(&toml::to_string(&manifest).unwrap()).unwrap();
    assert_eq!(copy.commands[0].title, "Tìm hóa đơn");
    assert_eq!(copy.commands[0].timeout_ms, 2000);
}

#[test]
fn neither_path_can_escape_through_parent_components_or_a_symlink() {
    let (dir, root) = installation();
    let outside = dir.path().join("ext-other");
    fs::create_dir(&outside).unwrap();
    fs::copy(root.join("bin/tool"), outside.join("tool")).unwrap();
    symlink(outside, root.join("link")).unwrap();
    for path in ["../ext-other/tool", "link/tool"] {
        let mut m = Manifest::parse(BASE).unwrap();
        m.icon = Some(path.into());
        assert_eq!(m.validate(&root).unwrap_err().field, "icon");
        m.executable = path.into();
        assert_eq!(m.validate(&root).unwrap_err().field, "executable");
    }
}

#[test]
fn the_executable_must_exist_and_be_an_executable_regular_file() {
    let (_dir, root) = installation();
    fs::set_permissions(root.join("bin/tool"), fs::Permissions::from_mode(0o600)).unwrap();
    for path in ["bin/tool", "bin", "missing"] {
        let mut m = Manifest::parse(BASE).unwrap();
        m.executable = path.into();
        assert_eq!(m.validate(&root).unwrap_err().field, "executable");
    }
}

#[test]
fn invalid_manifest_values_identify_the_field_that_needs_repair() {
    let (_dir, root) = installation();
    for (text, field) in [
        (BASE.replace("dev.example", "dev..example"), "id"),
        (
            BASE.replace("schema_version=1", "schema_version=2"),
            "schema_version",
        ),
        (
            BASE.split("[[commands]]").next().unwrap().to_owned(),
            "commands",
        ),
        (
            format!("{BASE}[[commands]]\nid='run'\ntitle='Other'\nmode='action'"),
            "commands[1].id",
        ),
        (format!("{BASE}timeout_ms=0"), "commands[0].timeout_ms"),
        (format!("{BASE}timeout_ms=30001"), "commands[0].timeout_ms"),
    ] {
        assert_eq!(
            Manifest::parse(&text)
                .unwrap()
                .validate(&root)
                .unwrap_err()
                .field,
            field
        );
    }
    let pref = "[[preferences]]\nid='option'\ntitle='Option'\n";
    for (body, field) in [
        ("type='enum'", "values"),
        ("type='enum'\nvalues=[]", "values"),
        ("type='integer'\nvalues=[]", "values"),
        ("type='integer'\nmin=3\nmax=2", "min"),
        ("type='integer'\nmin=2\ndefault=1", "default"),
        ("type='boolean'\ndefault='true'", "default"),
        ("type='enum'\nvalues=['a']\ndefault='b'", "default"),
        ("type='secret'\ndefault='hidden'", "default"),
    ] {
        let m = Manifest::parse(&format!("{BASE}{pref}{body}")).unwrap();
        assert_eq!(
            m.validate(&root).unwrap_err().field,
            format!("preferences[0].{field}")
        );
    }
    let m = Manifest::parse(&format!("{BASE}{pref}type='path'\n{pref}type='string'")).unwrap();
    assert_eq!(m.validate(&root).unwrap_err().field, "preferences[1].id");
}

#[test]
fn misspelled_keys_are_rejected_in_every_manifest_table() {
    for text in [
        format!("typo=1\n{BASE}"),
        format!("{BASE}typo=1"),
        format!("{BASE}[[preferences]]\nid='x'\ntitle='X'\ntype='string'\ntypo=1"),
    ] {
        assert!(
            Manifest::parse(&text)
                .err()
                .unwrap()
                .message()
                .contains("typo")
        );
    }
}
