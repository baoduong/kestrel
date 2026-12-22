//! macOS system APIs, each behind a trait so tests can substitute a fake.
//!
//! Along with `kestrel-ui`, this is one of only two crates permitted to use
//! `unsafe` or touch `objc2`.
