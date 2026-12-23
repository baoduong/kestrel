//! Local persistence for Kestrel.
//!
//! One SQLite database in WAL mode with one transaction per record, so a
//! forced kill loses at most the in-flight write. There is no binary payload store.

mod aliases;
mod db;
pub mod extensions;
mod favorites;
mod migrations;
mod preferences;
mod quicklinks;
mod snippets;
mod usage;

pub use db::{Recovery, Store, StoreError};
pub use preferences::DEFAULT_EXPANSION_EXCLUSIONS;
pub use quicklinks::{Quicklink, QuicklinkDraft};
pub use snippets::{Snippet, SnippetDraft};
pub use usage::UsageRecord;
