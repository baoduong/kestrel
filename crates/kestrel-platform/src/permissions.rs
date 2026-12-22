//! Whether the owner has granted Accessibility, and asking for it.
//!
//! Window management cannot work without this permission, and macOS sends no
//! notification when it is granted: the only way to find out is to keep
//! asking. [`TrustWatcher`] does that on an interval so a run loop ticking at
//! display rate does not hammer the API sixty times a second.
//!
//! Refusing costs window management alone. The launcher, calculator and
//! snippets keep working (Principle V).

use objc2_application_services::kAXTrustedCheckOptionPrompt;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFType};
use std::time::{Duration, Instant};

/// How long to wait between checks while trust is withheld.
///
/// The owner is switching to System Settings, finding Kestrel in a list and
/// ticking a box. A second's lag on noticing is imperceptible against that,
/// and the call is a cross-process round trip worth making rarely.
const POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Whether this process may use the Accessibility API, asking nothing.
#[must_use]
pub fn is_trusted() -> bool {
    // SAFETY: takes no arguments and only reads this process's trust state.
    unsafe { objc2_application_services::AXIsProcessTrusted() }
}

/// Asks macOS to show the Accessibility prompt, and reports trust as it
/// stands right now.
///
/// Almost always returns `false`: the prompt only opens System Settings, and
/// the owner has not ticked anything yet when this returns. Poll afterwards
/// with [`TrustWatcher`] rather than treating the answer as final.
#[must_use]
pub fn request_trust() -> bool {
    let key = unsafe { kAXTrustedCheckOptionPrompt };
    let options = CFDictionary::<CFType, CFType>::from_slices(
        &[key.as_ref() as &CFType],
        &[CFBoolean::new(true).as_ref() as &CFType],
    );

    // SAFETY: the dictionary outlives the call and holds the single documented
    // option key.
    unsafe { objc2_application_services::AXIsProcessTrustedWithOptions(Some(options.as_opaque())) }
}

/// Watches for Accessibility being granted.
///
/// macOS reports nothing when the owner ticks the box, so this polls. Once
/// trust is held it stops asking: trust is not revoked without restarting the
/// process, so a granted answer is final for this session.
pub struct TrustWatcher {
    trusted: bool,
    last_checked: Instant,
}

impl Default for TrustWatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl TrustWatcher {
    #[must_use]
    pub fn new() -> Self {
        Self {
            trusted: is_trusted(),
            last_checked: Instant::now(),
        }
    }

    /// Whether trust was held as of the last check, without making one.
    #[must_use]
    pub const fn trusted(&self) -> bool {
        self.trusted
    }

    /// Re-checks if the interval has elapsed, and reports whether this call is
    /// the one that saw trust arrive.
    ///
    /// The caller uses that edge to say so once rather than every tick.
    pub fn poll(&mut self) -> bool {
        if self.trusted || self.last_checked.elapsed() < POLL_INTERVAL {
            return false;
        }

        self.last_checked = Instant::now();
        self.trusted = is_trusted();
        self.trusted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_without_panicking_whatever_the_grant_state() {
        let _ = is_trusted();
    }

    #[test]
    fn a_watcher_that_already_has_trust_stops_asking() {
        let mut watcher = TrustWatcher {
            trusted: true,
            last_checked: Instant::now().checked_sub(POLL_INTERVAL * 2).unwrap(),
        };
        // Already granted, so there is no arriving edge to report even though
        // the interval has long elapsed.
        assert!(!watcher.poll());
        assert!(watcher.trusted());
    }

    #[test]
    fn a_watcher_waits_out_the_interval_before_asking_again() {
        let mut watcher = TrustWatcher {
            trusted: false,
            last_checked: Instant::now(),
        };
        assert!(!watcher.poll(), "asked again before the interval elapsed");
    }
}
