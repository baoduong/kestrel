//! Reading and writing the current pasteboard item.
//!
//! Deliberately small. Clipboard history left scope on 2026-12-22, so there
//! is no `changeCount` polling, no privacy-marker filter, and nothing stored.
//! Kestrel writes a calculation result (FR-018) and reads the current item for
//! the `{clipboard}` snippet placeholder (FR-030). Both happen only on an
//! explicit user action.
//!
//! If history ever returns, it does not belong here: it would need a poll
//! timer and the concealed/transient filter research D-05 described.

use objc2_app_kit::NSPasteboard;
use objc2_foundation::{NSString, ns_string};

/// Replaces the pasteboard contents with `text`.
///
/// Clearing first is required: `NSPasteboard` accumulates types otherwise, and
/// a stale representation from the previous owner can win when the receiving
/// application asks for a different type than the one just written.
pub fn write_text(text: &str) {
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();
    pasteboard.setString_forType(
        &NSString::from_str(text),
        ns_string!("public.utf8-plain-text"),
    );
}

/// Writes text the owner did not ask to keep.
///
/// Used when a long snippet is routed through the pasteboard instead of
/// synthesised keystrokes. The transient marker is the convention other
/// clipboard managers honour, so the borrowed item does not end up in their
/// history. Kestrel keeps no history of its own, but polluting someone else's
/// is still rude.
pub fn write_transient(text: &str) {
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();
    pasteboard.setString_forType(
        &NSString::from_str(text),
        ns_string!("public.utf8-plain-text"),
    );
    pasteboard.setString_forType(ns_string!(""), ns_string!("org.nspasteboard.TransientType"));
}

/// The current pasteboard text, if it holds any.
#[must_use]
pub fn read_text() -> Option<String> {
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard
        .stringForType(ns_string!("public.utf8-plain-text"))
        .map(|s| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test, not several.
    ///
    /// The system pasteboard is a single global resource, so separate tests
    /// would race each other under the default parallel runner and fail for
    /// reasons that have nothing to do with the code.
    ///
    /// It also belongs to whoever is running the tests, so the original
    /// contents are put back.
    #[test]
    fn writes_and_reads_the_current_item() {
        let original = read_text();

        // Non-ASCII on purpose: the type constant declares UTF-8, and the
        // wrong one turns Vietnamese into replacement characters without
        // failing outright.
        let sample = "Kestrel xin chào 1 234,5";
        write_text(sample);
        assert_eq!(
            read_text().as_deref(),
            Some(sample),
            "round trip lost or mangled the text"
        );

        write_text("second");
        assert_eq!(
            read_text().as_deref(),
            Some("second"),
            "a second write must replace the first, not accumulate a type"
        );

        if let Some(original) = original {
            write_text(&original);
        }
    }
}
