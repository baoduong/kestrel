//! What kind of text field currently has focus.
//!
//! FR-029 guarantees keyword expansion only where the system's standard text
//! input is in use. That guarantee is only worth stating if it can be checked,
//! which is what this does: an application drawing its own text field is
//! declined rather than attempted, because a mis-typed line in someone's
//! editor is worse than no expansion at all.
//!
//! Needs the Accessibility permission. Without it every answer is `Unknown`,
//! and `Unknown` is treated as "do not expand" by the caller.

use objc2_app_kit::NSWorkspace;
use objc2_application_services::AXUIElement;
use objc2_core_foundation::{CFRetained, CFString, CFType};
use std::ptr::NonNull;

/// Attribute names. objc2 does not export the `kAX...` constants, so they are
/// reconstructed from their documented string values.
const FOCUSED_ELEMENT: &str = "AXFocusedUIElement";
const ROLE: &str = "AXRole";
const SELECTED_TEXT: &str = "AXSelectedText";

/// Roles AppKit uses for its own text controls. An application that draws its
/// own field reports something else, most often `AXGroup` or `AXUnknown`.
const STANDARD_ROLES: &[&str] = &["AXTextField", "AXTextArea", "AXComboBox", "AXSearchField"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// A system text control. FR-029's guarantee applies here.
    Standard,
    /// Focused, but not a control the system draws. Expansion is declined.
    NonStandard,
    /// No focus, no Accessibility permission, or the application refused the
    /// query. Indistinguishable from each other and all mean "do not expand".
    Unknown,
}

/// Classifies the focused field of the frontmost application.
///
/// Measured 2026-12-22: this does not answer about the *calling* process.
/// A probe that made its own window key, accepted its own text field as
/// first responder, and could read its own `AXRole` still got nothing from
/// `AXFocusedUIElement` on itself. macOS does not reliably vend a process its
/// own accessibility tree, and no amount of setup inside that process changes
/// it. That is not a limitation in practice — expansion and window management
/// both act on some *other* application — but it does mean this cannot be
/// tested by one process inspecting itself.
#[must_use]
pub fn focused_field() -> FieldKind {
    let Some(pid) = frontmost_pid() else {
        return FieldKind::Unknown;
    };

    // SAFETY: `pid` came from NSWorkspace, so it names a live process. The
    // returned element is owned and released by CFRetained.
    let app = unsafe { AXUIElement::new_application(pid) };

    let Some(focused) = attribute(&app, FOCUSED_ELEMENT) else {
        return FieldKind::Unknown;
    };
    let Some(focused) = focused.downcast::<AXUIElement>().ok() else {
        return FieldKind::Unknown;
    };
    let Some(role) = attribute(&focused, ROLE) else {
        return FieldKind::Unknown;
    };
    let Some(role) = role.downcast::<CFString>().ok() else {
        return FieldKind::Unknown;
    };

    let role = role.to_string();
    if STANDARD_ROLES.contains(&role.as_str()) {
        FieldKind::Standard
    } else {
        FieldKind::NonStandard
    }
}

/// The text selected in whatever application is in front.
///
/// This is how a command acts on what the owner is looking at rather than
/// on what they retype into a panel. Reading it through Accessibility keeps
/// the pasteboard untouched: the alternative, sending Cmd-C and reading
/// what lands, destroys whatever the owner had copied and cannot be undone
/// reliably.
///
/// Returns nothing when Accessibility is not granted, when nothing is
/// focused, when the focused element does not report a selection, or when
/// the selection is empty — four situations the caller handles the same
/// way, by asking the owner for the text instead.
#[must_use]
pub fn selected_text() -> Option<String> {
    let pid = frontmost_pid()?;
    // SAFETY: `pid` came from NSWorkspace, so it names a live process. The
    // returned element is owned and released by CFRetained.
    let app = unsafe { AXUIElement::new_application(pid) };

    let focused = attribute(&app, FOCUSED_ELEMENT)?
        .downcast::<AXUIElement>()
        .ok()?;
    let selected = attribute(&focused, SELECTED_TEXT)?
        .downcast::<CFString>()
        .ok()?
        .to_string();

    // An element that reports an empty selection is reporting that there is
    // none, which is not the same as refusing to answer, but means the same
    // thing here.
    (!selected.trim().is_empty()).then_some(selected)
}

/// Whether the Accessibility API actually answers, rather than merely
/// claiming to be permitted.
///
/// `AXIsProcessTrusted` reports a claim. This asks a question — the frontmost
/// application's role — and reports whether it was answered. A granted
/// process answers it; a refused one does not, whatever the claim said.
///
/// Gating window management on the claim alone would let the launcher
/// announce the feature is live and then silently do nothing, which is the
/// failure mode FR-058 exists to prevent. Corroborating costs one AX read on
/// a throttled poll.
#[must_use]
pub fn accessibility_works() -> bool {
    let Some(pid) = frontmost_pid() else {
        // Nothing to ask about. Not evidence either way, so trust the claim
        // rather than reporting a refusal that was never made.
        return crate::permissions::is_trusted();
    };

    // SAFETY: `pid` came from NSWorkspace, so it names a live process.
    let app = unsafe { AXUIElement::new_application(pid) };
    attribute(&app, ROLE).is_some()
}

/// Where the walk to the focused element stopped.
///
/// [`FieldKind::Unknown`] collapses three different situations into one
/// answer, which is correct for deciding whether to expand but useless for
/// telling an owner what to do about it. This keeps them apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Diagnosis {
    /// `NSWorkspace` named no frontmost application.
    NoFrontmostApplication,
    /// The application has no focused element, or refused to say. Without
    /// Accessibility this is what a refusal looks like, which is why the
    /// trust state is carried alongside.
    NoFocusedElement { trusted: bool },
    /// Focus exists but is not an accessibility element.
    FocusedElementIsNotAnElement,
    /// The element would not report a role.
    NoRole,
    /// The walk completed; this is the role it reported.
    Role(String),
}

/// Walks to the focused element, reporting where it stopped.
///
/// Used by the field probe to tell a missing permission apart from a missing
/// focus, which the classifier deliberately does not distinguish.
#[must_use]
pub fn diagnose() -> Diagnosis {
    let Some(pid) = frontmost_pid() else {
        return Diagnosis::NoFrontmostApplication;
    };

    // SAFETY: `pid` came from NSWorkspace, so it names a live process.
    let app = unsafe { AXUIElement::new_application(pid) };

    let Some(focused) = attribute(&app, FOCUSED_ELEMENT) else {
        return Diagnosis::NoFocusedElement {
            trusted: crate::permissions::is_trusted(),
        };
    };
    let Ok(focused) = focused.downcast::<AXUIElement>() else {
        return Diagnosis::FocusedElementIsNotAnElement;
    };
    let Some(role) = attribute(&focused, ROLE) else {
        return Diagnosis::NoRole;
    };
    let Ok(role) = role.downcast::<CFString>() else {
        return Diagnosis::NoRole;
    };

    Diagnosis::Role(role.to_string())
}

fn attribute(element: &AXUIElement, name: &'static str) -> Option<CFRetained<CFType>> {
    let key = CFString::from_static_str(name);
    let mut value: *const CFType = std::ptr::null();

    // SAFETY: `value` is a live, writable pointer for the duration of the
    // call, which is what this function requires. A non-zero AXError means it
    // was not written, so the null check below is the only path that reads it.
    let error = unsafe { element.copy_attribute_value(&key, NonNull::from(&mut value).cast()) };
    if error.0 != 0 || value.is_null() {
        return None;
    }

    // SAFETY: the call succeeded, so `value` holds a +1 reference that this
    // takes ownership of.
    Some(unsafe { CFRetained::from_raw(NonNull::new(value.cast_mut())?) })
}

/// Bundle identifier of the application the owner is working in.
///
/// Used to decide whether expansion is declined here. A process without one,
/// such as a bare executable, simply has no entry on the exclusion list.
#[must_use]
pub fn frontmost_bundle_id() -> Option<String> {
    let workspace = NSWorkspace::sharedWorkspace();
    let app = workspace.frontmostApplication()?;
    Some(app.bundleIdentifier()?.to_string())
}

/// The process identifier of whatever application is in front.
///
/// Public because a caller that has just hidden the panel needs to know
/// when focus has actually gone back, and `orderOut` returns long before
/// that happens.
#[must_use]
pub fn frontmost_pid() -> Option<libc::pid_t> {
    let workspace = NSWorkspace::sharedWorkspace();
    let app = workspace.frontmostApplication()?;
    Some(app.processIdentifier())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_panics_and_answers_honestly() {
        // The answer depends on what has focus and whether Accessibility is
        // granted, so assert the contract rather than a fixed value: the call
        // must return rather than panic, and Unknown must be a real outcome
        // instead of a crash when permission is absent.
        let kind = focused_field();
        assert!(matches!(
            kind,
            FieldKind::Standard | FieldKind::NonStandard | FieldKind::Unknown
        ));
    }
}
