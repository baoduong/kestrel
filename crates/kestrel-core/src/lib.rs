//! Kestrel's logic core: the searchable corpus, fuzzy matching, ranking,
//! calculation, snippet expansion, and window layouts.
//!
//! This crate is deliberately free of platform dependencies. Nothing here may
//! reference `objc2` or call into macOS, so every rule in it can be tested
//! without a window server, a running app, or any granted permission. See
//! `specs/001-kestrel-launcher/plan.md` for why that boundary exists.

#![forbid(unsafe_code)]

pub mod calc;
pub mod corpus;
pub mod layouts;
pub mod matcher;
mod quicklinks;
pub mod ranking;
pub mod snippets;
mod units;

pub use quicklinks::{DestinationError, QuicklinkDestination};
