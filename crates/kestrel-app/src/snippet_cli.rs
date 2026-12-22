//! A command-line surface for managing snippets.
//!
//! FR-027 requires the owner be able to create, edit, duplicate and delete
//! snippets. The preferences window that will eventually host this is task
//! T133, in the polish phase, and the feature is unusable until something
//! exposes the store's CRUD. This is that something.
//!
//! It is deliberately not a general CLI for the launcher. When the
//! preferences window lands, this can stay as the scriptable path or go.

use kestrel_store::{Snippet, SnippetDraft, Store};

const USAGE: &str = "\
kestrel snippet <command>

  list
  add       --name <name> --body <body> [--keyword <kw>]
  edit      --id <id> [--name <name>] [--body <body>] [--keyword <kw>]
  duplicate --id <id>
  remove    --id <id>

A keyword expands in place as you type it. It needs at least two characters
and no whitespace, and no two snippets may share one.";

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
        Some("list") => list(&store),
        Some("add") => add(&mut store, &args[1..]),
        Some("edit") => edit(&mut store, &args[1..]),
        Some("duplicate") => duplicate(&store, &args[1..]),
        Some("remove") => remove(&store, &args[1..]),
        _ => {
            println!("{USAGE}");
            i32::from(!args.is_empty())
        }
    }
}

fn list(store: &Store) -> i32 {
    match store.list_snippets() {
        Ok(snippets) if snippets.is_empty() => {
            println!("No snippets yet. Add one with: kestrel snippet add --name ... --body ...");
            0
        }
        Ok(snippets) => {
            for snippet in &snippets {
                let keyword = snippet.keyword.as_deref().unwrap_or("-");
                println!(
                    "{}  {:<24} {:<10} {}",
                    snippet.id,
                    snippet.name,
                    keyword,
                    first_line(snippet)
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

fn add(store: &mut Store, args: &[String]) -> i32 {
    let Some(name) = flag(args, "--name") else {
        eprintln!("kestrel: --name is required");
        return 2;
    };
    let Some(body) = flag(args, "--body") else {
        eprintln!("kestrel: --body is required");
        return 2;
    };
    let keyword = flag(args, "--keyword");

    let draft = SnippetDraft {
        name: &name,
        body: &body,
        keyword: keyword.as_deref(),
        group_label: None,
    };

    match store.create_snippet(draft) {
        Ok(snippet) => {
            println!("Added {} ({})", snippet.name, snippet.id);
            0
        }
        // The store names the conflicting snippet rather than surfacing a
        // UNIQUE constraint, which is the whole point of validating here.
        Err(error) => {
            eprintln!("kestrel: {error}");
            1
        }
    }
}

/// Changes only the fields given, so editing a body cannot silently drop a
/// keyword the owner set earlier.
fn edit(store: &mut Store, args: &[String]) -> i32 {
    let Some(id) = flag(args, "--id") else {
        eprintln!("kestrel: --id is required");
        return 2;
    };
    let existing = match store.snippet(&id) {
        Ok(Some(snippet)) => snippet,
        Ok(None) => {
            eprintln!("kestrel: no snippet with id {id}");
            return 1;
        }
        Err(error) => {
            eprintln!("kestrel: {error}");
            return 1;
        }
    };

    let name = flag(args, "--name").unwrap_or_else(|| existing.name.clone());
    let body = flag(args, "--body").unwrap_or_else(|| existing.body.clone());
    // Passing --keyword with nothing after it clears the keyword; omitting it
    // keeps whatever was there.
    let keyword = match flag(args, "--keyword") {
        Some(keyword) if keyword.is_empty() => None,
        Some(keyword) => Some(keyword),
        None => existing.keyword.clone(),
    };

    let draft = SnippetDraft {
        name: &name,
        body: &body,
        keyword: keyword.as_deref(),
        group_label: existing.group_label.as_deref(),
    };

    match store.update_snippet(&id, draft) {
        Ok(snippet) => {
            println!("Edited {} ({})", snippet.name, snippet.id);
            0
        }
        Err(error) => {
            eprintln!("kestrel: {error}");
            1
        }
    }
}

fn duplicate(store: &Store, args: &[String]) -> i32 {
    let Some(id) = flag(args, "--id") else {
        eprintln!("kestrel: --id is required");
        return 2;
    };
    match store.duplicate_snippet(&id) {
        Ok(snippet) => {
            // The copy gets no keyword: two snippets cannot share one, and
            // silently moving it would change what the original expands to.
            println!("Duplicated as {} ({})", snippet.name, snippet.id);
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
    match store.delete_snippet(&id) {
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

fn first_line(snippet: &Snippet) -> &str {
    snippet.body.lines().next().unwrap_or_default()
}
