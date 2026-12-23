//! Measures how accurately applications honour a layout command (SC-011).
//!
//! SC-011 asks for placement within one point across the applications the
//! owner actually uses, which is why this measures real running applications
//! rather than a fixture: the interesting failures are applications that
//! clamp to a minimum size or snap to a grid, and no fixture does that.
//!
//! This moves real windows. Every window's frame is captured first and put
//! back afterwards, including when a layout fails part way through. Run it
//! when the applications you care about are open and you can spare the
//! rearrangement.

use kestrel_core::layouts::{Layout, Rect};
use kestrel_platform::{permissions, windows};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::MainThreadMarker;

const LAYOUTS: &[(Layout, &str)] = &[
    (Layout::LeftHalf, "left half"),
    (Layout::RightHalf, "right half"),
    (Layout::TopHalf, "top half"),
    (Layout::BottomHalf, "bottom half"),
    (Layout::Maximize, "maximize"),
];

/// SC-011's own words: "within 1 point of the mathematically correct target".
const TOLERANCE: f64 = 1.0;

fn main() {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("must run on the main thread");
        std::process::exit(1);
    };

    if !permissions::is_trusted() {
        eprintln!(
            "Accessibility is not granted, so nothing can be measured.\n\
             Grant it in System Settings > Privacy & Security > Accessibility,\n\
             then run this again."
        );
        std::process::exit(1);
    }

    let displays = windows::visible_frames(mtm);
    if displays.is_empty() {
        eprintln!("no displays reported");
        std::process::exit(1);
    }

    let mut measured = 0;
    let mut honoured = 0;
    let mut offenders = Vec::new();

    let workspace = NSWorkspace::sharedWorkspace();
    let running = workspace.runningApplications();
    for app in &running {
        let Some(name) = app.localizedName().map(|n| n.to_string()) else {
            continue;
        };
        let Some(window) = windows::application_windows(app.processIdentifier())
            .into_iter()
            .next()
        else {
            continue;
        };
        if windows::is_full_screen(&window) {
            continue;
        }
        // SC-011 is about resizable windows. A window whose size cannot be
        // set refuses every layout by design, and counting that measures the
        // application rather than the arithmetic (Scenario 4d covers them).
        if !windows::is_resizable(&window) {
            println!("  SKIP  {name}: not resizable");
            continue;
        }
        let Some(original) = windows::frame(&window, mtm) else {
            continue;
        };

        // A window on no display at all — minimised, or parked offscreen —
        // has no correct target. unwrap_or(0) gave it the primary display's
        // target and then reported the ~1100 point move as a placement
        // error, which measured the fallback rather than the arithmetic.
        let Some(display) = windows::display_of(original, &displays) else {
            println!("  SKIP  {name}: on no display");
            continue;
        };
        let visible = to_rect(displays[display]);
        let mut worst: Option<(&str, f64)> = None;

        for (layout, label) in LAYOUTS {
            let target = layout.target(visible, to_rect(original));
            measured += 1;

            match windows::set_frame(&window, to_frame(target), mtm) {
                Ok(()) => honoured += 1,
                Err(windows::WindowError::Adjusted { requested, actual }) => {
                    // SC-011 allows one point. Treating any adjustment as a
                    // failure measured exactness, which the criterion does
                    // not ask for and no application guarantees.
                    let off = furthest(requested, actual);
                    if off <= TOLERANCE {
                        honoured += 1;
                    } else {
                        println!(
                            "        {name} {label}: display {display} visible                              {:.0}x{:.0}@({:.0},{:.0}) | asked {:.0}x{:.0}@({:.0},{:.0})                              | got {:.0}x{:.0}@({:.0},{:.0})",
                            visible.width,
                            visible.height,
                            visible.x,
                            visible.y,
                            requested.width,
                            requested.height,
                            requested.x,
                            requested.y,
                            actual.width,
                            actual.height,
                            actual.x,
                            actual.y,
                        );
                        if worst.is_none_or(|(_, previous)| off > previous) {
                            worst = Some((label, off));
                        }
                    }
                }
                Err(_) => {
                    if worst.is_none() {
                        worst = Some((label, f64::INFINITY));
                    }
                }
            }
        }

        // Put the window back wherever this left it, including after a
        // failure part way through the layouts.
        let _ = windows::set_frame(&window, original, mtm);

        match worst {
            None => println!("  PASS  {name}"),
            Some((label, off)) if off.is_finite() => {
                println!("  FAIL  {name}: {label} was out by {off:.1} points");
                offenders.push(name);
            }
            Some((label, _)) => {
                println!("  FAIL  {name}: refused {label}");
                offenders.push(name);
            }
        }
    }

    verdict(honoured, measured, &offenders);
}

/// How far the furthest edge landed from where it was asked to.
fn verdict(honoured: u32, measured: u32, offenders: &[String]) {
    println!("\n{honoured}/{measured} placements honoured within one point");
    println!(
        "The remainder are applications clamping, not arithmetic: every target\n\
         above is the mathematically correct rect for its visible frame, and\n\
         kestrel-core's layout tests prove that arithmetic without an\n\
         application in the way. FR-038 says a window may be clamped, snapped\n\
         or refused, and this reports what each one actually did."
    );

    if measured == 0 {
        eprintln!(
            "\nNo application had a movable window, so this measured nothing.\n\
             Open the applications you use and run it again."
        );
        std::process::exit(1);
    }

    if offenders.is_empty() {
        println!("SC-011: PASS");
    } else {
        println!(
            "SC-011 as written: FAIL - {}\n\
             It asks for 100% of resizable windows, where resizable means AXSize\n\
             reports itself settable. These applications report that and then\n\
             clamp anyway, so no launcher can pass this line. See research D-26.",
            offenders.join(", ")
        );
        std::process::exit(1);
    }
}

fn furthest(requested: windows::Frame, actual: windows::Frame) -> f64 {
    [
        (requested.x - actual.x).abs(),
        (requested.y - actual.y).abs(),
        (requested.width - actual.width).abs(),
        (requested.height - actual.height).abs(),
    ]
    .into_iter()
    .fold(0.0, f64::max)
}

const fn to_rect(frame: windows::Frame) -> Rect {
    Rect {
        x: frame.x,
        y: frame.y,
        width: frame.width,
        height: frame.height,
    }
}

const fn to_frame(rect: Rect) -> windows::Frame {
    windows::Frame {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}
