//! Checking for a newer Kestrel, without the launcher opening a socket.
//!
//! FR-060 wants updating to be user-initiated or user-approved, with no path
//! that bypasses consent. Principle I is stricter and non-negotiable: any
//! outbound socket in the launcher process is a bug by definition, and the
//! only permitted network traffic belongs to an extension the owner
//! installed. SC-016 is the test of that.
//!
//! Those cannot both hold if the launcher fetches a version manifest itself.
//! So it does not. The owner asks to check for updates, and Kestrel hands the
//! releases page to the browser: the browser makes the connection, the
//! launcher makes none, and the owner sees what they are being offered before
//! anything is downloaded. Consent is not a dialogue box in front of a
//! download that was going to happen anyway — it is the owner doing it.
//!
//! The cost is honest: Kestrel cannot tell the owner a newer version exists.
//! It can only tell them where to look, and what they are running now.

use kestrel_platform::apps;

/// Where releases are published. Opened in the browser, never fetched here.
const RELEASES: &str = "https://github.com/baoduong/kestrel/releases";

/// The running version, from the build that produced this binary.
#[must_use]
pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    /// The browser could not be opened.
    CouldNotOpen(String),
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CouldNotOpen(detail) => {
                write!(f, "could not open the releases page: {detail}")
            }
        }
    }
}

impl std::error::Error for UpdateError {}

/// Opens the releases page in the owner's browser.
///
/// Called only when the owner asks. There is no timer, no startup check and
/// no background poll, because any of those would be the launcher deciding to
/// talk to a server.
///
/// # Errors
/// Returns `CouldNotOpen` with what the system reported.
pub fn open_releases_page() -> Result<(), UpdateError> {
    apps::open_destination(RELEASES, None).map_err(UpdateError::CouldNotOpen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_releases_destination_is_a_plain_https_url() {
        // A file path or a custom scheme here would hand `open` something
        // other than a web page, which is not what the owner asked for.
        assert!(RELEASES.starts_with("https://"));
        assert!(!RELEASES.contains(char::is_whitespace));
    }

    #[test]
    fn the_running_version_is_reported_and_non_empty() {
        let version = current_version();
        assert_ne!(version, "");
        assert!(
            version.chars().next().is_some_and(|c| c.is_ascii_digit()),
            "a version the owner can compare should start with a number, got {version:?}"
        );
    }
}
