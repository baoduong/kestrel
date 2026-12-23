//! Shows the panel and leaves it on screen, so it can be looked at.
//!
//! Every other binary in this crate asserts or measures and exits in
//! milliseconds. This one exists purely so the owner can see what has been
//! built: position on screen, size, blur, rounded corners, and whether it
//! really does float above a full-screen application.
//!
//! There is no text field or result list yet (tasks T027-T028), so the panel
//! is deliberately empty. Press Ctrl-C in the terminal to quit, or wait for
//! the timeout.

use kestrel_ui::panel::Panel;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::MainThreadMarker;
use std::time::Duration;

const VISIBLE_FOR: Duration = Duration::from_secs(20);

fn main() {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("demo_panel must run on the main thread");
        std::process::exit(1);
    };

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let panel = Panel::new(mtm, std::rc::Rc::default());
    panel.show(mtm);

    println!(
        "Kestrel panel is on screen for {} seconds.",
        VISIBLE_FOR.as_secs()
    );
    println!();
    println!("What to look at:");
    println!("  - It sits above centre, not in the middle. The eye looks high.");
    println!("  - The background blurs what is behind it, and has no title bar.");
    println!("  - Switch to a full-screen app: the panel should stay visible");
    println!("    without the space switching away (FR-002).");
    println!("  - It is empty on purpose. The query field is task T027.");
    println!();
    println!(
        "  key window: {}  visible: {}",
        panel.is_key(),
        panel.is_visible()
    );

    kestrel_ui::runloop::pump_until(mtm, VISIBLE_FOR);

    panel.hide();
    println!("\nPanel dismissed.");
}
