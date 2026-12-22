//! Verifies the search path end to end without a window server.
//!
//! The panel can only be driven by a person pressing keys, so the interactive
//! half of the MVP cannot be asserted here. Everything behind the keystroke
//! can: real discovered applications, the real corpus, the real matcher, the
//! real ranker. If this passes and the hotkey works, the loop works.

use kestrel_core::corpus::{Corpus, IconRef, ItemId, ItemSource, SearchableItem};
use kestrel_core::matcher::Matcher;
use kestrel_core::ranking::UsageHistory;
use kestrel_platform::apps;

fn main() {
    let installed = apps::discover();
    let items: Vec<SearchableItem> = installed
        .iter()
        .map(|app| SearchableItem {
            id: ItemId::App(app.bundle_id.clone()),
            title: app.name.clone(),
            subtitle: Some(app.bundle_id.clone()),
            keywords: Vec::new(),
            icon: IconRef::BundlePath(app.path.clone()),
            source: ItemSource::Application,
            actions: Vec::new(),
        })
        .collect();

    let Ok(corpus) = Corpus::try_from(items) else {
        eprintln!("corpus rejected the discovered applications");
        std::process::exit(1);
    };

    let mut matcher = Matcher::default();
    let usage = UsageHistory::new();
    let mut failures = 0;

    println!("{} applications discovered\n", installed.len());

    for query in ["saf", "term", "fin", "act", "zzzqqq"] {
        let results = matcher.search(&corpus, query, &usage, 0, None);
        let top: Vec<&str> = results
            .iter()
            .take(3)
            .filter_map(|r| {
                let ItemId::App(id) = &r.item_id else {
                    return None;
                };
                installed
                    .iter()
                    .find(|a| &a.bundle_id == id)
                    .map(|a| a.name.as_str())
            })
            .collect();

        if query == "zzzqqq" {
            let passed = results.is_empty();
            report(query, &top, passed, &mut failures);
        } else {
            let passed = !results.is_empty();
            report(query, &top, passed, &mut failures);
        }
    }

    // Typing more characters must never widen the result set. A launcher that
    // grows its list as you type is one that cannot be driven by muscle memory.
    let mut previous = usize::MAX;
    for query in ["s", "sa", "saf", "safa"] {
        let count = matcher.search(&corpus, query, &usage, 0, None).len();
        if count > previous {
            println!("  FAIL  '{query}' returned {count}, more than the shorter query");
            failures += 1;
        }
        previous = count;
    }
    if failures == 0 {
        println!("  PASS  results narrow monotonically as the query grows");
    }

    println!();
    if failures == 0 {
        println!("Search path verified. The remaining half is interactive:");
        println!("run ./target/release/kestrel-app and press Control-Space.");
    } else {
        println!("{failures} check(s) failed.");
    }
    std::process::exit(i32::from(failures > 0));
}

fn report(query: &str, top: &[&str], passed: bool, failures: &mut u32) {
    let verdict = if passed { "PASS" } else { "FAIL" };
    if !passed {
        *failures += 1;
    }
    println!("  {verdict}  '{query}' -> {top:?}");
}
