//! Does the hotkey still fire after the machine sleeps? (T139)
//!
//! Carbon's `RegisterEventHotKey` is expected to survive a sleep/wake cycle,
//! but "expected to" is not evidence, and nothing in the launcher would say
//! so if it stopped: the owner would just press the key and get nothing.
//!
//! This registers the real binding and reports every press with the time
//! since the last one. Close the lid, open it, press the key. A press that
//! still arrives is the answer.
//!
//! Needs no permission: Carbon hotkeys are not an input tap.

use kestrel_platform::hotkey::{Action, Binding, Hotkeys};
use kestrel_ui::runloop;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::MainThreadMarker;
use std::time::{Duration, Instant};

/// Long enough to sleep the machine, wake it and try a few presses.
const WINDOW: Duration = Duration::from_secs(600);

fn main() {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("must run on the main thread");
        std::process::exit(1);
    };

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let binding = Binding::default();
    let mut hotkeys = match Hotkeys::new() {
        Ok(hotkeys) => hotkeys,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    if let Err(error) = hotkeys.bind(binding, Action::Summon) {
        eprintln!("{error}");
        std::process::exit(1);
    }

    println!(
        "Press {} whenever you like. Sleep the machine, wake it, press it again.\n\
         Watching for {} minutes; Control-C to stop.\n",
        binding.describe(),
        WINDOW.as_secs() / 60
    );

    let started = Instant::now();
    let mut last = started;
    let mut presses = 0_u32;

    while started.elapsed() < WINDOW {
        runloop::pump_once(mtm, Duration::from_millis(50));

        for action in hotkeys.poll() {
            if action != Action::Summon {
                continue;
            }
            presses += 1;
            let now = Instant::now();
            println!(
                "  press {presses:<3} at +{:.0}s  ({:.0}s since the last)",
                started.elapsed().as_secs_f64(),
                now.duration_since(last).as_secs_f64()
            );
            last = now;
        }
    }

    println!("\n{presses} presses seen.");
    if presses == 0 {
        eprintln!(
            "Nothing arrived, so this says nothing about sleep: either the key\n\
             was never pressed, or the binding was already taken by another\n\
             application. Run it again and press the key."
        );
        std::process::exit(1);
    }
    println!(
        "A press recorded after a wake is the evidence T139 asks for.\n\
         Presses before the first sleep only show the binding works at all."
    );
}
