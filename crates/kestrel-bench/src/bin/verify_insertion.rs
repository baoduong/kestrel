//! Measures whether inserted text arrives whole, without needing a person.
//!
//! D-27 was found by the owner noticing a hole in a document, and the fix —
//! pacing posted events — was chosen by reasoning rather than measurement.
//! Reasoning is what produced the bug.
//!
//! This drives `TextEdit` through `AppleScript`: new document, focus it, insert a
//! numbered string, read the document back, compare. The receiving
//! application is real, the run loop is real, and the comparison is exact. A
//! missing group names the event that was dropped.
//!
//! It types into a fresh untitled document and closes it without saving.

use std::fmt::Write as _;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

/// Each run types this many four-character groups, `[01]` to `[nn]`.
const GROUPS: usize = 40;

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
    let suffix = match std::env::args().nth(1).as_deref() {
        Some("--vietnamese") => " Xin chào Việt Nam, con trỏ ở đây",
        Some("--emoji") => " 🇻🇳🙂",
        _ => "",
    };

    let mut expected = String::new();
    for group in 1..=GROUPS {
        let _ = write!(expected, "[{group:02}]");
    }
    expected.push_str(suffix);
    println!(
        "text   {} UTF-16 units in {GROUPS} groups",
        expected.encode_utf16().count()
    );

    if let Err(error) = osascript(
        r#"tell application "TextEdit"
             activate
             make new document
           end tell"#,
    ) {
        println!("setup  FAIL  could not open TextEdit: {error}");
        std::process::exit(1);
    }
    // AppleScript returns before the window is key, and typing into a window
    // that is not yet accepting input measures the wait, not the insertion.
    sleep(Duration::from_millis(1500));

    if let Err(error) = kestrel_platform::insertion::insert(&expected, 0) {
        println!("insert FAIL  refused: {error}");
        std::process::exit(1);
    }
    // The events are posted, not delivered. Reading immediately races them.
    sleep(Duration::from_millis(1500));

    let landed = match osascript(r#"tell application "TextEdit" to get text of document 1"#) {
        Ok(text) => text,
        Err(error) => {
            println!("read   FAIL  could not read the document: {error}");
            std::process::exit(1);
        }
    };
    let _ = osascript(
        r#"tell application "TextEdit"
             close document 1 saving no
           end tell"#,
    );

    if landed == expected {
        println!("result PASS  all {GROUPS} groups arrived, byte for byte");
        return;
    }

    println!("result FAIL  what landed differs");
    let missing: Vec<String> = (1..=GROUPS)
        .map(|group| format!("[{group:02}]"))
        .filter(|group| !landed.contains(group.as_str()))
        .collect();
    if missing.is_empty() {
        println!("       every group is present, so the difference is elsewhere");
    } else {
        println!("       missing groups: {}", missing.join(" "));
    }
    println!("       expected {} units", expected.encode_utf16().count());
    println!("       landed   {} units", landed.encode_utf16().count());
    println!("       landed   {landed}");
    std::process::exit(1);
}
