//! Does the display geometry every layout is computed against hold up?
//!
//! `layouts.rs` is unit-tested against invented rectangles, which proves the
//! arithmetic and nothing about the numbers it is handed. Those come from
//! `windows::visible_frames`, which reads real `NSScreen`s and has never been
//! executed. A zero height or an empty list there would send every window to
//! a nonsense position while every test stayed green.
//!
//! Reads only. No window is created, moved or resized.

use kestrel_core::layouts::{Layout, Rect};
use kestrel_platform::windows::{self, Frame};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::MainThreadMarker;

fn main() {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("probe_displays must run on the main thread");
        std::process::exit(1);
    };

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let displays = windows::visible_frames(mtm);
    let mut failures = 0;

    println!("Displays\n");
    if displays.is_empty() {
        eprintln!("  none reported — every layout would have nothing to divide");
        std::process::exit(1);
    }
    for (index, frame) in displays.iter().enumerate() {
        println!(
            "  {index}  {:.0}x{:.0} at ({:.0}, {:.0})",
            frame.width, frame.height, frame.x, frame.y
        );
    }

    println!("\nInvariants every layout depends on\n");
    report(
        "every visible frame has a positive size",
        displays
            .iter()
            .all(|frame| frame.width > 0.0 && frame.height > 0.0),
        &mut failures,
    );
    // A display arranged above or left of the main one has negative Cocoa
    // coordinates. Every layout is computed from these numbers, so the
    // arithmetic has to survive them rather than assume a single screen at
    // the origin.
    let negative: Vec<&Frame> = displays
        .iter()
        .filter(|frame| frame.x < 0.0 || frame.y < 0.0)
        .collect();
    println!(
        "  {} display(s) sit at negative coordinates",
        negative.len()
    );
    report(
        "a window filling a negatively-placed display is attributed to it",
        negative.iter().all(|frame| {
            windows::display_of(**frame, &displays)
                .and_then(|index| displays.get(index))
                .is_some_and(|found| (found.x - frame.x).abs() < 1.0)
        }),
        &mut failures,
    );

    // A window filling a display must be attributed to that display, or a
    // layout command would compute against the wrong rectangle.
    let first = displays[0];
    report(
        "a window filling a display belongs to it",
        windows::display_of(first, &displays) == Some(0),
        &mut failures,
    );

    println!("\nHalves of display 0, computed from the real frame\n");
    let visible = to_rect(first);
    for (layout, name) in [
        (Layout::LeftHalf, "left half"),
        (Layout::RightHalf, "right half"),
    ] {
        let target = layout.target(visible, visible);
        println!(
            "  {name:<11} {:.0}x{:.0} at ({:.0}, {:.0})",
            target.width, target.height, target.x, target.y
        );
    }

    let left = Layout::LeftHalf.target(visible, visible);
    let right = Layout::RightHalf.target(visible, visible);
    report(
        "the two halves tile the display exactly",
        (left.width + right.width - visible.width).abs() < 1.0
            && (left.x - visible.x).abs() < 1.0
            && (right.x + right.width - (visible.x + visible.width)).abs() < 1.0,
        &mut failures,
    );

    if displays.len() >= 2 {
        println!("\nMoving a half-width window to the next display\n");
        let half = Frame {
            width: first.width / 2.0,
            ..first
        };
        match windows::next_display_frame(half, &displays) {
            Some(moved) => {
                println!(
                    "  lands at {:.0}x{:.0} ({:.0}, {:.0})",
                    moved.width, moved.height, moved.x, moved.y
                );
                report(
                    "it lands on a display rather than off every one",
                    windows::display_of(moved, &displays).is_some(),
                    &mut failures,
                );
            }
            None => report("the move produced a frame", false, &mut failures),
        }
    } else {
        println!("\nOne display, so there is nowhere to move to.");
    }

    if failures > 0 {
        eprintln!("\n{failures} invariant(s) did not hold.");
        std::process::exit(1);
    }
}

const fn to_rect(frame: Frame) -> Rect {
    Rect {
        x: frame.x,
        y: frame.y,
        width: frame.width,
        height: frame.height,
    }
}

fn report(what: &str, passed: bool, failures: &mut u32) {
    println!("  {}  {what}", if passed { "PASS" } else { "FAIL" });
    if !passed {
        *failures += 1;
    }
}
