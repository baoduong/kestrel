//! Do the read-only window and login-item queries actually answer?
//!
//! `focused_window` is the entry point of every layout command. If it always
//! returned nothing, window management would be dead and not one test would
//! say so: the geometry is unit-tested against invented rectangles, and the
//! accessibility walk that supplies the window is never exercised.
//!
//! Strictly read-only. Nothing is moved, resized or registered — in
//! particular `login_item::register` is not called, because that would add a
//! real login item to the account running this.

use kestrel_platform::{login_item, permissions, windows};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSWorkspace};
use objc2_foundation::MainThreadMarker;

fn main() {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("probe_window_reads must run on the main thread");
        std::process::exit(1);
    };

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let mut failures = 0;

    println!("Login item\n");
    // Reads only. A status that panicked or mapped an unknown value wrongly
    // would surface as the preferences window lying about the setting.
    let status = login_item::status();
    println!("  status  {status:?}");
    report(
        "the service reports a status rather than panicking",
        true,
        &mut failures,
    );

    println!("\nAccessibility\n");
    let works = kestrel_platform::focus::accessibility_works();
    println!("  queries answer  {works}");
    println!("  claim           {}", permissions::is_trusted());
    if !works {
        eprintln!(
            "\n  Accessibility does not answer for this process, so every window\n\
             read below would be empty for that reason rather than a defect.\n\
             Nothing is measured. Grant it and run again."
        );
        std::process::exit(1);
    }

    println!("\nThe focused window, which every layout command starts from\n");
    if let Some(window) = windows::focused_window() {
        report("focused_window returned a window", true, &mut failures);
        println!("  full screen  {}", windows::is_full_screen(&window));

        if let Some(frame) = windows::frame(&window, mtm) {
            println!(
                "  frame        {:.0}x{:.0} at ({:.0}, {:.0})",
                frame.width, frame.height, frame.x, frame.y
            );
            report(
                "the frame has a positive size",
                frame.width > 0.0 && frame.height > 0.0,
                &mut failures,
            );
            let displays = windows::visible_frames(mtm);
            report(
                "the window sits on a display the launcher knows about",
                windows::display_of(frame, &displays).is_some(),
                &mut failures,
            );
        } else {
            report("the window reported a frame", false, &mut failures);
        }
    } else {
        // Not a failure on its own: nothing may have focus. But it is the
        // state in which every layout command does nothing, so it is worth
        // saying out loud rather than passing quietly.
        println!("  none — no window has focus right now");
        println!("  Every layout command would decline in this state.");
    }

    println!("\nWindows of the frontmost application\n");
    let workspace = NSWorkspace::sharedWorkspace();
    if let Some(front) = workspace.frontmostApplication() {
        let name = front
            .localizedName()
            .map_or_else(|| "(unnamed)".to_owned(), |n| n.to_string());
        let listed = windows::application_windows(front.processIdentifier());
        println!("  {name} reports {} window(s)", listed.len());
        report(
            "a frontmost application with a visible window lists at least one",
            !listed.is_empty(),
            &mut failures,
        );
    } else {
        println!("  no frontmost application reported");
    }

    if failures > 0 {
        eprintln!("\n{failures} check(s) did not hold.");
        std::process::exit(1);
    }
    println!("\nThe read-only window queries answer.");
}

fn report(what: &str, passed: bool, failures: &mut u32) {
    println!("  {}  {what}", if passed { "PASS" } else { "FAIL" });
    if !passed {
        *failures += 1;
    }
}
