//! Lookup tables for the hotkey editor and the per-layout preference keys.
//!
//! Kept apart from `state.rs` because these are data, not behaviour: adding a
//! key choice or a layout slug never changes how a binding is validated or
//! persisted.

use global_hotkey::hotkey::Code;
use kestrel_core::layouts::Layout;

/// Keys offered in the hotkey editor's key popup, with their on-screen
/// labels. Not the full `Code` enum: punctuation and numpad keys are left
/// out because a global launcher hotkey or window-layout binding is never
/// realistically one of them, and the shorter list is what keeps the popup
/// scannable with the keyboard's own type-ahead selection.
pub const KEY_CHOICES: &[(&str, Code)] = &[
    ("Space", Code::Space),
    ("Return", Code::Enter),
    ("Tab", Code::Tab),
    ("Escape", Code::Escape),
    ("Left Arrow", Code::ArrowLeft),
    ("Right Arrow", Code::ArrowRight),
    ("Up Arrow", Code::ArrowUp),
    ("Down Arrow", Code::ArrowDown),
    ("A", Code::KeyA),
    ("B", Code::KeyB),
    ("C", Code::KeyC),
    ("D", Code::KeyD),
    ("E", Code::KeyE),
    ("F", Code::KeyF),
    ("G", Code::KeyG),
    ("H", Code::KeyH),
    ("I", Code::KeyI),
    ("J", Code::KeyJ),
    ("K", Code::KeyK),
    ("L", Code::KeyL),
    ("M", Code::KeyM),
    ("N", Code::KeyN),
    ("O", Code::KeyO),
    ("P", Code::KeyP),
    ("Q", Code::KeyQ),
    ("R", Code::KeyR),
    ("S", Code::KeyS),
    ("T", Code::KeyT),
    ("U", Code::KeyU),
    ("V", Code::KeyV),
    ("W", Code::KeyW),
    ("X", Code::KeyX),
    ("Y", Code::KeyY),
    ("Z", Code::KeyZ),
    ("0", Code::Digit0),
    ("1", Code::Digit1),
    ("2", Code::Digit2),
    ("3", Code::Digit3),
    ("4", Code::Digit4),
    ("5", Code::Digit5),
    ("6", Code::Digit6),
    ("7", Code::Digit7),
    ("8", Code::Digit8),
    ("9", Code::Digit9),
    ("F1", Code::F1),
    ("F2", Code::F2),
    ("F3", Code::F3),
    ("F4", Code::F4),
    ("F5", Code::F5),
    ("F6", Code::F6),
    ("F7", Code::F7),
    ("F8", Code::F8),
    ("F9", Code::F9),
    ("F10", Code::F10),
    ("F11", Code::F11),
    ("F12", Code::F12),
];

/// Every layout in a fixed, stable order: the order the layout popup lists
/// them in, and the order `preferences::tests` walks to check every one has
/// a slug and a label.
pub const ALL_LAYOUTS: [Layout; 16] = [
    Layout::LeftHalf,
    Layout::RightHalf,
    Layout::TopHalf,
    Layout::BottomHalf,
    Layout::TopLeftQuarter,
    Layout::TopRightQuarter,
    Layout::BottomLeftQuarter,
    Layout::BottomRightQuarter,
    Layout::LeftThird,
    Layout::CenterThird,
    Layout::RightThird,
    Layout::LeftTwoThirds,
    Layout::RightTwoThirds,
    Layout::Maximize,
    Layout::Center,
    Layout::ReasonableSize,
];

/// The preference-key slug for one layout.
///
/// Matches the kebab-case names `kestrel-app/src/main.rs`'s `layout_named`
/// already uses for its hardcoded default bindings (`"left-half"`,
/// `"maximize"`, and so on), so a later change wiring these stored bindings
/// into the live hotkey manager needs no translation table of its own.
#[must_use]
pub const fn layout_slug(layout: Layout) -> &'static str {
    match layout {
        Layout::LeftHalf => "left-half",
        Layout::RightHalf => "right-half",
        Layout::TopHalf => "top-half",
        Layout::BottomHalf => "bottom-half",
        Layout::TopLeftQuarter => "top-left-quarter",
        Layout::TopRightQuarter => "top-right-quarter",
        Layout::BottomLeftQuarter => "bottom-left-quarter",
        Layout::BottomRightQuarter => "bottom-right-quarter",
        Layout::LeftThird => "left-third",
        Layout::CenterThird => "center-third",
        Layout::RightThird => "right-third",
        Layout::LeftTwoThirds => "left-two-thirds",
        Layout::RightTwoThirds => "right-two-thirds",
        Layout::Maximize => "maximize",
        Layout::Center => "center",
        Layout::ReasonableSize => "reasonable-size",
    }
}

/// The layout popup's on-screen label for one layout.
#[must_use]
pub const fn layout_label(layout: Layout) -> &'static str {
    match layout {
        Layout::LeftHalf => "Left Half",
        Layout::RightHalf => "Right Half",
        Layout::TopHalf => "Top Half",
        Layout::BottomHalf => "Bottom Half",
        Layout::TopLeftQuarter => "Top-Left Quarter",
        Layout::TopRightQuarter => "Top-Right Quarter",
        Layout::BottomLeftQuarter => "Bottom-Left Quarter",
        Layout::BottomRightQuarter => "Bottom-Right Quarter",
        Layout::LeftThird => "Left Third",
        Layout::CenterThird => "Center Third",
        Layout::RightThird => "Right Third",
        Layout::LeftTwoThirds => "Left Two-Thirds",
        Layout::RightTwoThirds => "Right Two-Thirds",
        Layout::Maximize => "Maximize",
        Layout::Center => "Center",
        Layout::ReasonableSize => "Reasonable Size",
    }
}

#[cfg(test)]
mod tests {
    use super::{ALL_LAYOUTS, KEY_CHOICES, layout_label, layout_slug};
    use std::collections::HashSet;

    #[test]
    fn every_layout_has_a_unique_slug_and_a_nonempty_label() {
        let mut slugs = HashSet::new();
        for layout in ALL_LAYOUTS {
            let slug = layout_slug(layout);
            assert_ne!(slug, "");
            assert!(slugs.insert(slug), "duplicate slug: {slug}");
            assert_ne!(layout_label(layout), "");
        }
        assert_eq!(slugs.len(), ALL_LAYOUTS.len());
    }

    #[test]
    fn layout_slugs_match_the_kebab_case_names_main_rs_already_uses() {
        // kestrel-app/src/main.rs::layout_named hardcodes these seven; a
        // slug drifting from them would silently orphan a stored binding
        // the day main.rs starts reading preferences instead of defaults.
        for (layout, expected) in [
            (super::Layout::LeftHalf, "left-half"),
            (super::Layout::RightHalf, "right-half"),
            (super::Layout::TopHalf, "top-half"),
            (super::Layout::BottomHalf, "bottom-half"),
            (super::Layout::Maximize, "maximize"),
            (super::Layout::Center, "center"),
            (super::Layout::ReasonableSize, "reasonable-size"),
        ] {
            assert_eq!(layout_slug(layout), expected);
        }
    }

    #[test]
    fn every_key_choice_has_a_unique_nonempty_label() {
        let mut labels = HashSet::new();
        for (label, _code) in KEY_CHOICES {
            assert_ne!(*label, "");
            assert!(labels.insert(label), "duplicate key label: {label}");
        }
    }
}
