//! The summon panel: borderless, non-activating, and able to appear over a
//! full-screen application.
//!
//! The panel is built once at launch and then only shown and hidden. That is
//! the architectural bet behind SC-001: a summon costs one show, never one
//! construction. Spike S-01 measured a show at 0.75-0.85 ms p95 against a
//! 100 ms budget, and a first-ever show at 21-25 ms, which is why construction
//! must not land on the hotkey path.

use objc2::DefinedClass;
use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSPanel, NSScreen, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};

use crate::search::{Command, Shared};

define_class!(
    // A borderless NSPanel returns false from canBecomeKeyWindow by default and
    // silently refuses key status, so every keystroke goes to the application
    // underneath. NonactivatingPanel is not sufficient on its own; this was
    // measured by crates/kestrel-bench/src/bin/verify_panel.rs, which failed
    // its key-status assertion before this subclass existed.
    #[unsafe(super(NSPanel, NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "KestrelPanel"]
    #[ivars = PanelState]
    pub struct KestrelPanel;

    impl KestrelPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            true
        }

        // Without this the panel cannot be the main window, which some AppKit
        // paths require before they will route text input to it.
        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            true
        }

        /// Closes the panel when the owner clicks somewhere else.
        ///
        /// A launcher that stays open after you have moved on is a launcher
        /// you have to come back to and dismiss, which is the opposite of
        /// what it is for. Escape still works; this removes the need to aim
        /// at the panel first in order to use it.
        ///
        /// The panel is not hidden here: the launcher's loop does that, so
        /// the state behind the panel is settled in one place. It is not
        /// sent as Escape either. Escape on a typed query clears the query
        /// and stays open, which made clicking away wipe what the owner had
        /// typed and leave the panel up and no longer key, where no further
        /// click could close it. Clicking away always closes, and keeps the
        /// query for the next summon.
        #[unsafe(method(resignKeyWindow))]
        fn resign_key_window(&self) {
            // SAFETY: calling through to NSWindow's own implementation,
            // which this overrides and must not replace.
            unsafe {
                let _: () = msg_send![super(self), resignKeyWindow];
            }
            // `dismiss` orders the window out, which resigns key as well.
            // Noting it then would close whatever the owner summons next.
            if self.isVisible() {
                self.ivars().shared.note_focus_lost();
            }
        }

        /// Claims Cmd-C and Cmd-V while an extension's answer is on screen.
        ///
        /// They have to be taken here. A key equivalent is matched against
        /// the main menu and then sent to the first responder, which is the
        /// field editor, and it copies and pastes the query text — useful
        /// everywhere except on top of an answer the owner is deciding what
        /// to do with. Returning false the rest of the time leaves the
        /// editor's own behaviour exactly as it was.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &objc2_app_kit::NSEvent) -> objc2::runtime::Bool {
            let state = self.ivars();
            if !event
                .modifierFlags()
                .contains(objc2_app_kit::NSEventModifierFlags::Command)
            {
                return objc2::runtime::Bool::NO;
            }

            let characters = event.charactersIgnoringModifiers();
            let Some(command) = chord(
                characters.map(|c| c.to_string()).as_deref(),
                state.answering.get(),
            ) else {
                return objc2::runtime::Bool::NO;
            };
            state.shared.pending.borrow_mut().push(command);
            objc2::runtime::Bool::YES
        }
    }
);

/// Which command a Command-chord means, if any.
///
/// Lifted out of `performKeyEquivalent` so that it can be tested. These
/// four chords are the only way to reach pinning, the answer clipboard and
/// the action menu, and the method they lived in is `unsafe` objc that no
/// test could call: the mapping compiled without anything ever checking
/// that a key still reached the feature behind it.
fn chord(characters: Option<&str>, answering: bool) -> Option<Command> {
    match characters {
        // Always available: pinning is about the row under the selection,
        // and there is always one of those.
        Some("\r") => Some(Command::ToggleFavorite),
        // FR-006's secondary action menu. Whether the selected result has
        // one to show is the menu's decision, not this key's.
        Some("k") => Some(Command::OpenActions),
        // Only on top of an answer. Everywhere else these belong to the
        // field editor, which copies and pastes the query.
        Some("c") if answering => Some(Command::CopyAnswer),
        Some("v") if answering => Some(Command::ReplaceSelection),
        _ => None,
    }
}

const WIDTH: f64 = 680.0;

/// The query field's height, the gap above and below the rows, and the
/// footer. Everything except the rows themselves.
///
/// A panel that is always its tallest reads as something that failed to
/// load: with one row of content, seven eighths of it is empty, and the eye
/// goes looking for what is missing instead of reading the answer. Spotlight
/// and Raycast both fit the panel to what is in it.
pub const QUERY_HEIGHT: f64 = 52.0;
pub const FOOTER_HEIGHT: f64 = 28.0;
pub const GAP: f64 = 8.0;
/// What a panel measures with no rows at all.
pub const BASE_HEIGHT: f64 = QUERY_HEIGHT + GAP + GAP + FOOTER_HEIGHT;
const FOOTER_FONT_SIZE: f64 = 12.0;
/// The panel's corner, from the concept.
const CORNER_RADIUS: f64 = 12.0;
const HEIGHT: f64 = 420.0;

/// Fraction of the screen height the panel's top edge sits below. Centring
/// vertically puts the query field lower than the eye expects; launchers in
/// this category sit high, and the eye tracks there without being led.
const VERTICAL_BIAS: f64 = 0.28;

/// Above normal windows but below the menu bar. `NSStatusWindowLevel` is 25;
/// using the raw value keeps the panel over full-screen content without
/// claiming the level the system reserves for alerts.
const PANEL_LEVEL: isize = 25;

/// What the panel class needs to decide whether a key equivalent is its own.
pub struct PanelState {
    shared: std::rc::Rc<Shared>,
    /// Set while an answer is on screen; the only time Cmd-C and Cmd-V mean
    /// something other than editing the query.
    answering: std::cell::Cell<bool>,
}

pub struct Panel {
    window: Retained<KestrelPanel>,
    content: Retained<NSVisualEffectView>,
    /// What the panel is listing, at the bottom left.
    footer_context: Retained<objc2_app_kit::NSTextField>,
    /// The keys that do something right now, at the bottom right.
    ///
    /// Permanent rather than occasional. Kestrel's rule is that every
    /// affordance names its key, and a footer that appears in one state out
    /// of ten reads as part of that state rather than part of the panel.
    footer_keys: Retained<objc2_app_kit::NSTextField>,
    /// The hairline above the footer band.
    footer_rule: Retained<objc2_app_kit::NSBox>,
}

impl Panel {
    /// Builds the panel and leaves it hidden.
    pub fn new(mtm: MainThreadMarker, shared: std::rc::Rc<Shared>) -> Self {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, HEIGHT));

        // Borderless alone cannot take key status. NonactivatingPanel is what
        // lets the panel accept typing without stealing activation from the
        // application the owner was working in, which is what makes FR-004's
        // "restore focus on dismiss" possible at all.
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;

        // The designated initializer is declared on NSPanel, so the typed
        // binding only accepts Allocated<NSPanel> and cannot take our subclass.
        // Sending the selector directly is the supported way to run a
        // superclass initializer against a subclass allocation.
        //
        // SAFETY: KestrelPanel is declared above with NSPanel as its
        // superclass, so it responds to this selector with these argument
        // types, and the initializer returns an instance of the receiver's
        // class. Called on the main thread, as the MainThreadMarker proves.
        let allocated = KestrelPanel::alloc(mtm).set_ivars(PanelState {
            shared,
            answering: std::cell::Cell::new(false),
        });
        let window: Retained<KestrelPanel> = unsafe {
            msg_send![
                super(allocated),
                initWithContentRect: frame,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        };

        // CanJoinAllSpaces plus FullScreenAuxiliary is the pair that satisfies
        // FR-002: the panel appears over a full-screen application instead of
        // forcing a space switch.
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        window.setLevel(PANEL_LEVEL);
        window.setOpaque(false);
        window.setHasShadow(true);
        window.setBackgroundColor(Some(&NSColor::clearColor()));

        // Dismissing on focus loss is FR-004. Letting AppKit do it avoids a
        // race between our own resign-key handling and the panel ordering out.
        window.setHidesOnDeactivate(false);

        let content = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
        content.setMaterial(NSVisualEffectMaterial::HUDWindow);
        content.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        content.setState(NSVisualEffectState::Active);
        // The window is borderless and clear, so whatever shape this view
        // takes is the shape of the panel. Left square, it filled its frame
        // to the corner and read as a grey box with a hairline around it,
        // against rounded icons and a rounded selection inside it.
        content.setWantsLayer(true);
        if let Some(layer) = content.layer() {
            layer.setCornerRadius(CORNER_RADIUS);
            layer.setMasksToBounds(true);
        }
        let label = |x: f64, width: f64, right: bool| {
            let field = objc2_app_kit::NSTextField::initWithFrame(
                objc2_app_kit::NSTextField::alloc(mtm),
                NSRect::new(NSPoint::new(x, 7.0), NSSize::new(width, 15.0)),
            );
            field.setBezeled(false);
            field.setDrawsBackground(false);
            field.setEditable(false);
            field.setSelectable(false);
            field.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize(
                FOOTER_FONT_SIZE,
            )));
            field.setTextColor(Some(&objc2_app_kit::NSColor::secondaryLabelColor()));
            field.setAlignment(if right {
                objc2_app_kit::NSTextAlignment::Right
            } else {
                objc2_app_kit::NSTextAlignment::Left
            });
            field.setUsesSingleLineMode(true);
            field.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
            field
        };
        let half = (WIDTH - 36.0) / 2.0;
        let footer_context = label(18.0, half, false);
        let footer_keys = label(18.0 + half, half, true);

        // The band needs a top edge, or the keys read as text that fell off
        // the bottom of the list.
        let footer_rule = objc2_app_kit::NSBox::initWithFrame(
            objc2_app_kit::NSBox::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, FOOTER_HEIGHT), NSSize::new(WIDTH, 1.0)),
        );
        footer_rule.setBoxType(objc2_app_kit::NSBoxType::Custom);
        footer_rule.setBorderWidth(0.0);
        footer_rule.setTitlePosition(objc2_app_kit::NSTitlePosition::NoTitle);
        footer_rule.setFillColor(&objc2_app_kit::NSColor::separatorColor());

        content.addSubview(&footer_rule);
        content.addSubview(&footer_context);
        content.addSubview(&footer_keys);

        // Borderless means no title bar to grab. Dragging the background
        // is the only way left to move the panel off whatever it is
        // covering, which an answer the owner is comparing against the text
        // underneath makes necessary.
        window.setMovableByWindowBackground(true);

        // The window changes height with its content, and a content view
        // left at its original size hangs past the bottom edge — where the
        // material's rounded corners are, so they get clipped off and the
        // panel renders as a hard-edged box.
        content.setAutoresizingMask(
            objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable
                | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable,
        );

        window.setContentView(Some(&content));

        Self {
            window,
            content,
            footer_context,
            footer_keys,
            footer_rule,
        }
    }

    /// Puts the footer above the query field and result list, which are
    /// added after it and would otherwise cover it once the panel is short
    /// enough for the list to reach the bottom.
    pub fn raise_footer(&self) {
        for view in [
            &*self.footer_rule as &objc2_app_kit::NSView,
            &*self.footer_context,
            &*self.footer_keys,
        ] {
            view.removeFromSuperview();
            self.content.addSubview(view);
        }
    }

    /// The y where the result list's bottom edge belongs: above the footer
    /// band, with the standard gap.
    #[must_use]
    pub const fn rows_bottom() -> f64 {
        FOOTER_HEIGHT + GAP
    }

    /// Names what the panel is listing and which keys act on it.
    ///
    /// Each action is a key and the word for what it does. The key is drawn
    /// in `labelColor` Semibold and the word in `secondaryLabelColor`
    /// Regular, so the eye can separate the two — without that they read as
    /// one grey phrase and the key stops being findable.
    pub fn set_footer(&self, context: &str, actions: &[(&str, &str)]) {
        use objc2_foundation::{NSMutableAttributedString, NSRange, NSString};

        self.footer_context
            .setStringValue(&NSString::from_str(context));

        // Built as one plain string with the key ranges noted, then styled —
        // the same shape `highlighted` uses for match positions, and the
        // only one of the two AppKit offers that takes UTF-16 ranges.
        let mut plain = String::new();
        let mut keys: Vec<(usize, usize)> = Vec::with_capacity(actions.len());
        for (key, word) in actions {
            if !plain.is_empty() {
                plain.push_str("   ");
            }
            keys.push((plain.encode_utf16().count(), key.encode_utf16().count()));
            plain.push_str(key);
            plain.push(' ');
            plain.push_str(word);
        }

        let line = NSMutableAttributedString::from_nsstring(&NSString::from_str(&plain));
        let whole = NSRange {
            location: 0,
            length: plain.encode_utf16().count(),
        };
        // An attributed string carries its own paragraph style, so the
        // field's own alignment never reaches it — the same trap that made
        // setTextColor silently do nothing on the result titles. The keys
        // sat mid-footer with a third of the bar empty to their right.
        let paragraph = objc2_app_kit::NSMutableParagraphStyle::new();
        paragraph.setAlignment(objc2_app_kit::NSTextAlignment::Right);

        // SAFETY: every range below is counted in UTF-16 units from the same
        // string the attributed string was built from.
        unsafe {
            line.addAttribute_value_range(
                objc2_app_kit::NSForegroundColorAttributeName,
                &objc2_app_kit::NSColor::secondaryLabelColor(),
                whole,
            );
            line.addAttribute_value_range(
                objc2_app_kit::NSParagraphStyleAttributeName,
                &paragraph,
                whole,
            );
            // Bold rather than the semibold the concept names: objc2
            // exports neither the weight constants nor the weighted
            // constructor, and at 12 pt the two are hard to tell apart.
            let key_font = objc2_app_kit::NSFont::boldSystemFontOfSize(FOOTER_FONT_SIZE);
            for (location, length) in keys {
                let range = NSRange { location, length };
                line.addAttribute_value_range(objc2_app_kit::NSFontAttributeName, &key_font, range);
                line.addAttribute_value_range(
                    objc2_app_kit::NSForegroundColorAttributeName,
                    &objc2_app_kit::NSColor::labelColor(),
                    range,
                );
            }
        }
        self.footer_keys.setAttributedStringValue(&line);
    }

    /// Says whether an answer is on screen, which is what makes Cmd-C and
    /// Cmd-V belong to the panel rather than to the query field.
    pub fn set_answering(&self, answering: bool) {
        self.window.ivars().answering.set(answering);
    }

    /// The content view, for the query field and result list to attach to.
    #[must_use]
    pub fn content_view(&self) -> &NSVisualEffectView {
        &self.content
    }

    /// Shows the panel centred horizontally and biased toward the top of the
    /// screen holding the pointer.
    ///
    /// `orderFrontRegardless` rather than `makeKeyAndOrderFront` because the
    /// latter activates the application, which would take focus away from the
    /// window the owner was typing in.
    pub fn show(&self, mtm: MainThreadMarker) {
        self.position(mtm);
        self.window.orderFrontRegardless();
        self.window.makeKeyWindow();
    }

    pub fn hide(&self) {
        self.window.orderOut(None);
    }

    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.window.isVisible()
    }

    /// Whether the panel currently holds key status, meaning keystrokes reach
    /// it. False after a show means the style mask is not sufficient and a
    /// `canBecomeKeyWindow` override is required.
    #[must_use]
    pub fn is_key(&self) -> bool {
        self.window.isKeyWindow()
    }

    #[must_use]
    pub fn window(&self) -> &NSPanel {
        &self.window
    }

    /// Places the panel on the screen the pointer is on, not the one holding
    /// the frontmost window. The owner looks where the pointer is.
    fn position(&self, mtm: MainThreadMarker) {
        let Some(top) = Self::top_edge(mtm) else {
            return;
        };
        let frame = self.window.frame();
        self.window
            .setFrameOrigin(NSPoint::new(top.0, top.1 - frame.size.height));
    }

    /// Where the panel's left and top edges belong on the current screen.
    ///
    /// The top is what stays put. Growing a window downward from a fixed top
    /// keeps the query field under the caret the owner is already looking
    /// at; growing it from a fixed bottom would walk the field up the screen
    /// as results arrive.
    fn top_edge(mtm: MainThreadMarker) -> Option<(f64, f64)> {
        let screen = NSScreen::mainScreen(mtm)?;
        let visible = screen.visibleFrame();
        Some((
            visible.origin.x + (visible.size.width - WIDTH) / 2.0,
            visible.origin.y + visible.size.height - (visible.size.height * VERTICAL_BIAS),
        ))
    }

    /// Resizes to fit `content` points of rows, keeping the top edge where
    /// it is.
    ///
    /// Clamped to the eight rows the list can draw, so a long result set
    /// cannot push the panel off the bottom of the screen.
    pub fn set_content_height(&self, mtm: MainThreadMarker, content: f64) {
        let height = (BASE_HEIGHT + content.max(0.0)).min(HEIGHT);
        let frame = self.window.frame();
        if (frame.size.height - height).abs() < 0.5 {
            return;
        }
        let Some((x, top)) = Self::top_edge(mtm) else {
            return;
        };
        self.window.setFrame_display_animate(
            NSRect::new(NSPoint::new(x, top - height), NSSize::new(WIDTH, height)),
            true,
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::chord;
    use crate::search::Command;

    #[test]
    fn pinning_and_the_action_menu_answer_whether_or_not_there_is_an_answer() {
        // These two do not depend on what is on screen: there is always a
        // row under the selection to pin, and the menu itself decides
        // whether the selected result has anything to offer.
        for answering in [false, true] {
            assert_eq!(chord(Some("\r"), answering), Some(Command::ToggleFavorite));
            assert_eq!(chord(Some("k"), answering), Some(Command::OpenActions));
        }
    }

    #[test]
    fn copy_and_paste_belong_to_the_query_until_there_is_an_answer() {
        // Claiming these unconditionally would take Cmd-C and Cmd-V away
        // from the field editor, so the owner could not copy or paste the
        // thing they were typing.
        assert_eq!(chord(Some("c"), false), None);
        assert_eq!(chord(Some("v"), false), None);
        assert_eq!(chord(Some("c"), true), Some(Command::CopyAnswer));
        assert_eq!(chord(Some("v"), true), Some(Command::ReplaceSelection));
    }

    #[test]
    fn an_unclaimed_chord_is_left_alone() {
        // Returning a command here is what tells AppKit the event was
        // handled, so claiming one Kestrel does nothing with would swallow
        // it from whatever would have acted on it.
        for characters in [Some("a"), Some("q"), Some("K"), Some(""), None] {
            assert_eq!(chord(characters, true), None, "{characters:?}");
        }
    }
}
