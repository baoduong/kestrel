//! The global hotkey that summons the panel.
//!
//! Backed by Carbon's `RegisterEventHotKey` through the `global-hotkey` crate.
//! Research decision D-03 chose it over the alternatives for one reason that
//! decides whether the product works at all: it needs **no permission**, and it
//! consumes the key combination so the frontmost application never sees it.
//!
//! An event tap could also intercept, but needs Input Monitoring; a global
//! monitor needs Accessibility and can only observe, never swallow. Either
//! would mean Kestrel is useless until the owner grants something, which
//! constitution Principle V forbids.

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};

/// Reasons a binding cannot be used, each actionable by the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingError {
    /// Carbon does not reliably deliver combinations without Command or
    /// Control, and cannot express modifier-only triggers at all (D-03).
    MissingRequiredModifier,
    /// The system or another application already owns this combination.
    /// Reported with the binding named, never silently swallowed.
    AlreadyClaimed {
        combination: String,
    },
    Registration {
        combination: String,
        detail: String,
    },
}

impl std::fmt::Display for BindingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingRequiredModifier => {
                write!(f, "hotkey must include Command or Control")
            }
            Self::AlreadyClaimed { combination } => {
                write!(
                    f,
                    "{combination} is already claimed by the system or another app"
                )
            }
            Self::Registration {
                combination,
                detail,
            } => {
                write!(f, "could not register {combination}: {detail}")
            }
        }
    }
}

impl std::error::Error for BindingError {}

/// A key combination the owner chose, validated before registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    modifiers: Modifiers,
    code: Code,
}

impl Binding {
    /// # Errors
    /// Returns `MissingRequiredModifier` if neither Command nor Control is
    /// present. Option-only and Shift-only combinations do not fire reliably
    /// on current macOS, and modifier-only triggers are not expressible
    /// through Carbon, so rejecting them here turns a mysterious dead hotkey
    /// into a message at the moment of assignment.
    pub fn new(modifiers: Modifiers, code: Code) -> Result<Self, BindingError> {
        if !modifiers.intersects(Modifiers::META | Modifiers::CONTROL) {
            return Err(BindingError::MissingRequiredModifier);
        }
        Ok(Self { modifiers, code })
    }

    #[must_use]
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if self.modifiers.contains(Modifiers::CONTROL) {
            parts.push("Control");
        }
        if self.modifiers.contains(Modifiers::ALT) {
            parts.push("Option");
        }
        if self.modifiers.contains(Modifiers::SHIFT) {
            parts.push("Shift");
        }
        if self.modifiers.contains(Modifiers::META) {
            parts.push("Command");
        }
        format!("{}-{:?}", parts.join("-"), self.code)
    }
}

impl Default for Binding {
    /// Control-Space. Command-Space belongs to the system search field, and
    /// taking it would put Kestrel in a fight it cannot win.
    fn default() -> Self {
        Self {
            modifiers: Modifiers::CONTROL,
            code: Code::Space,
        }
    }
}

pub struct Hotkey {
    manager: GlobalHotKeyManager,
    registered: HotKey,
    binding: Binding,
}

impl Hotkey {
    /// Registers the summon hotkey.
    ///
    /// # Errors
    /// Returns `AlreadyClaimed` when the combination is taken, or
    /// `Registration` for any other failure. Either way the specific binding
    /// is named so the owner can pick another.
    pub fn register(binding: Binding) -> Result<Self, BindingError> {
        let manager = GlobalHotKeyManager::new().map_err(|e| BindingError::Registration {
            combination: binding.describe(),
            detail: e.to_string(),
        })?;

        let hotkey = HotKey::new(Some(binding.modifiers), binding.code);

        manager.register(hotkey).map_err(|e| {
            let combination = binding.describe();
            let detail = e.to_string();
            if detail.contains("already") || detail.contains("registered") {
                BindingError::AlreadyClaimed { combination }
            } else {
                BindingError::Registration {
                    combination,
                    detail,
                }
            }
        })?;

        Ok(Self {
            manager,
            registered: hotkey,
            binding,
        })
    }

    #[must_use]
    pub fn binding(&self) -> Binding {
        self.binding
    }

    /// Non-blocking poll for a press since the last call.
    ///
    /// Carbon delivers on the main run loop, so this is called from the
    /// application's event pump rather than a background thread.
    #[must_use]
    pub fn pressed(&self) -> bool {
        let mut fired = false;
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.id == self.registered.id()
                && event.state == global_hotkey::HotKeyState::Pressed
            {
                fired = true;
            }
        }
        fired
    }
}

impl Drop for Hotkey {
    fn drop(&mut self) {
        // Leaving a Carbon registration behind outlives the process and makes
        // the combination unusable until logout.
        let _ = self.manager.unregister(self.registered);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_combination_without_command_or_control() {
        let err = Binding::new(Modifiers::SHIFT, Code::Space).unwrap_err();
        assert_eq!(err, BindingError::MissingRequiredModifier);

        let err = Binding::new(Modifiers::ALT, Code::KeyK).unwrap_err();
        assert_eq!(err, BindingError::MissingRequiredModifier);
    }

    #[test]
    fn accepts_command_or_control() {
        assert!(Binding::new(Modifiers::META, Code::Space).is_ok());
        assert!(Binding::new(Modifiers::CONTROL, Code::Space).is_ok());
        assert!(Binding::new(Modifiers::META | Modifiers::SHIFT, Code::KeyK).is_ok());
    }

    #[test]
    fn default_avoids_the_system_search_combination() {
        let d = Binding::default();
        assert!(
            !d.modifiers.contains(Modifiers::META),
            "must not take Command-Space"
        );
        assert!(d.modifiers.contains(Modifiers::CONTROL));
    }

    #[test]
    fn describes_binding_for_error_messages() {
        let b = Binding::new(Modifiers::META | Modifiers::SHIFT, Code::KeyK).unwrap();
        let text = b.describe();
        assert!(text.contains("Command"), "{text}");
        assert!(text.contains("Shift"), "{text}");
    }
}
