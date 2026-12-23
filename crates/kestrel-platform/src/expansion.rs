//! Keyword expansion: typing a short keyword and having it become a snippet.
//!
//! Research decision D-06 calls this the least reliable feature in the
//! product, and the spec narrowed it to match (FR-029): expansion is
//! guaranteed only where the system's standard text input is in use. Anywhere
//! else Kestrel **declines** rather than attempts, because a mis-typed line in
//! someone's editor is worse than no expansion at all.
//!
//! Needs Input Monitoring to watch keystrokes and Accessibility to replace
//! them. Denying either disables this feature alone (Principle V).

use crate::focus::{self, FieldKind};
use crate::insertion;
use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventMask, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType,
};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;

/// Longest keyword worth remembering. Keywords are short by design; a buffer
/// larger than this only delays recognising that no keyword is being typed.
const BUFFER_LIMIT: usize = 32;

/// Keys that move the caret, so whatever was typed before them no longer
/// describes what sits to its left.
const NAVIGATION_KEYS: &[i64] = &[
    123, 124, 125, 126, // arrows
    115, 119, 116, 121, // home, end, page up, page down
    36, 48, 53, // return, tab, escape
];
const BACKSPACE_KEY: i64 = 51;

thread_local! {
    static BUFFER: RefCell<String> = const { RefCell::new(String::new()) };
    static KEYWORDS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static PENDING: RefCell<Option<String>> = const { RefCell::new(None) };
    static OBSERVED: Cell<u64> = const { Cell::new(0) };
    static DECODED: Cell<u64> = const { Cell::new(0) };
}

/// How many key events the tap has delivered.
///
/// Creating a tap succeeds even when Input Monitoring is refused; macOS then
/// simply never delivers anything. A count is the only way to tell a working
/// tap from a silent one.
#[must_use]
pub fn observed_count() -> u64 {
    OBSERVED.with(Cell::get)
}

/// How many of those events yielded a character.
///
/// Events arriving while nothing decodes is the signature of a tap placed
/// too early in the pipeline, and it is invisible from the count alone.
#[must_use]
pub fn decoded_count() -> u64 {
    DECODED.with(Cell::get)
}

/// Replaces the keywords the tap watches for.
///
/// Called whenever snippets reload, so a keyword added in one window is live
/// in the next keystroke without restarting the tap.
pub fn set_keywords(keywords: Vec<String>) {
    KEYWORDS.with(|slot| *slot.borrow_mut() = keywords);
}

/// What a keystroke means for expansion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Observed {
    /// Keep watching; nothing matched yet.
    Typing,
    /// The buffer ends with this keyword and expansion should run.
    Keyword(String),
    /// Buffer cleared because the caret almost certainly moved.
    Reset,
}

/// Feeds one typed character to the rolling buffer.
///
/// `keywords` is every keyword currently defined. Matching on the buffer's
/// suffix rather than its whole contents is what lets a keyword be recognised
/// mid-word, which is how the owner actually types.
#[must_use]
pub fn observe_char(c: char, keywords: &[String]) -> Observed {
    // Anything that is not part of a word means the previous word ended, so
    // nothing before it can still be a keyword in progress.
    if c.is_whitespace() {
        reset();
        return Observed::Reset;
    }

    BUFFER.with(|buffer| {
        let mut buffer = buffer.borrow_mut();
        buffer.push(c);
        while buffer.chars().count() > BUFFER_LIMIT {
            let first = buffer.chars().next().map_or(0, char::len_utf8);
            buffer.drain(..first);
        }

        // Longest match wins, so "addr2" is not shadowed by "addr".
        let hit = keywords
            .iter()
            .filter(|k| buffer.ends_with(k.as_str()))
            .max_by_key(|k| k.chars().count());

        match hit {
            Some(keyword) => {
                let keyword = keyword.clone();
                buffer.clear();
                Observed::Keyword(keyword)
            }
            None => Observed::Typing,
        }
    })
}

/// Clears the buffer. Called on a click, an arrow key, a focus change, or any
/// modifier chord, each of which can move the caret somewhere the buffer no
/// longer describes.
pub fn reset() {
    BUFFER.with(|buffer| buffer.borrow_mut().clear());
}

/// Drops the last character, mirroring what a backspace did to the field.
fn pop() {
    BUFFER.with(|buffer| {
        buffer.borrow_mut().pop();
    });
}

/// The keyword the tap saw complete, if any, clearing it as it is taken.
#[must_use]
pub fn take_pending() -> Option<String> {
    PENDING.with(|slot| slot.borrow_mut().take())
}

/// Watches keystrokes and records a completed keyword for the run loop.
///
/// Deliberately does almost nothing: macOS disables a tap whose callback is
/// slow, and the checks that decide whether expansion may run involve
/// Accessibility round-trips measured in milliseconds. Those happen in
/// [`drain`] instead, on the run loop, and only when a keyword actually
/// completed.
unsafe extern "C-unwind" fn on_event(
    _proxy: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    _user_info: *mut c_void,
) -> *mut CGEvent {
    // SAFETY: the tap hands us a live event for the duration of this call.
    let event_ref = unsafe { event.as_ref() };

    match kind {
        CGEventType::LeftMouseDown | CGEventType::RightMouseDown => reset(),
        CGEventType::KeyDown => {
            OBSERVED.with(|count| count.set(count.get().saturating_add(1)));
            if is_command_chord(event_ref) {
                reset();
            } else {
                let code = CGEvent::integer_value_field(
                    Some(event_ref),
                    CGEventField::KeyboardEventKeycode,
                );
                if code == BACKSPACE_KEY {
                    pop();
                } else if NAVIGATION_KEYS.contains(&code) {
                    reset();
                } else if let Some(c) = char_from_event(event_ref) {
                    DECODED.with(|count| count.set(count.get().saturating_add(1)));
                    let keywords = KEYWORDS.with(|slot| slot.borrow().clone());
                    if let Observed::Keyword(keyword) = observe_char(c, &keywords) {
                        PENDING.with(|slot| *slot.borrow_mut() = Some(keyword));
                    }
                }
            }
        }
        _ => {}
    }

    event.as_ptr()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The focused field is not one FR-029 covers.
    FieldNotGuaranteed,
    /// The frontmost application is on the exclusion list.
    ApplicationExcluded(String),
    /// A password field or similar is active.
    SecureInput,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FieldNotGuaranteed => {
                write!(f, "the focused field does not use system text input")
            }
            Self::ApplicationExcluded(id) => write!(f, "{id} is on the exclusion list"),
            Self::SecureInput => write!(f, "secure input is active"),
        }
    }
}

/// Whether expansion may run right now.
///
/// # Errors
/// Returns why it may not, so the caller can log something the owner can act
/// on rather than silently doing nothing.
pub fn may_expand(frontmost_bundle_id: Option<&str>, excluded: &[String]) -> Result<(), Refusal> {
    if insertion::secure_input_active() {
        return Err(Refusal::SecureInput);
    }
    if let Some(id) = frontmost_bundle_id
        && excluded.iter().any(|e| e == id)
    {
        return Err(Refusal::ApplicationExcluded(id.to_owned()));
    }
    if focus::focused_field() != FieldKind::Standard {
        return Err(Refusal::FieldNotGuaranteed);
    }
    Ok(())
}

/// Replaces a just-typed keyword with `replacement`.
///
/// # Errors
/// Propagates whatever insertion reports; a failure leaves the keyword in
/// place rather than a half-replaced word.
pub fn replace_keyword(
    keyword: &str,
    replacement: &str,
    caret_from_end: usize,
) -> Result<(), insertion::InsertError> {
    insertion::delete_backwards(keyword.chars().count())?;
    insertion::insert(replacement, caret_from_end)
}

/// A live listen-only event tap.
///
/// Held so dropping it stops the tap. macOS disables a tap that is slow or
/// times out, so [`Tap::reenable_if_disabled`] must be called from the run
/// loop; without it expansion stops working with no error anywhere.
pub struct Tap {
    port: CFRetained<CFMachPort>,
}

impl Tap {
    /// Starts watching key presses.
    ///
    /// Listen-only, so it observes without the power to drop or alter events.
    /// That needs Input Monitoring rather than Accessibility, and it means a
    /// hung callback cannot wedge the owner's keyboard.
    #[must_use]
    pub fn start() -> Option<Self> {
        let mask: CGEventMask = (1 << u64::from(CGEventType::KeyDown.0))
            | (1 << u64::from(CGEventType::LeftMouseDown.0))
            | (1 << u64::from(CGEventType::RightMouseDown.0));

        // SAFETY: the callback has the signature the tap requires, and the
        // null user-info pointer is what a callback reading only thread-local
        // state needs.
        let port = unsafe {
            CGEvent::tap_create(
                // Session, not HID. At the HID tap an event is still raw
                // hardware: the window server has not applied the keyboard
                // layout, so CGEventKeyboardGetUnicodeString has nothing to
                // return and every keystroke decodes to None. Measured on a
                // real machine: the tap fired, the buffer never filled, and
                // no keyword could ever match.
                CGEventTapLocation::SessionEventTap,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::ListenOnly,
                mask,
                Some(on_event),
                std::ptr::null_mut(),
            )
        }?;

        let source = CFMachPort::new_run_loop_source(None, Some(&port), 0)?;
        let run_loop = CFRunLoop::current()?;
        // SAFETY: both the run loop and the source are live for this call.
        unsafe {
            CFRunLoop::add_source(&run_loop, Some(&source), kCFRunLoopCommonModes);
        }
        CGEvent::tap_enable(&port, true);

        Some(Self { port })
    }

    /// Re-enables the tap if macOS switched it off.
    ///
    /// The system disables a tap whose callback was too slow. Nothing is
    /// reported when it happens, so the only way to notice is to ask.
    /// Whether macOS is currently delivering events to this tap.
    ///
    /// A denied Input Monitoring grant does not make `tap_create` fail: it
    /// hands back a port and leaves it switched off. Asking this is the
    /// difference between a tap that exists and one that works.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        CGEvent::tap_is_enabled(&self.port)
    }

    pub fn reenable_if_disabled(&self) {
        if !CGEvent::tap_is_enabled(&self.port) {
            CGEvent::tap_enable(&self.port, true);
        }
    }
}

/// What one run-loop turn did about expansion.
#[derive(Debug)]
pub enum Outcome {
    /// A keyword completed and its snippet replaced it.
    Expanded(String),
    /// A keyword completed but expansion was declined, with the reason. The
    /// owner is told rather than left wondering why nothing happened (FR-030).
    Declined { keyword: String, why: Refusal },
    /// A keyword completed but typing the replacement failed.
    Failed {
        keyword: String,
        error: insertion::InsertError,
    },
}

/// Does one turn of expansion work on the run loop.
///
/// Everything expensive lives here rather than in the tap callback: the
/// Accessibility query, the exclusion check and the synthetic typing. It also
/// re-arms the tap, because macOS switches off a tap it considers slow and
/// says nothing when it does.
///
/// `frontmost` and `resolve` are closures because this runs on every turn of
/// the run loop and almost always finds nothing: asking the system which
/// application is in front, and reading snippet bodies, are worth doing only
/// once a keyword has actually completed.
pub fn drain(
    tap: &Tap,
    enabled: bool,
    frontmost: impl FnOnce() -> Option<String>,
    excluded: &[String],
    resolve: impl FnOnce(&str) -> Option<(String, usize)>,
) -> Option<Outcome> {
    tap.reenable_if_disabled();

    let keyword = take_pending()?;
    if !enabled {
        return None;
    }

    if let Err(why) = may_expand(frontmost().as_deref(), excluded) {
        return Some(Outcome::Declined { keyword, why });
    }

    let (replacement, caret_from_end) = resolve(&keyword)?;
    match replace_keyword(&keyword, &replacement, caret_from_end) {
        Ok(()) => Some(Outcome::Expanded(keyword)),
        Err(error) => Some(Outcome::Failed { keyword, error }),
    }
}

/// Reads the character a key event produced, honouring the keyboard layout.
///
/// Derived from the event's unicode payload rather than mapped from a key
/// code, so a Vietnamese or Dvorak layout yields what the owner actually
/// typed. Composition in progress produces nothing, which is correct: only
/// committed text should reach the buffer.
#[must_use]
pub fn char_from_event(event: &CGEvent) -> Option<char> {
    let mut buffer = [0u16; 4];
    let mut length = 0;

    // SAFETY: the buffer and length pointers are live and sized as declared.
    unsafe {
        CGEvent::keyboard_get_unicode_string(
            Some(event),
            buffer.len() as _,
            &raw mut length,
            buffer.as_mut_ptr(),
        );
    }

    let length = usize::try_from(length).ok()?;
    String::from_utf16(buffer.get(..length)?)
        .ok()?
        .chars()
        .next()
}

/// True when the event carries a modifier that moves the caret or issues a
/// command, both of which invalidate the buffer.
#[must_use]
pub fn is_command_chord(event: &CGEvent) -> bool {
    let flags = CGEvent::flags(Some(event));
    flags.contains(objc2_core_graphics::CGEventFlags::MaskCommand)
        || flags.contains(objc2_core_graphics::CGEventFlags::MaskControl)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a key event carrying `text`, without ever posting it.
    ///
    /// `char_from_event` is how a keystroke becomes a character, and it is
    /// the only place non-ASCII input can be lost. Exercising it needs a real
    /// `CGEvent` rather than a stub, but creating one and reading it back
    /// types nothing anywhere: posting is what would.
    fn event_carrying(text: &str) -> objc2_core_foundation::CFRetained<CGEvent> {
        let event = CGEvent::new_keyboard_event(None, 0, true).expect("a keyboard event");
        let utf16: Vec<u16> = text.encode_utf16().collect();

        // SAFETY: the slice is live for the call and its length is given in
        // UTF-16 units, which is what this expects.
        unsafe {
            CGEvent::keyboard_set_unicode_string(Some(&event), utf16.len() as _, utf16.as_ptr());
        }
        event
    }

    #[test]
    fn an_ascii_keystroke_comes_back_as_itself() {
        assert_eq!(char_from_event(&event_carrying("a")), Some('a'));
    }

    #[test]
    fn a_vietnamese_keystroke_survives_the_round_trip() {
        // The owner types Telex. A character lost here is a keyword that
        // never completes, with nothing to show why.
        for text in ["ế", "ồ", "ư", "đ"] {
            assert_eq!(
                char_from_event(&event_carrying(text)),
                text.chars().next(),
                "{text} did not survive"
            );
        }
    }

    #[test]
    fn only_the_first_character_is_taken_from_a_longer_payload() {
        // An input method can commit several characters at once. The buffer
        // takes one per event by design; this pins which one.
        assert_eq!(char_from_event(&event_carrying("xin")), Some('x'));
    }

    #[test]
    fn an_empty_payload_yields_nothing_rather_than_a_placeholder() {
        assert_eq!(char_from_event(&event_carrying("")), None);
    }

    fn keywords() -> Vec<String> {
        vec!["@@".to_owned(), "ddr".to_owned(), "addr".to_owned()]
    }

    #[test]
    fn recognises_a_keyword_as_it_completes() {
        reset();
        assert_eq!(observe_char('@', &keywords()), Observed::Typing);
        assert_eq!(
            observe_char('@', &keywords()),
            Observed::Keyword("@@".to_owned())
        );
    }

    #[test]
    fn longest_keyword_wins() {
        // "ddr" is a suffix of "addr", so typing "addr" completes both on the
        // same keystroke. The longer one is the one the owner meant.
        reset();
        let mut last = Observed::Typing;
        for c in "addr".chars() {
            last = observe_char(c, &keywords());
        }
        assert_eq!(last, Observed::Keyword("addr".to_owned()));
    }

    #[test]
    fn a_prefix_keyword_fires_first_which_is_why_the_store_rejects_them() {
        // Documents the hazard the store prevents: were "addr2" ever stored
        // alongside "addr", typing it would expand "addr" and strand the "2".
        reset();
        let keywords = vec!["addr".to_owned(), "addr2".to_owned()];
        let mut seen = Vec::new();
        for c in "addr2".chars() {
            seen.push(observe_char(c, &keywords));
        }
        assert!(
            seen.contains(&Observed::Keyword("addr".to_owned())),
            "the shorter keyword fires before the longer one can complete"
        );
        assert_eq!(seen.last(), Some(&Observed::Typing), "the '2' is stranded");
    }

    #[test]
    fn whitespace_resets_the_buffer() {
        reset();
        let _ = observe_char('@', &keywords());
        assert_eq!(observe_char(' ', &keywords()), Observed::Reset);
        // The first '@' is gone, so a single '@' cannot complete "@@".
        assert_eq!(observe_char('@', &keywords()), Observed::Typing);
    }

    #[test]
    fn buffer_stays_bounded() {
        reset();
        for _ in 0..(BUFFER_LIMIT * 3) {
            let _ = observe_char('x', &keywords());
        }
        BUFFER.with(|b| {
            assert!(
                b.borrow().chars().count() <= BUFFER_LIMIT,
                "buffer grew without bound"
            );
        });
    }

    #[test]
    fn no_keywords_means_no_match() {
        reset();
        assert_eq!(observe_char('@', &[]), Observed::Typing);
        assert_eq!(observe_char('@', &[]), Observed::Typing);
    }
}
