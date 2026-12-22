//! Current date and time, formatted the way the owner's system formats them.
//!
//! FR-067 fixes the interface language to English but leaves dates, times and
//! numbers following the active system locale. A hand-rolled `YYYY-MM-DD`
//! would be neither: it would ignore the locale while adding a format the
//! owner never chose.
//!
//! `kestrel-core` resolves snippet placeholders but cannot read a clock, so
//! these strings are passed in from here.

use objc2_foundation::{NSDate, NSDateFormatter, NSDateFormatterStyle};

#[must_use]
pub fn today() -> String {
    format(
        NSDateFormatterStyle::MediumStyle,
        NSDateFormatterStyle::NoStyle,
    )
}

#[must_use]
pub fn now() -> String {
    format(
        NSDateFormatterStyle::NoStyle,
        NSDateFormatterStyle::ShortStyle,
    )
}

fn format(date_style: NSDateFormatterStyle, time_style: NSDateFormatterStyle) -> String {
    let formatter = NSDateFormatter::new();
    formatter.setDateStyle(date_style);
    formatter.setTimeStyle(time_style);
    formatter.stringFromDate(&NSDate::date()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn produces_non_empty_strings() {
        assert!(
            !today().is_empty(),
            "a date style of Medium always renders something"
        );
        assert!(
            !now().is_empty(),
            "a time style of Short always renders something"
        );
    }

    #[test]
    fn date_and_time_are_different_shapes() {
        // A formatter configured for one and not the other must not return the
        // same string, which would mean a style was ignored.
        assert_ne!(today(), now());
    }
}
