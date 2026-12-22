//! macOS system APIs, each behind a trait so tests can substitute a fake.
//!
//! Along with `kestrel-ui`, this is one of only two crates permitted to use
//! `unsafe` or touch `objc2`.

pub mod hotkey;

pub mod apps;

pub mod watch;

pub mod clipboard;

pub mod insertion;

pub mod datetime;

pub mod focus;

pub mod expansion;

pub mod permissions;

pub mod windows;

pub mod system;

pub mod login_item;

pub mod spotlight;

pub mod instance;

pub mod keychain;
