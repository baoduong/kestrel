//! A command-line surface for managing Quicklinks.
//!
//! FR-041 requires the owner be able to define Quicklinks, and US5's
//! acceptance test is creating one and invoking it. Nothing in the task list
//! exposes the store's CRUD, so until the preferences window lands (T133) a
//! Quicklink could be searched for and opened but never created. This is the
//! same gap the snippet CLI closes, for the same reason.

use kestrel_core::QuicklinkDestination;
use kestrel_store::{QuicklinkDraft, Store};

const USAGE: &str = "\
kestrel quicklink <command>

  list
  add    --name <name> --destination <url-or-path> [--opens-with <bundle-id>]
  remove --id <id>

A destination is an absolute file path or a URL with a scheme. Put {query}
in it, at most once, to be asked for an argument when the Quicklink runs.";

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
    match store.list_quicklinks() {
        Ok(links) if links.is_empty() => {
            println!("No Quicklinks yet. See `kestrel quicklink` for how to add one.");
            0
        }
        Ok(links) => {
            for link in links {
                // Saying which ones take an argument is the difference
                // between a list and a usable one.
                let takes_argument = QuicklinkDestination::parse(&link.destination)
                    .is_ok_and(|destination| destination.has_query());
                println!(
                    "{}  {}{}\n  {}",
                    link.id,
                    link.name,
                    if takes_argument {
                        " (takes an argument)"
                    } else {
                        ""
                    },
                    link.destination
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

fn add(store: &Store, args: &[String]) -> i32 {
    let Some(name) = flag(args, "--name") else {
        eprintln!("kestrel: --name is required");
        return 2;
    };
    let Some(destination) = flag(args, "--destination") else {
        eprintln!("kestrel: --destination is required");
        return 2;
    };
    let opens_with = flag(args, "--opens-with");

    let draft = QuicklinkDraft {
        name: &name,
        destination: &destination,
        opens_with: opens_with.as_deref(),
    };

    match store.create_quicklink(draft) {
        Ok(link) => {
            println!("Added {} ({})", link.name, link.id);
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
    match store.delete_quicklink(&id) {
        Ok(()) => {
            println!("Removed {id}");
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
