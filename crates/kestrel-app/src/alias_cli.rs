//! A command-line surface for aliases.
//!
//! FR-011 requires the owner be able to assign an alias so that typing it
//! ranks that result first. `resolve_alias` was wired into search from the
//! start and `add_alias` had no caller anywhere, so the alias tier — ranked
//! above prefix matches — was permanently empty. Nothing could put anything
//! in it.
//!
//! Aliases currently resolve to applications only: search maps a hit to
//! `ItemId::App`, so pointing one at a snippet or Quicklink would never
//! match. The usage text says so rather than letting someone discover it by
//! assigning one that silently does nothing.

use kestrel_store::Store;

const USAGE: &str = "\
kestrel alias <command>

  list
  add    --name <alias> --app <bundle-id>
  remove --name <alias>

Typing the alias ranks that application first. Aliases point at
applications; use `kestrel-app list-apps` or About This Mac to find a
bundle identifier.";

/// Returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    let store = match Store::open() {
        Ok(store) => store,
        Err(error) => {
            eprintln!("kestrel: {error}");
            return 1;
        }
    };

    match args.first().map(String::as_str) {
        Some("list") => list(&store),
        Some("add") => add(&store, &args[1..]),
        Some("remove") => remove(&store, &args[1..]),
        _ => {
            println!("{USAGE}");
            i32::from(!args.is_empty())
        }
    }
}

fn list(store: &Store) -> i32 {
    match store.list_aliases() {
        Ok(aliases) if aliases.is_empty() => {
            println!("No aliases yet. See `kestrel alias` for how to add one.");
            0
        }
        Ok(aliases) => {
            for (alias, target) in aliases {
                println!("{alias}  ->  {target}");
            }
            0
        }
        Err(error) => {
            eprintln!("kestrel: {error}");
            1
        }
    }
}

fn add(store: &Store, args: &[String]) -> i32 {
    let Some(name) = flag(args, "--name") else {
        eprintln!("kestrel: --name is required");
        return 2;
    };
    let Some(app) = flag(args, "--app") else {
        eprintln!("kestrel: --app is required");
        return 2;
    };

    match store.add_alias(&name, &app) {
        Ok(()) => {
            println!("Typing {name} now ranks {app} first");
            0
        }
        Err(error) => {
            eprintln!("kestrel: {error}");
            1
        }
    }
}

fn remove(store: &Store, args: &[String]) -> i32 {
    let Some(name) = flag(args, "--name") else {
        eprintln!("kestrel: --name is required");
        return 2;
    };
    match store.remove_alias(&name) {
        Ok(()) => {
            println!("Removed {name}");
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
