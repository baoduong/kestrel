//! Login launches use the signed main app's ordinary entry point, so they
//! get the same initialization as a launch from Finder (FR-059).

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSError;

#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C-unwind" {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegistrationStatus {
    NotRegistered,
    Enabled,
    RequiresApproval,
    NotFound,
    Unknown(isize),
}

impl From<isize> for RegistrationStatus {
    fn from(status: isize) -> Self {
        match status {
            0 => Self::NotRegistered,
            1 => Self::Enabled,
            2 => Self::RequiresApproval,
            3 => Self::NotFound,
            other => Self::Unknown(other),
        }
    }
}

fn main_service() -> Retained<AnyObject> {
    // SAFETY: on macOS 13+, +mainAppService returns a nonnull SMAppService.
    unsafe { msg_send![class!(SMAppService), mainAppService] }
}

#[must_use]
pub fn status() -> RegistrationStatus {
    // SAFETY: -status on SMAppService returns an NSInteger, including values
    // added after the SDK this binary was built with.
    let raw: isize = unsafe { msg_send![&*main_service(), status] };
    raw.into()
}

/// Requests launch at subsequent logins; approval is reflected in [`status`].
///
/// # Errors
/// Preserves the system error, including denied consent or an invalid signature.
pub fn register() -> Result<(), Retained<NSError>> {
    // SAFETY: SMAppService returns BOOL and writes an autoreleased NSError on failure.
    unsafe { msg_send![&*main_service(), registerAndReturnError: _] }
}

/// Prevents subsequent login launches without terminating the running app.
///
/// # Errors
/// Preserves the system error, including an already unregistered service.
pub fn unregister() -> Result<(), Retained<NSError>> {
    // SAFETY: SMAppService returns BOOL and writes an autoreleased NSError on failure.
    unsafe { msg_send![&*main_service(), unregisterAndReturnError: _] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_enabled_service_is_eligible_to_launch() {
        for (raw, expected) in [
            (0, RegistrationStatus::NotRegistered),
            (1, RegistrationStatus::Enabled),
            (2, RegistrationStatus::RequiresApproval),
            (3, RegistrationStatus::NotFound),
            (4, RegistrationStatus::Unknown(4)),
        ] {
            assert_eq!(RegistrationStatus::from(raw), expected);
        }
    }
}
