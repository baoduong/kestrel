//! The one menu an agent application still needs.
//!
//! Kestrel is `LSUIElement`: no Dock icon, no menu bar, which is the whole
//! product premise (FR-001). What that premise quietly costs is editing.
//! macOS delivers Cmd-V, Cmd-C, Cmd-X and Cmd-A by matching them against the
//! main menu's key equivalents and only then walking the responder chain. An
//! application with no main menu has nowhere for that match to happen, so
//! every text field it owns silently refuses to paste — the search field and
//! every field in Preferences alike.
//!
//! The owner found it the obvious way: copied an API key, and could not put
//! it anywhere.
//!
//! The menu built here is never drawn. It exists so the key equivalents have
//! somewhere to resolve, and each item targets nil so AppKit sends the action
//! to whatever holds focus.

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::sel;
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSString, ns_string};

/// Installs the editing menu. Calling twice replaces it, which is harmless.
pub fn install(mtm: MainThreadMarker) {
    let main = NSMenu::new(mtm);

    let edit_item = NSMenuItem::new(mtm);
    let edit = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Edit"));

    for (title, selector, key, shift) in [
        ("Undo", sel!(undo:), "z", false),
        ("Redo", sel!(redo:), "z", true),
        ("Cut", sel!(cut:), "x", false),
        ("Copy", sel!(copy:), "c", false),
        ("Paste", sel!(paste:), "v", false),
        ("Select All", sel!(selectAll:), "a", false),
    ] {
        edit.addItem(&item(mtm, title, selector, key, shift));
    }

    edit_item.setSubmenu(Some(&edit));
    main.addItem(&edit_item);

    let app = NSApplication::sharedApplication(mtm);
    app.setMainMenu(Some(&main));
}

/// One item, targeting nil so the action goes to the first responder.
fn item(
    mtm: MainThreadMarker,
    title: &str,
    action: objc2::runtime::Sel,
    key: &str,
    shift: bool,
) -> Retained<NSMenuItem> {
    // SAFETY: `action` is a standard AppKit editing selector and the two
    // strings outlive the call. Sending it to nil — no target is set — is
    // the documented way to reach whatever holds focus.
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key),
        )
    };
    if shift {
        item.setKeyEquivalentModifierMask(
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
        );
    }
    item
}
