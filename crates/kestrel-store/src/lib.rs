//! Local persistence for Kestrel.
//!
//! One SQLite database in WAL mode with one transaction per record, so a
//! forced kill loses at most the in-flight write. Every stored value is text;
//! there is no binary payload store.
