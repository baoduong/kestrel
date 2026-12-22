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

/// An OS permission Kestrel may need, and what it costs when refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Accessibility,
    InputMonitoring,
    Automation,
}

/// What is known about a permission right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Granted,
    Denied,
    /// Not knowable without trying. Automation is the case: macOS offers no
    /// query, only a refusal when an Apple event is actually sent.
    Unknown,
}

impl Permission {
    pub const ALL: &'static [Self] =
        &[Self::Accessibility, Self::InputMonitoring, Self::Automation];

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Accessibility => "Accessibility",
            Self::InputMonitoring => "Input Monitoring",
            Self::Automation => "Automation",
        }
    }

    /// What this permission buys, in the owner's terms.
    ///
    /// FR-058 requires explaining what a permission enables at the moment it
    /// is asked for. "Kestrel would like to control your computer" explains
    /// nothing; naming the feature does.
    #[must_use]
    pub const fn enables(self) -> &'static str {
        match self {
            Self::Accessibility => {
                "moving and resizing windows, and typing snippets into other applications"
            }
            Self::InputMonitoring => "expanding a keyword as you type it",
            Self::Automation => {
                "emptying the trash, restarting, shutting down and changing appearance"
            }
        }
    }

    /// Where the owner grants it.
    #[must_use]
    pub const fn settings_pane(self) -> &'static str {
        match self {
            Self::Accessibility => "Privacy & Security > Accessibility",
            Self::InputMonitoring => "Privacy & Security > Input Monitoring",
            Self::Automation => "Privacy & Security > Automation",
        }
    }

    /// What is currently known about this permission.
    ///
    /// Automation is always `Unknown`: there is no API that answers it, and
    /// guessing `Granted` would make the launcher claim a capability it has
    /// not got. It becomes known only when a command is refused.
    #[must_use]
    pub fn state(self) -> State {
        match self {
            // Corroborated rather than claimed: AXIsProcessTrusted has been
            // measured returning true in a process whose AX calls then fail.
            Self::Accessibility => {
                if crate::focus::accessibility_works() {
                    State::Granted
                } else {
                    State::Denied
                }
            }
            Self::InputMonitoring => input_monitoring_state(),
            Self::Automation => State::Unknown,
        }
    }
}

/// `IOHIDCheckAccess` with `kIOHIDRequestTypeListenEvent`, which reports
/// listen access without prompting for it.
fn input_monitoring_state() -> State {
    const LISTEN_EVENT: u32 = 1;
    const GRANTED: i32 = 0;
    const DENIED: i32 = 1;

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C-unwind" {
        fn IOHIDCheckAccess(request: u32) -> i32;
    }

    // SAFETY: takes an enum value by copy and only reads this process's
    // access state.
    match unsafe { IOHIDCheckAccess(LISTEN_EVENT) } {
        GRANTED => State::Granted,
        DENIED => State::Denied,
        _ => State::Unknown,
    }
}

/// Polls every permission and reports the ones that changed.
///
/// macOS sends no notification when a grant arrives, so the only way to
/// notice is to keep asking. Throttled, because each answer is a
/// cross-process round trip and the owner is off in System Settings.
pub struct PermissionWatcher {
    states: Vec<(Permission, State)>,
    last_checked: Instant,
}

impl Default for PermissionWatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl PermissionWatcher {
    #[must_use]
    pub fn new() -> Self {
        Self {
            states: Permission::ALL.iter().map(|p| (*p, p.state())).collect(),
            last_checked: Instant::now(),
        }
    }

    /// The current known state of one permission, without asking again.
    #[must_use]
    pub fn state(&self, permission: Permission) -> State {
        self.states
            .iter()
            .find(|(p, _)| *p == permission)
            .map_or(State::Unknown, |(_, state)| *state)
    }

    /// Records what an attempt discovered.
    ///
    /// Automation has no query, so a refusal observed while running a command
    /// is the only way its state is ever learned.
    pub fn observed(&mut self, permission: Permission, state: State) {
        if let Some(entry) = self.states.iter_mut().find(|(p, _)| *p == permission) {
            entry.1 = state;
        }
    }

    /// Re-checks if the interval has elapsed, returning every permission
    /// whose state changed so the caller can say so once rather than
    /// every tick.
    pub fn poll(&mut self) -> Vec<(Permission, State)> {
        if self.last_checked.elapsed() < POLL_INTERVAL {
            return Vec::new();
        }
        self.last_checked = Instant::now();

        let mut changed = Vec::new();
        for entry in &mut self.states {
            // Automation cannot be polled, so a state learned by observation
            // must not be overwritten by a guess.
            if entry.0 == Permission::Automation {
                continue;
            }
            let now = entry.0.state();
            if now != entry.1 {
                entry.1 = now;
                changed.push((entry.0, now));
            }
        }
        changed
    }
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
            trusted: crate::focus::accessibility_works(),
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
        // The API's claim is not the question; whether a query answers is.
        self.trusted = crate::focus::accessibility_works();
        self.trusted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_permission_says_what_it_enables_and_where_to_grant_it() {
        // FR-058 asks for an explanation at the moment of request. A blank
        // one would leave the owner approving something unexplained.
        for permission in Permission::ALL {
            assert_ne!(permission.title(), "");
            assert!(
                permission.enables().len() > 20,
                "{} needs a real explanation, not a label",
                permission.title()
            );
            assert!(permission.settings_pane().contains("Privacy & Security"));
        }
    }

    #[test]
    fn automation_is_never_claimed_to_be_granted_without_evidence() {
        // There is no API that answers it, and guessing Granted would make
        // the launcher claim a capability it may not have.
        assert_eq!(Permission::Automation.state(), State::Unknown);
    }

    #[test]
    fn polling_never_overwrites_what_an_attempt_discovered_about_automation() {
        let mut watcher = PermissionWatcher::new();
        watcher.observed(Permission::Automation, State::Denied);
        watcher.last_checked = Instant::now().checked_sub(POLL_INTERVAL * 2).unwrap();

        let _ = watcher.poll();
        assert_eq!(
            watcher.state(Permission::Automation),
            State::Denied,
            "a refusal observed while running a command is the only evidence there is"
        );
    }

    #[test]
    fn a_pollable_permission_answers_without_panicking() {
        // Whatever this machine has granted, both must return a state rather
        // than failing.
        for permission in [Permission::Accessibility, Permission::InputMonitoring] {
            let state = permission.state();
            assert!(matches!(
                state,
                State::Granted | State::Denied | State::Unknown
            ));
        }
    }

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
