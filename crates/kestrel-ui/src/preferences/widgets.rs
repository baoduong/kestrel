//! Small, consistently styled AppKit control builders shared by every
//! preferences section.
//!
//! Every builder uses `initWithFrame`, never the `+buttonWithTitle:…`
//! convenience constructors: those default to Auto Layout
//! (`translatesAutoresizingMaskIntoConstraints = NO`), and this crate lays
//! out every view by explicit frame, as `panel.rs` and `results.rs` already
//! do. Mixing the two would leave a button ignoring the frame this code
//! sets for it.
//!
//! None of these wire a target-action pair: a control here is read on
//! demand (when the button that acts on it is pressed) rather than
//! subscribed to, so plain checkboxes and pop-ups need none. Callers that do
//! need a live callback (an action pop-up, a Save button) call
//! `setTarget`/`setAction` themselves at the point they have a delegate to
//! offer, with their own `SAFETY` comment.

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSBezelStyle, NSButton, NSButtonType, NSColor, NSFont, NSPopUpButton, NSTextField,
};
use objc2_foundation::{MainThreadMarker, NSRect, NSString};

pub const ROW_HEIGHT: f64 = 24.0;
pub const LABEL_FONT_SIZE: f64 = 13.0;
pub const CAPTION_FONT_SIZE: f64 = 11.0;

/// A left-aligned, non-editable caption. `emphasized` is for a section's own
/// title; an ordinary field label uses the secondary colour the rest of the
/// crate already uses for subordinate text (`results.rs`'s subtitles).
#[must_use]
pub fn label(
    mtm: MainThreadMarker,
    frame: NSRect,
    text: &str,
    emphasized: bool,
) -> Retained<NSTextField> {
    let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), frame);
    field.setBezeled(false);
    field.setDrawsBackground(false);
    field.setEditable(false);
    field.setSelectable(false);
    let size = if emphasized {
        LABEL_FONT_SIZE
    } else {
        CAPTION_FONT_SIZE
    };
    field.setFont(Some(&NSFont::systemFontOfSize(size)));
    let color = if emphasized {
        NSColor::labelColor()
    } else {
        NSColor::secondaryLabelColor()
    };
    field.setTextColor(Some(&color));
    field.setStringValue(&NSString::from_str(text));
    field
}

/// A free-text entry field, read by its caller rather than observed.
#[must_use]
pub fn text_field(
    mtm: MainThreadMarker,
    frame: NSRect,
    placeholder: &str,
) -> Retained<NSTextField> {
    let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), frame);
    field.setBezeled(true);
    field.setEditable(true);
    field.setSelectable(true);
    field.setFont(Some(&NSFont::systemFontOfSize(LABEL_FONT_SIZE)));
    field.setPlaceholderString(Some(&NSString::from_str(placeholder)));
    field
}

/// A checkbox with no target-action: its `state()` is read when the control
/// that acts on it (a Save button) is pressed.
#[must_use]
pub fn checkbox(mtm: MainThreadMarker, frame: NSRect, title: &str) -> Retained<NSButton> {
    let button = NSButton::initWithFrame(NSButton::alloc(mtm), frame);
    button.setButtonType(NSButtonType::Switch);
    button.setTitle(&NSString::from_str(title));
    button
}

/// A standard push button with no target-action wired yet; the caller sets
/// `setTarget`/`setAction` once it has a delegate to hand them.
#[must_use]
pub fn push_button(mtm: MainThreadMarker, frame: NSRect, title: &str) -> Retained<NSButton> {
    let button = NSButton::initWithFrame(NSButton::alloc(mtm), frame);
    // `Rounded` is deprecated in favour of `Push`, the same bezel under its
    // current name.
    button.setBezelStyle(NSBezelStyle::Push);
    button.setTitle(&NSString::from_str(title));
    button
}

/// A pop-up menu listing `items` in order, selecting the first by default.
/// No target-action: the caller reads `indexOfSelectedItem` on demand,
/// except for the one pop-up (the hotkey editor's action selector) that
/// genuinely needs to react live, which wires its own action explicitly.
#[must_use]
pub fn popup(mtm: MainThreadMarker, frame: NSRect, items: &[&str]) -> Retained<NSPopUpButton> {
    let control = NSPopUpButton::initWithFrame(NSPopUpButton::alloc(mtm), frame);
    for item in items {
        control.addItemWithTitle(&NSString::from_str(item));
    }
    control
}
