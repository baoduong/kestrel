//! A command-line surface for installing and managing extensions.
//!
//! FR-044 requires the owner be able to install an extension from a local
//! folder, list what is installed, disable one without uninstalling it, and
//! remove it. Everything underneath existed — manifest, store, supervisor —
//! and nothing could reach it: there was no way to install an extension at
//! all, so the whole of US6 had never been exercised by anyone but its tests.
//!
//! The preferences window lists, enables and removes. Installing lives here
//! because it takes a path, and a path is a thing you type.

use std::path::Path;

use kestrel_store::Store;
use kestrel_store::extensions::{ExtensionDraft, PreferenceKind};
use kestrel_ui::extension_install::preference_kind;
use kestrel_ui::preferences::extensions_tab::sweep;

const USAGE: &str = "\
kestrel extension <command>

  install <folder>
  list
  enable  --id <extension-id>
  disable --id <extension-id>
  remove  --id <extension-id>
  set     --id <extension-id> --key <preference-id> --value <value>

Installing reads the folder's kestrel-extension.toml. Disabling keeps the
extension's preferences and saved credentials; removing discards both.";

/// Returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    let mut store = match Store::open() {
        Ok(store) => store,
        Err(error) => {
            eprintln!("kestrel: {error}");
            return 1;
        }
    };

    match args.first().map(String::as_str) {
        Some("install") => install(&mut store, args.get(1).map(String::as_str)),
        Some("list") => list(&store),
        Some("enable") => set_enabled(&store, &args[1..], true),
        Some("disable") => set_enabled(&store, &args[1..], false),
        Some("remove") => remove(&store, &args[1..]),
        Some("set") => set_preference(&store, &args[1..]),
        _ => {
            println!("{USAGE}");
            i32::from(!args.is_empty())
        }
    }
}

fn install(store: &mut Store, folder: Option<&str>) -> i32 {
    let Some(folder) = folder else {
        eprintln!("kestrel: a folder is required");
        return 2;
    };
    // Canonicalised so the stored path survives the owner running this from
    // somewhere else, and so `..` cannot smuggle the root somewhere odd.
    let Ok(root) = Path::new(folder).canonicalize() else {
        eprintln!("kestrel: no folder at {folder}");
        return 1;
    };

    let manifest = match crate::extensions::read_manifest(&root) {
        Ok(manifest) => manifest,
        Err(reason) => {
            eprintln!("kestrel: {reason}");
            return 1;
        }
    };

    let declarations: Vec<(&str, PreferenceKind)> = manifest
        .preferences
        .iter()
        .map(|preference| (preference.id.as_str(), preference_kind(&preference.kind)))
        .collect();

    let draft = ExtensionDraft {
        id: &manifest.id,
        name: &manifest.name,
        version: &manifest.version,
        install_path: &root.to_string_lossy(),
        schema_version: manifest.schema_version,
    };

    match store.install_or_update_extension(draft, &declarations, &mut sweep) {
        Ok(()) => {
            println!(
                "Installed {} {} with {} command(s)",
                manifest.name,
                manifest.version,
                manifest.commands.len()
            );
            0
        }
        Err(error) => {
            eprintln!("kestrel: {error}");
            1
        }
    }
}

fn list(store: &Store) -> i32 {
    match store.list_extensions() {
        Ok(installed) if installed.is_empty() => {
            println!("No extensions installed. See `kestrel extension` for how to add one.");
            0
        }
        Ok(installed) => {
            for extension in installed {
                let state = if extension.enabled {
                    String::new()
                } else {
                    "  (disabled)".to_owned()
                };
                println!(
                    "{}  {} {}{}\n  {}",
                    extension.id, extension.name, extension.version, state, extension.install_path
                );
            }
            0
        }
        Err(error) => {
            eprintln!("kestrel: {error}");
            1
        }
    }
}

/// Stores one preference value: a secret into the Keychain, anything else
/// into the database.
///
/// Until this existed there was no way to supply one at all.
/// `extension_install.rs` has `submit_secret`, `missing_required_preferences`
/// and `has_stored_value`, and nothing called any of them, so an extension
/// that needs an API key could be installed and never told what it was.
fn set_preference(store: &Store, args: &[String]) -> i32 {
    let (Some(id), Some(key), Some(value)) = (
        flag(args, "--id"),
        flag(args, "--key"),
        flag(args, "--value"),
    ) else {
        eprintln!("kestrel: --id, --key and --value are all required");
        return 2;
    };

    let Ok(installed) = store.list_extensions() else {
        eprintln!("kestrel: the installed extensions could not be read");
        return 1;
    };
    let Some(extension) = installed.iter().find(|e| e.id == id) else {
        eprintln!("kestrel: no extension with id {id}");
        return 1;
    };

    let manifest = match crate::extensions::read_manifest(Path::new(&extension.install_path)) {
        Ok(manifest) => manifest,
        Err(reason) => {
            eprintln!("kestrel: {id}: {reason}");
            return 1;
        }
    };
    let Some(declared) = manifest.preferences.iter().find(|p| p.id == key) else {
        eprintln!("kestrel: {id} declares no preference {key}");
        return 1;
    };

    if matches!(declared.kind, kestrel_ext::manifest::Kind::Secret) {
        // Never echoed back, and never written to the database: the value
        // column stays NULL for a secret so the schema enforces it.
        if let Err(error) = kestrel_platform::keychain::store(&id, &key, &value) {
            eprintln!("kestrel: could not store the secret: {error}");
            return 1;
        }
        println!("Stored {key} for {id} in the Keychain");
        return 0;
    }

    let PreferenceKind::Public(kind) = preference_kind(&declared.kind) else {
        unreachable!("the secret branch returned above");
    };
    if let Err(error) = store.set_public_extension_preference(&id, &key, kind, &value) {
        eprintln!("kestrel: {error}");
        return 1;
    }
    println!("Set {key} = {value} for {id}");
    0
}

fn set_enabled(store: &Store, args: &[String], enabled: bool) -> i32 {
    let Some(id) = flag(args, "--id") else {
        eprintln!("kestrel: --id is required");
        return 2;
    };
    match store.set_extension_enabled(&id, enabled) {
        Ok(()) => {
            println!(
                "{id} is now {}",
                if enabled { "enabled" } else { "disabled" }
            );
            0
        }
        Err(error) => {
            eprintln!("kestrel: {error}");
            1
        }
    }
}

fn remove(store: &Store, args: &[String]) -> i32 {
    let Some(id) = flag(args, "--id") else {
        eprintln!("kestrel: --id is required");
        return 2;
    };
    match store.uninstall_extension(&id, &mut sweep) {
        Ok(()) => {
            println!("Removed {id} and everything it stored");
            0
        }
        Err(error) => {
            eprintln!("kestrel: {error}");
            1
        }
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    let index = args.iter().position(|a| a == name)?;
    args.get(index + 1).cloned()
}
