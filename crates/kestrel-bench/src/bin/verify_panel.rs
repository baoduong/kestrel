//! Verifies the real `kestrel_ui::panel::Panel`, not a spike copy of it.
//!
//! The S-01 spike called `makeKeyWindow` and never checked whether it worked.
//! That left task T025 undecided: a borderless panel normally cannot take key
//! status without overriding `canBecomeKeyWindow`, and the spike's silence was
//! being read as evidence that `NonactivatingPanel` alone is enough.
//!
//! This asserts it. If key status is not held after a show, T025 is required
//! and the panel cannot receive a single keystroke until it is done.
//!
//! AppKit must run on the main thread, which `cargo test` cannot provide, so
//! this is a binary rather than a `#[test]`.

use kestrel_ui::panel::Panel;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::MainThreadMarker;

fn main() {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("verify_panel must run on the main thread");
        std::process::exit(1);
    };

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let panel = Panel::new(mtm, std::rc::Rc::default());
    let mut failures = 0;

    check(
        "hidden after construction",
        !panel.is_visible(),
        &mut failures,
    );

    panel.show(mtm);
    check("visible after show", panel.is_visible(), &mut failures);
    check(
        "holds key status after show (requires the KestrelPanel subclass)",
        panel.is_key(),
        &mut failures,
    );

    panel.hide();
    check("hidden after hide", !panel.is_visible(), &mut failures);

    panel.show(mtm);
    check(
        "visible again after re-show",
        panel.is_visible(),
        &mut failures,
    );
    panel.hide();

    if failures == 0 {
        println!("\nPanel verified: shows, hides, and takes key status.");
    } else {
        println!("\n{failures} check(s) failed.");
        println!("A key-status failure means the KestrelPanel subclass is not in effect:");
        println!("the panel is visible but every keystroke goes to the app underneath.");
    }
    std::process::exit(i32::from(failures > 0));
}

fn check(label: &str, passed: bool, failures: &mut u32) {
    if passed {
        println!("  PASS  {label}");
    } else {
        println!("  FAIL  {label}");
        *failures += 1;
    }
}
