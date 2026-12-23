//! Asks what `NSWorkspace::openURL` actually reports for an application.
//!
//! The owner found System Settings in the panel, pressed Return, and nothing
//! opened. `apps::launch` treats `openURL` returning true as success, so the
//! question that matters is whether it returned false — a refusal the
//! launcher reports — or true while doing nothing, which is the shape of
//! green result this project has been caught by four times.
//!
//! Pass a substring; it probes the first application that matches.

use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};

fn main() {
    let needle = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "System Settings".to_owned())
        .to_lowercase();

    let apps = kestrel_platform::apps::discover();
    let Some(app) = apps
        .iter()
        .find(|app| app.name.to_lowercase().contains(&needle))
    else {
        println!("no application matches {needle:?}");
        std::process::exit(1);
    };
    println!("app    {}  [{}]", app.name, app.bundle_id);
    println!("path   {}", app.path.display());

    let path = app.path.to_str().expect("a UTF-8 path");
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    let workspace = NSWorkspace::sharedWorkspace();

    let reported = workspace.openURL(&url);
    println!(
        "openURL {reported}  <- what apps::launch believes{}",
        if reported {
            " (so a failure here is silent)"
        } else {
            " (reported as an error)"
        }
    );

    if std::env::args().any(|arg| arg == "--only-nsworkspace") {
        println!("stopping here, so pgrep settles whether openURL did anything");
        return;
    }

    // The shell's `open` is the route `open_destination` already trusts for
    // Quicklinks. If it succeeds where openURL did not, the fix is to use it
    // for applications too rather than to invent a third path.
    let status = std::process::Command::new("/usr/bin/open")
        .arg(&app.path)
        .status();
    match status {
        Ok(status) => println!("/usr/bin/open exit {:?}", status.code()),
        Err(error) => println!("/usr/bin/open failed: {error}"),
    }
}
