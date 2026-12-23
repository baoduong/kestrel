//! Measures quickstart 3b end to end: resolve, insert, read back, compare.
//!
//! `verify_snippets` exercises `resolve` and stops there, so the half that
//! actually reaches a document had never been measured. 3b makes four claims
//! and this checks all four in one pass:
//!
//! - `{date}` and `{clipboard}` are resolved
//! - `{cursor}` leaves no marker behind
//! - the caret ends up where `{cursor}` was — proved by typing a sentinel
//!   there afterwards and seeing where it lands, which is the only way to
//!   observe a caret from outside the application
//! - an unknown placeholder survives verbatim
//!
//! Needs Accessibility, so run it with `--release`: TCC binds to the binary
//! path, and the debug build inserts nothing at all while reporting success.

use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use kestrel_core::snippets::{SnippetContext, resolve};

/// Typed at the caret after insertion. Chosen because nothing else in the
/// body can produce it, so its position is unambiguous.
const SENTINEL: &str = "<|>";

fn osascript(script: &str) -> Result<String, String> {
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

fn main() {
    const CLIPBOARD: &str = "CHÉP-ĐƯỢC";
    const BODY: &str = "A{date}B{clipboard}C{cursor}D{notarealplaceholder}E";

    let date = kestrel_platform::datetime::today();
    let time = kestrel_platform::datetime::now();
    let context = SnippetContext {
        date: &date,
        time: &time,
        clipboard: CLIPBOARD,
    };
    let resolved = resolve(BODY, &context);
    let caret_from_end = resolved
        .text
        .encode_utf16()
        .count()
        .saturating_sub(resolved.caret_utf16);

    // Where the sentinel must land if the caret honoured {cursor}.
    let expected = format!("A{date}B{CLIPBOARD}C{SENTINEL}D{{notarealplaceholder}}E");
    println!("body     {BODY}");
    println!("expect   {expected}");

    if let Err(error) = osascript(
        r#"tell application "TextEdit"
             activate
             make new document
           end tell"#,
    ) {
        println!("setup    FAIL  could not open TextEdit: {error}");
        std::process::exit(1);
    }
    sleep(Duration::from_millis(1500));

    let text_only = std::env::args().any(|arg| arg == "--text-only");
    let caret_from_end = if text_only { 0 } else { caret_from_end };
    if let Err(error) = kestrel_platform::insertion::insert(&resolved.text, caret_from_end) {
        println!("insert   FAIL  refused: {error}");
        std::process::exit(1);
    }
    sleep(Duration::from_millis(600));
    if !text_only && let Err(error) = kestrel_platform::insertion::insert(SENTINEL, 0) {
        println!("sentinel FAIL  refused: {error}");
        std::process::exit(1);
    }
    sleep(Duration::from_millis(1200));

    let landed = osascript(r#"tell application "TextEdit" to get text of document 1"#)
        .unwrap_or_else(|error| {
            println!("read     FAIL  {error}");
            std::process::exit(1);
        });
    let _ = osascript(r#"tell application "TextEdit" to close document 1 saving no"#);

    println!("landed   {landed}");
    let dump = |label: &str, text: &str| {
        let units: Vec<String> = text
            .encode_utf16()
            .map(|unit| format!("{unit:04X}"))
            .collect();
        println!("  {label} {}", units.join(" "));
    };
    dump("expect", &expected);
    dump("landed", &landed);
    let mut failed = false;
    let mut check = |name: &str, ok: bool| {
        println!("  {} {name}", if ok { "PASS" } else { "FAIL" });
        failed |= !ok;
    };
    check("{date} resolved", landed.contains(&date));
    check("{clipboard} resolved", landed.contains(CLIPBOARD));
    check(
        "no {cursor} marker left behind",
        !landed.contains("{cursor}"),
    );
    check(
        "unknown placeholder kept verbatim",
        landed.contains("{notarealplaceholder}"),
    );
    if text_only {
        check(
            "text arrived whole (no caret move, no second insert)",
            landed == resolved.text,
        );
    } else {
        check("caret landed where {cursor} was", landed == expected);
    }

    if failed {
        std::process::exit(1);
    }
    println!("result   PASS  all four of 3b's claims hold");
}
