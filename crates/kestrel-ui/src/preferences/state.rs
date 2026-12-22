//! The FR-053 preference model: what each key means, how it validates, and
//! how it round-trips through `kestrel-store`'s existing JSON preferences
//! table. No AppKit here, so every rule is testable without a window server.
//!
//! Persistence always goes through [`kestrel_store::Store::preference`] and
//! [`kestrel_store::Store::set_preference`] — the same generic key/value API
//! `expansion_enabled` and `expansion_exclusions` already use — rather than a
//! second mechanism. New keys therefore need no store migration, exactly as
//! data-model.md's `preferences` table was designed for.
//!
//! Split by concern rather than kept as one file: hotkeys, appearance, the
//! result limit and the exclusion lists are four independent preferences
//! that happen to share a storage mechanism, not one topic.

mod appearance;
mod hotkeys;
mod lists;
mod result_limit;

pub use appearance::{AppearanceMode, read_appearance, write_appearance};
pub use hotkeys::{
    HotkeyAction, HotkeySelection, HotkeyWriteError, clear_hotkey, effective_selection,
    write_hotkey,
};
pub use lists::{StringListKind, read_string_list, write_string_list};
pub use result_limit::{ResultLimit, read_result_limit, write_result_limit};
