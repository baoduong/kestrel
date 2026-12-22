//! Secret extension preferences, in the system Keychain (FR-049).
//!
//! A preference an extension declares `secret` never has its value in the
//! database, in a config file, or in a log line. The database column stays
//! NULL and the real value lives here, under `com.kestrel.ext.<id>`.
//!
//! The service name is derived rather than accepted, so a caller cannot pass
//! a service string that reaches outside Kestrel's own namespace — storing an
//! extension's token under some other application's service would be a way to
//! read or clobber it.

use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

/// Keychain services are a flat namespace shared by every application on the
/// machine, so Kestrel's entries carry a prefix that is unambiguously ours.
const PREFIX: &str = "com.kestrel.ext.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeychainError {
    /// The extension identifier is not one that can name a Keychain service.
    InvalidExtensionId,
    /// No secret is stored for that extension and key.
    NotFound,
    /// The Keychain refused, most often because the owner denied access.
    Refused(String),
    /// The stored bytes are not the UTF-8 that was written.
    Corrupt,
}

impl std::fmt::Display for KeychainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidExtensionId => write!(f, "that extension id cannot name a Keychain entry"),
            Self::NotFound => write!(f, "no secret is stored for that preference"),
            Self::Refused(detail) => write!(f, "the Keychain refused: {detail}"),
            Self::Corrupt => write!(f, "the stored secret is not valid text"),
        }
    }
}

impl std::error::Error for KeychainError {}

/// Builds the service name for an extension.
///
/// Rejects anything that is not a plain reverse-DNS identifier. A `/`, a NUL,
/// or an empty segment could make one extension's service name collide with
/// another's, and a collision here is one extension reading another's token.
fn service(extension_id: &str) -> Result<String, KeychainError> {
    let usable = !extension_id.is_empty()
        && extension_id.len() <= 255
        && extension_id.split('.').all(|segment| {
            !segment.is_empty()
                && segment
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        });

    if usable {
        Ok(format!("{PREFIX}{extension_id}"))
    } else {
        Err(KeychainError::InvalidExtensionId)
    }
}

/// Stores a secret, replacing any previous value for the same preference.
///
/// # Errors
/// Returns `InvalidExtensionId` for an id that cannot name an entry, or
/// `Refused` with what the Keychain reported.
pub fn store(extension_id: &str, key: &str, secret: &str) -> Result<(), KeychainError> {
    let service = service(extension_id)?;
    set_generic_password(&service, key, secret.as_bytes())
        .map_err(|error| KeychainError::Refused(error.to_string()))
}

/// Reads a secret.
///
/// # Errors
/// Returns `NotFound` when nothing is stored, `Corrupt` when the stored bytes
/// are not UTF-8, or `Refused` when the owner denied access.
pub fn read(extension_id: &str, key: &str) -> Result<String, KeychainError> {
    let service = service(extension_id)?;
    let bytes = get_generic_password(&service, key).map_err(|error| {
        // A missing entry and a denied one are different situations with
        // different remedies, and the caller cannot tell them apart from a
        // single error string.
        if error.code() == ERR_SEC_ITEM_NOT_FOUND {
            KeychainError::NotFound
        } else {
            KeychainError::Refused(error.to_string())
        }
    })?;

    String::from_utf8(bytes).map_err(|_| KeychainError::Corrupt)
}

/// Removes a secret, reporting success when there was nothing to remove.
///
/// Uninstall must be able to say it left nothing behind, and an extension
/// that never stored a secret is already in that state.
///
/// # Errors
/// Returns `Refused` when the Keychain denied the deletion.
pub fn remove(extension_id: &str, key: &str) -> Result<(), KeychainError> {
    let service = service(extension_id)?;
    match delete_generic_password(&service, key) {
        Ok(()) => Ok(()),
        Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
        Err(error) => Err(KeychainError::Refused(error.to_string())),
    }
}

/// Removes every secret stored for an extension, whatever their keys.
///
/// Uninstall promises that nothing is left behind, and it cannot enumerate
/// what an extension stored: preferences come and go across versions, so the
/// only reliable removal is by service. `security-framework` exposes no way
/// to express that — `PasswordOptions` always carries an account — so the
/// query is built here against `SecItemDelete`, which deletes every item
/// matching the attributes it is given.
///
/// # Errors
/// Returns `InvalidExtensionId` for an id that cannot name a service, or
/// `Refused` with the `OSStatus`. Finding nothing is success: an extension that
/// stored no secret is already in the state this guarantees.
pub fn remove_all(extension_id: &str) -> Result<(), KeychainError> {
    use objc2_core_foundation::{CFDictionary, CFRetained, CFString, CFType};

    const MOST_SECRETS_AN_EXTENSION_PLAUSIBLY_STORES: usize = 256;

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C-unwind" {
        static kSecClass: &'static CFString;
        static kSecClassGenericPassword: &'static CFString;
        static kSecAttrService: &'static CFString;
        fn SecItemDelete(query: &CFDictionary) -> i32;
    }

    let service = service(extension_id)?;

    // SAFETY: these are constant CFStrings vended by Security.framework for
    // the lifetime of the process.
    let (class_key, generic, service_key) =
        unsafe { (kSecClass, kSecClassGenericPassword, kSecAttrService) };

    let service = CFString::from_str(&service);
    let query: CFRetained<CFDictionary<CFType, CFType>> = CFDictionary::from_slices(
        &[
            class_key.as_ref() as &CFType,
            service_key.as_ref() as &CFType,
        ],
        &[generic.as_ref() as &CFType, service.as_ref() as &CFType],
    );

    // Measured 2026-12-22: SecItemDelete removes ONE matching item per call
    // on macOS, and kSecMatchLimitAll does not change that — a service
    // holding two keys lost one and kept the other. So it is called until
    // nothing matches. Bounded, because a call that kept reporting success
    // without deleting anything would otherwise spin forever.
    for _ in 0..MOST_SECRETS_AN_EXTENSION_PLAUSIBLY_STORES {
        // SAFETY: the query outlives the call and names only a class and a
        // service, so each delete is scoped to this extension's own items.
        match unsafe { SecItemDelete(query.as_opaque()) } {
            0 => (),
            ERR_SEC_ITEM_NOT_FOUND => return Ok(()),
            status => return Err(KeychainError::Refused(format!("OSStatus {status}"))),
        }
    }

    Err(KeychainError::Refused(
        "the keychain kept reporting items to delete for this service".to_owned(),
    ))
}

/// `errSecItemNotFound` from Security.framework.
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_name_is_always_inside_kestrels_namespace() {
        assert_eq!(
            service("dev.example.invoices").unwrap(),
            "com.kestrel.ext.dev.example.invoices"
        );
    }

    #[test]
    fn an_id_that_could_escape_the_namespace_is_refused() {
        // Each of these could make one extension's entry collide with
        // another's, or with an entry belonging to a different application.
        for hostile in [
            "../other",
            "a/b",
            "",
            ".",
            "a..b",
            "a.",
            ".a",
            "with space",
            "null\0byte",
        ] {
            assert_eq!(
                service(hostile),
                Err(KeychainError::InvalidExtensionId),
                "{hostile:?} should not be able to name an entry"
            );
        }
    }

    #[test]
    fn ordinary_reverse_dns_ids_are_accepted() {
        for ok in ["a", "dev.example.x", "com.a-b.c_d", "x9.y8"] {
            assert!(service(ok).is_ok(), "{ok:?} should be usable");
        }
    }

    #[test]
    fn an_over_long_id_is_refused() {
        let long = "a".repeat(256);
        assert_eq!(service(&long), Err(KeychainError::InvalidExtensionId));
    }
}
