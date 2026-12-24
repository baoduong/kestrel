//! The AppKit surface: a borderless, non-activating panel with a query field
//! and a result list.
//!
//! Kept deliberately thin. If this crate grows past roughly 1,500 lines, the
//! cost of hand-rolling AppKit has exceeded its estimate and the alternative
//! recorded in research decision D-02 should be reconsidered.

pub mod menu;

pub mod panel;
pub mod runloop;

pub mod search;

pub mod results;

pub mod actions;
pub mod confirm;

pub mod preferences;

pub mod extension_install;
