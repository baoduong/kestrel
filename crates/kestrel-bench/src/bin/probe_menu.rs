//! Checks the editing key equivalents have somewhere to resolve.
//!
//! An `LSUIElement` application draws no menu bar, so the absence of a main
//! menu is invisible until someone copies an API key and finds that no text
//! field in the application will take it. AppKit matches Cmd-V against the
//! main menu's key equivalents before walking the responder chain; with no
//! main menu there is nothing to match.
//!
//! This proves the menu is installed and carries the right equivalents. It
//! does not prove macOS then delivers the keystroke — that needs a person
//! with a field in front of them, which is how it was found.

use objc2_app_kit::NSApplication;
use objc2_foundation::MainThreadMarker;

fn main() {
    let mtm = MainThreadMarker::new().expect("probes run on the main thread");
    kestrel_ui::menu::install(mtm);

    let app = NSApplication::sharedApplication(mtm);
    let Some(main) = app.mainMenu() else {
        println!("menu   FAIL  no main menu, so Cmd-V resolves nowhere");
        std::process::exit(1);
    };

    let mut found = Vec::new();
    for index in 0..main.numberOfItems() {
        let Some(top) = main.itemAtIndex(index) else {
            continue;
        };
        let Some(submenu) = top.submenu() else {
            continue;
        };
        for inner in 0..submenu.numberOfItems() {
            let Some(entry) = submenu.itemAtIndex(inner) else {
                continue;
            };
            let key = entry.keyEquivalent().to_string();
            let title = entry.title().to_string();
            let action = entry
                .action()
                .map(|sel| sel.name().to_string_lossy().into_owned());
            found.push((title, key, action.unwrap_or_default()));
        }
    }

    let mut missing = Vec::new();
    for (title, key, selector) in [
        ("Cut", "x", "cut:"),
        ("Copy", "c", "copy:"),
        ("Paste", "v", "paste:"),
        ("Select All", "a", "selectAll:"),
    ] {
        let ok = found
            .iter()
            .any(|(t, k, s)| t == title && k == key && s == selector);
        println!(
            "  {} {title}  Cmd-{key}  {selector}",
            if ok { "PASS" } else { "FAIL" }
        );
        if !ok {
            missing.push(title);
        }
    }

    if missing.is_empty() {
        println!("\nmenu   ok    the editing equivalents have somewhere to resolve");
    } else {
        println!("\nmenu   FAIL  missing: {}", missing.join(", "));
        std::process::exit(1);
    }
}
