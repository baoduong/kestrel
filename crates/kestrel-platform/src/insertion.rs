//! Typing text into whatever application had focus.
//!
//! Synthesises key events rather than using the Accessibility API to set a
//! value, because setting a value replaces a field's whole contents while the
//! owner expects an insertion at the caret.
//!
//! Requires the Accessibility permission. Research decision D-06 records why
//! this is the least reliable part of the product, and spec FR-029 narrows the
//! guarantee to fields using the system's standard text input for that reason.

use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
};

/// macOS truncates a unicode string longer than this on a single event.
const MAX_UNITS_PER_EVENT: usize = 20;

/// Above this, synthesising keystrokes is slow enough to be visible, so the
/// pasteboard route is used instead.
const PASTE_THRESHOLD: usize = 240;

/// Breathing room between posted events.
///
/// Without it a multi-chunk insertion loses whole events: the owner inserted
/// a snippet whose body carried a long `{clipboard}` value and got back text
/// with exactly twenty UTF-16 units — one `MAX_UNITS_PER_EVENT` piece —
/// missing from the middle. Nothing reports the loss, because posting an
/// event cannot fail; it simply never arrives.
const EVENT_PACING: std::time::Duration = std::time::Duration::from_millis(2);

/// Virtual key codes. Named because the bare numbers are unreadable and wrong
/// numbers fail silently rather than loudly.
const KEY_V: u16 = 9;
const KEY_LEFT_ARROW: u16 = 123;
const KEY_DELETE: u16 = 51;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsertError {
    /// A password field or a terminal in secure mode. Synthetic events are
    /// discarded silently here, so the only honest thing is to refuse up
    /// front rather than appear to succeed.
    SecureInputActive,
    /// Accessibility is not granted, or the event source could not be made.
    EventSourceUnavailable,
}

impl std::fmt::Display for InsertError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SecureInputActive => {
                write!(f, "the focused field blocks synthetic input")
            }
            Self::EventSourceUnavailable => {
                write!(
                    f,
                    "could not create an event source; Accessibility may not be granted"
                )
            }
        }
    }
}

impl std::error::Error for InsertError {}

unsafe extern "C" {
    /// Carbon. True while a password field or similar owns the keyboard, in
    /// which case every synthetic event is dropped without error.
    fn IsSecureEventInputEnabled() -> bool;
}

#[must_use]
pub fn secure_input_active() -> bool {
    // SAFETY: a parameterless Carbon predicate with no preconditions. It reads
    // global input state and returns a plain boolean.
    unsafe { IsSecureEventInputEnabled() }
}

/// Types `text`, then moves the caret left by `caret_from_end` UTF-16 units.
///
/// `caret_from_end` comes from a resolved `{cursor}` placeholder. It is
/// counted in UTF-16 units because that is what the key events move over;
/// counting bytes or characters lands mid-character on accented text.
///
/// # Errors
/// Returns `SecureInputActive` when the focused field refuses synthetic input,
/// and `EventSourceUnavailable` when no event source can be created.
pub fn insert(text: &str, caret_from_end: usize) -> Result<(), InsertError> {
    if secure_input_active() {
        return Err(InsertError::SecureInputActive);
    }
    if text.is_empty() {
        return Ok(());
    }

    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .ok_or(InsertError::EventSourceUnavailable)?;

    if text.encode_utf16().count() > PASTE_THRESHOLD {
        paste(&source, text)?;
    } else {
        type_text(&source, text)?;
    }

    for _ in 0..caret_from_end {
        tap_key(&source, KEY_LEFT_ARROW, CGEventFlags::empty())?;
    }
    Ok(())
}

/// Removes `count` characters to the left of the caret.
///
/// Used by keyword expansion to take back the keyword the owner just typed.
///
/// # Errors
/// Same as [`insert`].
pub fn delete_backwards(count: usize) -> Result<(), InsertError> {
    if secure_input_active() {
        return Err(InsertError::SecureInputActive);
    }
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .ok_or(InsertError::EventSourceUnavailable)?;

    for _ in 0..count {
        tap_key(&source, KEY_DELETE, CGEventFlags::empty())?;
    }
    Ok(())
}

/// Splits UTF-16 units into event-sized pieces without ever cutting a
/// surrogate pair.
///
/// A character outside the BMP — an emoji, say — is two UTF-16 units. A
/// fixed-width split lands between them often enough, and each half is then
/// an unpaired surrogate: the receiving application is handed two replacement
/// characters instead of the one the owner typed.
fn chunk_units(units: &[u16], limit: usize) -> Vec<&[u16]> {
    let mut pieces = Vec::new();
    let mut start = 0;

    while start < units.len() {
        let mut end = (start + limit).min(units.len());
        // A high surrogate at the end has its partner in the next piece.
        if end < units.len() && (0xD800..=0xDBFF).contains(&units[end - 1]) {
            end -= 1;
        }
        pieces.push(&units[start..end]);
        start = end;
    }
    pieces
}

fn type_text(source: &CGEventSource, text: &str) -> Result<(), InsertError> {
    let units: Vec<u16> = text.encode_utf16().collect();

    let pieces = chunk_units(&units, MAX_UNITS_PER_EVENT);
    let last = pieces.len().saturating_sub(1);

    for (index, chunk) in pieces.iter().enumerate() {
        // Both the press and the release carry the text. Sending it only on
        // the press leaves some applications with nothing.
        for down in [true, false] {
            send_chunk(source, chunk, down)?;
        }
        // The receiving application pulls events off its own run loop. A
        // burst posted faster than it drains loses pieces outright, so the
        // gap is the price of the text arriving whole.
        if index != last {
            std::thread::sleep(EVENT_PACING);
        }
    }
    Ok(())
}

fn send_chunk(source: &CGEventSource, chunk: &[u16], down: bool) -> Result<(), InsertError> {
    let event = CGEvent::new_keyboard_event(Some(source), 0, down)
        .ok_or(InsertError::EventSourceUnavailable)?;

    let length = u64::try_from(chunk.len()).map_err(|_| InsertError::EventSourceUnavailable)?;

    // SAFETY: `chunk` is a live UTF-16 slice and `length` is its true length,
    // which is the contract this function expects.
    unsafe {
        CGEvent::keyboard_set_unicode_string(Some(&event), length, chunk.as_ptr());
    }
    CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
    Ok(())
}

/// Routes long text through the pasteboard, restoring what was there.
///
/// The temporary item is marked transient so other clipboard managers the
/// owner runs do not record it. Kestrel keeps no history of its own, but
/// borrowing someone's pasteboard without marking the loan pollutes whatever
/// tool does.
fn paste(source: &CGEventSource, text: &str) -> Result<(), InsertError> {
    let saved = crate::clipboard::read_text();
    crate::clipboard::write_transient(text);

    tap_key(source, KEY_V, CGEventFlags::MaskCommand)?;

    // The receiving application reads the pasteboard asynchronously, so
    // restoring immediately would hand it the old contents instead.
    std::thread::sleep(std::time::Duration::from_millis(220));
    if let Some(saved) = saved {
        crate::clipboard::write_text(&saved);
    }
    Ok(())
}

fn tap_key(source: &CGEventSource, key: u16, flags: CGEventFlags) -> Result<(), InsertError> {
    let down = CGEvent::new_keyboard_event(Some(source), key, true)
        .ok_or(InsertError::EventSourceUnavailable)?;
    CGEvent::set_flags(Some(&down), flags);
    CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&down));

    let up = CGEvent::new_keyboard_event(Some(source), key, false)
        .ok_or(InsertError::EventSourceUnavailable)?;
    CGEvent::set_flags(Some(&up), flags);
    CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&up));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rebuilds the text from the pieces as the receiving application sees
    /// it: each piece is decoded on its own, because each arrives as its own
    /// event.
    fn as_received(units: &[u16], limit: usize) -> String {
        chunk_units(units, limit)
            .iter()
            .map(|piece| String::from_utf16_lossy(piece))
            .collect()
    }

    #[test]
    fn an_emoji_straddling_a_chunk_boundary_is_not_cut_in_half() {
        // Nineteen ASCII units put the emoji's two UTF-16 units across a
        // twenty-unit boundary. A fixed-width split hands the application
        // two unpaired surrogates and it shows two replacement characters.
        let text = format!("{}🙂tail", "x".repeat(19));
        let units: Vec<u16> = text.encode_utf16().collect();
        assert_eq!(as_received(&units, 20), text);
    }

    #[test]
    fn no_piece_ever_ends_on_a_lone_high_surrogate() {
        // Walked across every boundary offset rather than one lucky case.
        for prefix in 0..40 {
            let text = format!("{}🙂{}", "x".repeat(prefix), "y".repeat(5));
            let units: Vec<u16> = text.encode_utf16().collect();
            for piece in chunk_units(&units, 20) {
                let last = *piece.last().expect("pieces are never empty");
                assert!(
                    !(0xD800..=0xDBFF).contains(&last),
                    "a piece ended on a high surrogate at prefix {prefix}"
                );
            }
            assert_eq!(as_received(&units, 20), text, "prefix {prefix}");
        }
    }

    #[test]
    fn vietnamese_text_is_unaffected_because_it_stays_inside_the_bmp() {
        let text = "Xin chào, đây là một đoạn văn bản tiếng Việt khá dài để cắt".to_owned();
        let units: Vec<u16> = text.encode_utf16().collect();
        assert_eq!(as_received(&units, 20), text);
    }

    #[test]
    fn the_pieces_still_cover_everything_exactly_once() {
        let units: Vec<u16> = "abcdefghij".repeat(7).encode_utf16().collect();
        let rejoined: Vec<u16> = chunk_units(&units, 20).concat();
        assert_eq!(rejoined, units);
    }

    #[test]
    fn empty_text_is_a_no_op() {
        // Must not need Accessibility: nothing is posted, so nothing can fail
        // beyond the secure-input check.
        if secure_input_active() {
            return;
        }
        assert_eq!(insert("", 0), Ok(()));
    }

    #[test]
    fn secure_input_is_reported_not_ignored() {
        // The value depends on what has focus, so assert the shape of the
        // contract rather than a fixed answer: when secure input is on,
        // insert must refuse instead of silently doing nothing.
        if secure_input_active() {
            assert_eq!(insert("x", 0), Err(InsertError::SecureInputActive));
        }
    }
}
