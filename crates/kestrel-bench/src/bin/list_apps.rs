//! Prints what `apps::discover` found, optionally filtered.
//!
//! It printed only the first eight for a while, which made every grep against
//! it answer "not found" for an application that was there. A probe that
//! silently truncates is worse than no probe: it produces confident wrong
//! answers. Pass a substring to filter by name or bundle id.

fn main() {
    let needle = std::env::args().nth(1).map(|arg| arg.to_lowercase());
    let apps = kestrel_platform::apps::discover();

    let matched: Vec<_> = apps
        .iter()
        .filter(|app| {
            needle.as_ref().is_none_or(|needle| {
                app.name.to_lowercase().contains(needle)
                    || app.bundle_id.to_lowercase().contains(needle)
            })
        })
        .collect();

    match &needle {
        Some(needle) => println!(
            "{} of {} applications match {needle:?}",
            matched.len(),
            apps.len()
        ),
        None => println!("{} applications discovered", apps.len()),
    }
    for app in matched {
        println!(
            "  {}  [{}]  {}",
            app.name,
            app.bundle_id,
            app.path.display()
        );
    }
}
