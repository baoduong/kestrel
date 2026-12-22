//! Kestrel: a keyboard-first macOS launcher.
//!
//! Runs as a background agent with no Dock icon, summoned by a global hotkey.

fn main() {
    // Scaffolding only. The NSApplication bootstrap lands in task T021.
    println!("kestrel {}", env!("CARGO_PKG_VERSION"));
}
