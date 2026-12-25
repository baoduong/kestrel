//! The query field and result list, and the keyboard contract between them.
//!
//! The field is a real `NSTextField` rather than a raw `keyDown` handler.
//! A raw handler is simpler and gives total key control, but it breaks
//! input-method composition: with Vietnamese Telex, typing `aw` produces `ă`,
//! so the characters the handler sees are not the characters on screen. The
//! spec's edge case requires results to update on committed text only, and
//! only a real field gives that for free.
//!
//! Navigation keys never reach the field's own editor. `doCommandBySelector`
//! intercepts them first, which is how Up, Down, Return and Escape drive the
//! list while every printable key still goes through the input method.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, Sel};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSColor, NSControlTextEditingDelegate, NSFont, NSTextField, NSTextFieldDelegate, NSTextView,
    NSView,
};
use objc2_foundation::{MainThreadMarker, NSNotification, NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;

/// What the keyboard asked for, after navigation keys are separated from text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    MoveUp,
    MoveDown,
    Activate,
    Dismiss,
    /// Cmd-C on an answer an extension produced.
    CopyAnswer,
    /// Cmd-V on the same: put it where the selection was.
    ReplaceSelection,
    /// Cmd-Return: pin the selected item, or unpin it.
    ToggleFavorite,
    OpenActions,
}

#[derive(Default)]
pub struct Shared {
    pub query: RefCell<String>,
    pub pending: RefCell<Vec<Command>>,
    pub dirty: RefCell<bool>,
    /// Set when the panel lost key status while on screen: the owner
    /// clicked somewhere else.
    ///
    /// Not a `Command`. It used to be pushed as `Dismiss`, the key Escape
    /// sends, and Escape on a typed query clears the query rather than
    /// closing — so clicking away wiped what the owner had typed and left
    /// the panel up, no longer key, where no later click could reach it.
    focus_lost: std::cell::Cell<bool>,
}

impl Shared {
    /// Records that the panel lost key status while it was visible.
    pub fn note_focus_lost(&self) {
        self.focus_lost.set(true);
    }

    /// Whether the panel lost key status since the last call, clearing it.
    #[must_use]
    pub fn take_focus_lost(&self) -> bool {
        self.focus_lost.replace(false)
    }
}

pub struct DelegateState {
    shared: std::rc::Rc<Shared>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KestrelFieldDelegate"]
    #[ivars = DelegateState]
    struct FieldDelegate;

    unsafe impl NSObjectProtocol for FieldDelegate {}

    unsafe impl NSTextFieldDelegate for FieldDelegate {
        #[unsafe(method(controlTextDidChange:))]
        fn text_did_change(&self, notification: &NSNotification) {
            let Some(object) = notification.object() else {
                return;
            };
            let Some(field) = object.downcast_ref::<NSTextField>() else {
                return;
            };
            let text = field.stringValue().to_string();

            let state = self.ivars();
            *state.shared.query.borrow_mut() = text;
            *state.shared.dirty.borrow_mut() = true;
        }
    }

    unsafe impl NSControlTextEditingDelegate for FieldDelegate {
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn do_command(&self, _control: &AnyObject, _editor: &NSTextView, selector: Sel) -> bool {
            let command = if selector == sel!(moveUp:) {
                Some(Command::MoveUp)
            } else if selector == sel!(moveDown:) {
                Some(Command::MoveDown)
            } else if selector == sel!(insertNewline:) {
                Some(Command::Activate)
            } else if selector == sel!(cancelOperation:) {
                Some(Command::Dismiss)
            } else {
                None
            };

            // Returning true tells AppKit the command was handled, which stops
            // the field editor from also acting on it — otherwise Up and Down
            // would move the caret while they move the selection.
            match command {
                Some(c) => {
                    self.ivars().shared.pending.borrow_mut().push(c);
                    true
                }
                None => false,
            }
        }
    }
);

/// The query is the one thing always on screen, so it is the largest text
/// in the panel.
pub const QUERY_FONT_SIZE: f64 = 28.0;

/// One line of the query font, measured rather than guessed.
#[must_use]
pub fn query_line() -> f64 {
    let font = NSFont::systemFontOfSize(QUERY_FONT_SIZE);
    (font.ascender() - font.descender()).ceil()
}

pub struct QueryField {
    field: Retained<NSTextField>,
    #[expect(
        dead_code,
        reason = "AppKit holds delegates weakly; this keeps ours alive"
    )]
    delegate: Retained<FieldDelegate>,
    shared: std::rc::Rc<Shared>,
}

impl QueryField {
    #[must_use]
    pub fn new(mtm: MainThreadMarker, width: f64) -> Self {
        // One line tall, like the result labels and for the same reason: a
        // field taller than its text draws that text against its own top
        // edge, which left the caret touching the panel's top border.
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, query_line()));
        let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), frame);

        {
            field.setBezeled(false);
            field.setDrawsBackground(false);
            field.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
            field.setFont(Some(&NSFont::systemFontOfSize(QUERY_FONT_SIZE)));
            field.setTextColor(Some(&NSColor::labelColor()));
            field.setPlaceholderString(Some(&NSString::from_str("Search")));
            // Sized to what the font actually needs rather than a guess, so
            // centring the field centres the glyphs.
            field.setFrameSize(NSSize::new(width, query_line()));
        }

        let shared = std::rc::Rc::new(Shared::default());
        let delegate = FieldDelegate::alloc(mtm).set_ivars(DelegateState {
            shared: shared.clone(),
        });
        let delegate: Retained<FieldDelegate> = unsafe { msg_send![super(delegate), init] };

        unsafe {
            let as_protocol: &objc2::runtime::AnyObject = &delegate;
            let _: () = msg_send![&*field, setDelegate: as_protocol];
        }

        Self {
            field,
            delegate,
            shared,
        }
    }

    /// Where this field sits inside a band of `band` points so its words
    /// look centred in it.
    ///
    /// Centring the line box is not the same as centring the text: the box
    /// reserves room under the baseline for descenders, and "Search" has
    /// none, so an evenly centred box left the word riding high with all
    /// the slack beneath it. Half the descender puts the ink in the middle.
    #[must_use]
    pub fn inset_in(&self, band: f64) -> f64 {
        let descender = NSFont::systemFontOfSize(QUERY_FONT_SIZE).descender();
        (band - self.field.frame().size.height) / 2.0 + descender / 2.0
    }

    #[must_use]
    pub fn view(&self) -> &NSView {
        &self.field
    }

    /// The committed query text. Composition in progress is not included,
    /// which is what keeps Telex and other input methods working.
    #[must_use]
    pub fn query(&self) -> String {
        self.shared.query.borrow().clone()
    }

    /// Whether the query changed since the last call, clearing the flag.
    #[must_use]
    pub fn take_dirty(&self) -> bool {
        let mut dirty = self.shared.dirty.borrow_mut();
        std::mem::replace(&mut dirty, false)
    }

    /// Navigation keys pressed since the last call, in order.
    #[must_use]
    pub fn take_commands(&self) -> Vec<Command> {
        std::mem::take(&mut *self.shared.pending.borrow_mut())
    }

    /// Whether the panel lost key status since the last call, clearing it.
    #[must_use]
    pub fn take_focus_lost(&self) -> bool {
        self.shared.take_focus_lost()
    }

    /// Names what the field searches, which is the only thing on screen
    /// that says which mode the panel is in.
    pub fn set_placeholder(&self, text: &str) {
        self.field
            .setPlaceholderString(Some(&NSString::from_str(text)));
    }

    /// The queue the panel also pushes into, so a key equivalent the field
    /// editor would otherwise swallow arrives in the same order as the
    /// navigation keys around it.
    #[must_use]
    pub fn shared(&self) -> std::rc::Rc<Shared> {
        std::rc::Rc::clone(&self.shared)
    }

    pub fn clear(&self) {
        self.field.setStringValue(&NSString::from_str(""));
        self.shared.query.borrow_mut().clear();
        *self.shared.dirty.borrow_mut() = true;
    }
}

#[cfg(test)]
mod tests {
    use super::Shared;

    #[test]
    fn losing_focus_is_not_a_keystroke() {
        // Clicking away used to arrive as Escape, and Escape on a typed
        // query clears it instead of closing. The owner lost their text and
        // was left with a panel that no longer took clicks.
        let shared = Shared::default();
        *shared.query.borrow_mut() = "saf".to_owned();

        shared.note_focus_lost();

        assert!(
            shared.pending.borrow().is_empty(),
            "a focus loss must not reach the queue Escape is read from"
        );
        assert_eq!(*shared.query.borrow(), "saf", "noting it keeps the query");
        assert!(shared.take_focus_lost());
        assert!(
            !shared.take_focus_lost(),
            "taken once, or the next summon would close as soon as it opens"
        );
    }
}
