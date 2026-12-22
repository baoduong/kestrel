//! Driving the AppKit event loop.
//!
//! A window that is never given event-loop time draws once and then goes grey
//! and unresponsive, so anything that puts a panel on screen has to pump
//! events. `NSApplication::run` never returns, which is fine for the shipping
//! agent but useless for a bounded demo or a test, so this exposes a pump that
//! stops.

use objc2_app_kit::{NSApplication, NSEventMask};
use objc2_foundation::{MainThreadMarker, NSDate, NSDefaultRunLoopMode};
use std::time::{Duration, Instant};

const POLL: f64 = 0.05;

/// Processes events already queued, waiting at most `timeout` for the first,
/// then returns so the caller can do its own work.
///
/// The agent's main loop has to interleave AppKit with polling the hotkey, so
/// it cannot hand control to `run()` and never get it back.
pub fn pump_once(mtm: MainThreadMarker, timeout: Duration) {
    let app = NSApplication::sharedApplication(mtm);
    let until = NSDate::dateWithTimeIntervalSinceNow(timeout.as_secs_f64());

    loop {
        // SAFETY: main-thread-only, and the MainThreadMarker proves we are on
        // it. Dequeuing is sound because this application owns the queue.
        let event = unsafe {
            app.nextEventMatchingMask_untilDate_inMode_dequeue(
                NSEventMask::Any,
                Some(&until),
                NSDefaultRunLoopMode,
                true,
            )
        };
        match event {
            Some(event) => app.sendEvent(&event),
            None => break,
        }
    }
}

/// Pumps AppKit events until `duration` elapses, then returns.
pub fn pump_until(mtm: MainThreadMarker, duration: Duration) {
    let app = NSApplication::sharedApplication(mtm);
    let deadline = Instant::now() + duration;

    while Instant::now() < deadline {
        let until = NSDate::dateWithTimeIntervalSinceNow(POLL);

        // SAFETY: main-thread-only, and the MainThreadMarker proves we are on
        // it. Dequeuing is sound because this application owns the queue.
        let event = unsafe {
            app.nextEventMatchingMask_untilDate_inMode_dequeue(
                NSEventMask::Any,
                Some(&until),
                NSDefaultRunLoopMode,
                true,
            )
        };

        if let Some(event) = event {
            app.sendEvent(&event);
        }
    }
}
