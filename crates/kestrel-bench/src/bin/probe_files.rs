//! Proves the file index returns real files, which nothing else proves.
//!
//! `verify_search` covers the corpus and the matcher. Neither touches
//! `MDQuery`. A started query is not a query that answered: `MDQueryExecute`
//! returning non-zero only says the search began, and this project has
//! already shipped three green results that proved less than they looked.
//!
//! Run it with a word that appears in a file name under the home directory.
//! `--resend` re-sends the query on every poll, which is what the launcher
//! did at first: `set_query` retires the running query and starts another,
//! so gathering restarts every tick and never finishes. It should time out
//! while the default mode succeeds.

use std::num::NonZeroUsize;
use std::time::{Duration, Instant};

use kestrel_platform::spotlight::{FileResults, FileSearch, SearchScope};
use objc2_foundation::MainThreadMarker;

const LIMIT: NonZeroUsize = NonZeroUsize::new(20).unwrap();
const DEADLINE: Duration = Duration::from_secs(5);

fn main() {
    let mtm = MainThreadMarker::new().expect("probes run on the main thread");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let resend = args.iter().any(|arg| arg == "--resend");
    let needle = args
        .iter()
        .find(|arg| !arg.starts_with("--"))
        .cloned()
        .unwrap_or_else(|| "kestrel".to_owned());

    let home = std::env::home_dir().expect("a home directory");
    let scope = match SearchScope::probe(&home) {
        Ok(scope) => scope,
        Err(error) => {
            println!("scope  FAIL  {error:?}");
            std::process::exit(1);
        }
    };
    println!("scope  ok    {}", home.display());

    let mut search = FileSearch::new(&scope);

    // The launcher sends a query per keystroke, not one per search. Typing
    // the needle a character at a time is what it actually does.
    if args.iter().any(|arg| arg == "--type") {
        let mut typed = String::new();
        for ch in needle.chars() {
            typed.push(ch);
            if let Err(error) = search.set_query(&typed) {
                println!("type   FAIL  {typed:?} {error:?}");
                std::process::exit(1);
            }
            kestrel_ui::runloop::pump_until(mtm, Duration::from_millis(30));
        }
        println!("type   ok    {} keystrokes", needle.chars().count());
    }

    if let Err(error) = search.set_query(&needle) {
        println!("query  FAIL  {error:?}");
        std::process::exit(1);
    }
    println!("query  ok    {needle:?}");

    // The launcher polls once immediately after sending, before the run loop
    // turns. If that poll already claims the gathering finished, every empty
    // answer it reports is a lie the launcher would latch onto.
    match search.results(LIMIT) {
        FileResults::Gathering => println!("first  Gathering   (poll again is correct)"),
        FileResults::Matches(p) if p.is_empty() => {
            println!("first  Matches([])  <-- claims done with nothing");
        }
        FileResults::Matches(p) => println!("first  Matches({})", p.len()),
        FileResults::Idle => println!("first  Idle"),
    }

    // Gathering is asynchronous, so the run loop has to turn for the index
    // to answer at all. Polling without pumping reports Gathering forever
    // and looks exactly like an empty index.
    let started = Instant::now();
    let results = loop {
        match search.results(LIMIT) {
            FileResults::Gathering if started.elapsed() < DEADLINE => {
                kestrel_ui::runloop::pump_until(mtm, Duration::from_millis(50));
                if resend && search.set_query(&needle).is_err() {
                    println!("query  FAIL  re-send refused");
                    std::process::exit(1);
                }
            }
            other => break other,
        }
    };

    match results {
        FileResults::Matches(paths) if paths.is_empty() => {
            println!(
                "result FAIL  gathered in {:?}, zero files",
                started.elapsed()
            );
            std::process::exit(1);
        }
        FileResults::Matches(paths) => {
            println!(
                "result ok    {} files in {:?}",
                paths.len(),
                started.elapsed()
            );
            for path in paths.iter().take(5) {
                println!("             {}", path.display());
            }
        }
        FileResults::Gathering => {
            println!("result FAIL  still gathering after {DEADLINE:?}");
            if resend {
                println!("             which is the bug: every poll restarted the query");
            }
            std::process::exit(1);
        }
        FileResults::Idle => {
            println!("result FAIL  idle, so the query was dropped");
            std::process::exit(1);
        }
    }
}
