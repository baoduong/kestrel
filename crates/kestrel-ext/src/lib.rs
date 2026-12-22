//! The extension host.
//!
//! Extensions are separate executables speaking newline-delimited JSON over
//! stdio. Each runs in its own process group so a crash, hang, or runaway
//! cannot take the launcher with it. The wire format is specified in
//! `specs/001-kestrel-launcher/contracts/extension-protocol.md`.

mod limits;
pub mod manifest;
pub mod protocol;
pub mod schema;
pub mod supervisor;
