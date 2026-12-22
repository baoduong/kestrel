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

/// What a hotkey does, in the form `hotkeys.action` stores it (data-model.md).
///
/// Layouts and commands are carried as names rather than typed values because
/// this layer registers key combinations; what a layout name means is decided
/// where the geometry lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Summon,
    Layout(String),
    Command(String),
}

impl Action {
    /// Reads the stored form. Returns nothing for an unknown prefix, so a row
    /// written by a newer version is ignored rather than guessed at.
    #[must_use]
    pub fn parse(stored: &str) -> Option<Self> {
        match stored {
            "summon" => Some(Self::Summon),
            _ => stored.split_once(':').and_then(|(kind, rest)| {
                if rest.is_empty() {
                    return None;
                }
                match kind {
                    "layout" => Some(Self::Layout(rest.to_owned())),
                    "command" => Some(Self::Command(rest.to_owned())),
                    _ => None,
                }
            }),
        }
    }
}

impl std::fmt::Display for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Summon => write!(f, "summon"),
            Self::Layout(name) => write!(f, "layout:{name}"),
            Self::Command(id) => write!(f, "command:{id}"),
        }
    }
}

/// Every global hotkey Kestrel holds.
///
/// One manager for all of them, deliberately. `GlobalHotKeyEvent::receiver()`
/// is a single process-wide queue, so two independent pollers would drain it
/// and discard each other's presses. Draining happens once, here, and every
/// press is matched against every binding.
pub struct Hotkeys {
    manager: GlobalHotKeyManager,
    bound: Vec<(HotKey, Action)>,
}

impl Hotkeys {
    /// # Errors
    /// Returns `Registration` when the system refuses to create the manager.
    pub fn new() -> Result<Self, BindingError> {
        let manager = GlobalHotKeyManager::new().map_err(|e| BindingError::Registration {
            combination: "any".to_owned(),
            detail: e.to_string(),
        })?;
        Ok(Self {
            manager,
            bound: Vec::new(),
        })
    }

    /// Claims one combination for one action.
    ///
    /// # Errors
    /// Returns `AlreadyClaimed` when the combination is taken, or
    /// `Registration` otherwise. Either names the specific combination, so
    /// the owner learns which one to change rather than that "a hotkey"
    /// failed.
    pub fn bind(&mut self, binding: Binding, action: Action) -> Result<(), BindingError> {
        let hotkey = HotKey::new(Some(binding.modifiers), binding.code);

        self.manager.register(hotkey).map_err(|e| {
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

        self.bound.push((hotkey, action));
        Ok(())
    }

    /// Everything pressed since the last call, in no particular order.
    ///
    /// Carbon delivers on the main run loop, so this is called from the
    /// application's event pump rather than a background thread.
    #[must_use]
    pub fn poll(&self) -> Vec<Action> {
        let mut fired = Vec::new();
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.state != global_hotkey::HotKeyState::Pressed {
                continue;
            }
            if let Some((_, action)) = self
                .bound
                .iter()
                .find(|(hotkey, _)| hotkey.id() == event.id)
            {
                fired.push(action.clone());
            }
        }
        fired
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        // Leaving a Carbon registration behind outlives the process and makes
        // the combination unusable until logout.
        for (hotkey, _) in &self.bound {
            let _ = self.manager.unregister(*hotkey);
        }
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
