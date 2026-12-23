//! Finds which insertions survive, to isolate where text is being lost.
//!
//! `verify_placeholders` loses exactly one twenty-unit chunk out of a
//! forty-six unit string whose chunk boundary falls between two Vietnamese
//! characters, while `verify_insertion` sends ten chunks of ASCII with a
//! Vietnamese tail and loses nothing. One of those differences matters.
//!
//! Each case here is inserted into a fresh `TextEdit` document on its own and
//! compared exactly, so a column of results says which property predicts the
//! loss: length, chunk count, or non-ASCII sitting on a boundary.
//!
//! Needs Accessibility, so run with `--release`.

use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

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

/// Inserts one string into a clean document and reports what came back.
fn round_trip(text: &str) -> Result<String, String> {
    osascript(
        r#"tell application "TextEdit"
             activate
             make new document
           end tell"#,
    )?;
    sleep(Duration::from_millis(900));
    kestrel_platform::insertion::insert(text, 0).map_err(|error| error.to_string())?;
    sleep(Duration::from_millis(900));
    let landed = osascript(r#"tell application "TextEdit" to get text of document 1"#)?;
    let _ = osascript(r#"tell application "TextEdit" to close document 1 saving no"#);
    Ok(landed)
}

fn main() {
    // Twenty units of ASCII, so each block is exactly one event.
    const BLOCK: &str = "abcdefghijklmnopqrst";

    let cases: Vec<(&str, String)> = vec![
        ("4 units", "abcd".to_owned()),
        ("8 units", "abcdefgh".to_owned()),
        ("12 units", "abcdefghijkl".to_owned()),
        ("16 units", "abcdefghijklmnop".to_owned()),
        ("1 chunk, ascii", BLOCK.to_owned()),
        ("2 chunks, ascii", BLOCK.repeat(2)),
        ("3 chunks, ascii", BLOCK.repeat(3)),
        (
            "2 chunks, non-ascii inside the first",
            format!("abcdĐƯỢCfghijklmnop{BLOCK}"),
        ),
        (
            "2 chunks, non-ascii on the boundary",
            format!("abcdefghijklmnopqrĐƯ{BLOCK}"),
        ),
        (
            "3 chunks, non-ascii on both boundaries",
            format!("abcdefghijklmnopqrĐƯ{BLOCK}ỢCCDabcdefghijklmn"),
        ),
        (
            "2 chunks, non-ascii at the very end",
            format!("{}ĐƯỢC", BLOCK.repeat(2)),
        ),
    ];

    // The first document of a session settles more slowly than the rest, and
    // a case that runs into that measures the warmup rather than the
    // insertion. Spend one throwaway round trip on it.
    let _ = round_trip("warmup");

    let mut failures = 0;
    for (label, text) in &cases {
        let units = text.encode_utf16().count();
        match round_trip(text) {
            Ok(landed) if &landed == text => println!("  PASS  {label}  ({units} units)"),
            Ok(landed) => {
                failures += 1;
                println!(
                    "  FAIL  {label}  ({units} units, {} landed)",
                    landed.encode_utf16().count()
                );
                println!("        sent   {text}");
                println!("        landed {landed}");
            }
            Err(error) => {
                failures += 1;
                println!("  ERROR {label}: {error}");
            }
        }
    }

    println!();
    if failures == 0 {
        println!("every case survived; the loss is not reproduced by these shapes");
    } else {
        println!("{failures} of {} cases lost text", cases.len());
    }
}
