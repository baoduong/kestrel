//! Checks that the selected text can actually be read, without a person.
//!
//! Driving `TextEdit` through `AppleScript`: new document, put known text in
//! it, select all, then ask Accessibility what is selected and compare. A
//! command that acts on the owner's selection is only as good as this read.
//!
//! Needs Accessibility, so run with `--release`: TCC binds to the binary
//! path and the debug build is a different identity that answers nothing.

use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

const TEXT: &str = "Xin chào bạn, đây là một câu để dịch.";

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
    // Any document left open by an earlier run is another document Select
    // All can reach, and its text arrives mixed into the result.
    let _ = osascript(
        r#"tell application "TextEdit"
             if it is running then close every document saving no
           end tell"#,
    );
    sleep(Duration::from_millis(400));

    if let Err(error) = osascript(&format!(
        r#"tell application "TextEdit"
             activate
             make new document with properties {{text:"{TEXT}"}}
           end tell"#
    )) {
        println!("setup  FAIL  could not open TextEdit: {error}");
        std::process::exit(1);
    }
    sleep(Duration::from_millis(1500));

    // Selecting through the menu rather than a synthetic Cmd-A, so the probe
    // does not depend on the key equivalents it is not testing.
    if let Err(error) = osascript(
        r#"tell application "System Events" to tell process "TextEdit"
             click menu item "Select All" of menu "Edit" of menu bar 1
           end tell"#,
    ) {
        println!("select FAIL  could not select: {error}");
        std::process::exit(1);
    }
    sleep(Duration::from_millis(800));

    let read = kestrel_platform::focus::selected_text();
    let _ = osascript(r#"tell application "TextEdit" to close document 1 saving no"#);

    match read {
        Some(selection) if selection.trim() == TEXT => {
            println!("result PASS  the selection was read exactly");
        }
        Some(selection) => {
            println!("result FAIL  read something else");
            println!("       want {TEXT}");
            println!("       got  {selection}");
            std::process::exit(1);
        }
        None => {
            println!("result FAIL  nothing was read");
            println!("       Accessibility may not be granted to this binary,");
            println!("       or TextEdit reported no selection.");
            std::process::exit(1);
        }
    }
}
