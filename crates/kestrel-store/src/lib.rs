//! Local persistence for Kestrel.
//!
//! One SQLite database in WAL mode with one transaction per record, so a
//! forced kill loses at most the in-flight write. Every stored value is text;
//! there is no binary payload store.

mod aliases;
mod db;
mod migrations;
mod preferences;
mod usage;

pub use db::{Recovery, Store, StoreError};
pub use usage::UsageRecord;
