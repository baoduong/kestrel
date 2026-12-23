//! Types a self-checking string so a dropped event is visible, not subtle.
//!
//! The owner inserted a snippet and got back text with exactly twenty UTF-16
//! units — one `MAX_UNITS_PER_EVENT` piece — missing from the middle. Posting
//! an event cannot fail, so nothing reported it. The text here is numbered in
//! four-character groups: a gap in the numbering names the piece that
//! vanished, and the run prints which group every event boundary fell on.
//!
//! Focus a text field within the countdown. Compare what lands against what
//! this prints.

use std::fmt::Write as _;
use std::time::Duration;

const GROUPS: usize = 40;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let vietnamese = args.iter().any(|arg| arg == "--vietnamese");
    let emoji = args.iter().any(|arg| arg == "--emoji");

    // Four characters per group keeps the numbering readable while putting a
    // boundary every five groups at the twenty-unit limit.
    let mut text = String::new();
    for group in 1..=GROUPS {
        let _ = write!(text, "[{group:02}]");
    }
    if vietnamese {
        text.push_str(" Xin chào Việt Nam, con trỏ ở đây");
    }
    if emoji {
        text.push_str(" 🇻🇳🙂👨‍👩‍👧‍👦");
    }

    let units = text.encode_utf16().count();
    println!("text   {units} UTF-16 units, {GROUPS} numbered groups");
    println!("expect {text}");
    println!();
    println!("A missing [nn] is a dropped event. Focus a text field now.");
    for remaining in (1..=5).rev() {
        println!("  {remaining}…");
        std::thread::sleep(Duration::from_secs(1));
    }

    match kestrel_platform::insertion::insert(&text, 0) {
        Ok(()) => println!("posted. Compare what landed against the expect line above."),
        Err(error) => println!("refused: {error}"),
    }
}
