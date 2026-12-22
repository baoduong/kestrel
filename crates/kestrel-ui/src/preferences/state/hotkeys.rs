//! The global hotkey and the sixteen per-layout hotkeys (FR-002, FR-037):
//! what can be bound, how a candidate is validated and checked against
//! Kestrel's own other bindings, and how a binding persists.
//!
//! Slightly over this codebase's 250-line guideline with its test module
//! included: validating, conflict-checking and persisting a hotkey is one
//! workflow, and splitting it by mechanism rather than by concern would
//! fragment that one workflow instead of separating two different ones.

use global_hotkey::hotkey::{Code, Modifiers};
use kestrel_core::layouts::Layout;
use kestrel_platform::hotkey::{Binding, BindingError};
use kestrel_store::{Store, StoreError};
use serde_json::Value;

use super::super::keys::{ALL_LAYOUTS, layout_label, layout_slug};

const HOTKEY_SUMMON_KEY: &str = "hotkey.summon";

fn hotkey_layout_key(layout: Layout) -> String {
    format!("hotkey.layout.{}", layout_slug(layout))
}

/// One action a hotkey can be bound to, in the set FR-053 and FR-037 name:
/// the single summon hotkey, or one of the sixteen window layouts.
///
/// Deliberately not `kestrel_platform::hotkey::Action`: that type also
/// carries `Command(String)`, which nothing in FR-053 asks a preferences
/// surface to edit, and adding it here without a named requirement would be
/// guessing at the list rather than reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    Summon,
    Layout(Layout),
}

impl HotkeyAction {
    /// Every editable action, in the order the action popup lists them:
    /// summon first because it is the one binding that always exists, then
    /// every layout in `keys::ALL_LAYOUTS` order.
    pub fn all() -> impl Iterator<Item = Self> {
        std::iter::once(Self::Summon).chain(ALL_LAYOUTS.into_iter().map(Self::Layout))
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Summon => "Summon Kestrel",
            Self::Layout(layout) => layout_label(layout),
        }
    }

    /// Whether this action may be stored with no binding at all. Summon
    /// must always have one (FR-002); a layout can be invoked by name from
    /// the launcher itself, so leaving it unbound is a legitimate choice.
    #[must_use]
    pub const fn can_be_cleared(self) -> bool {
        matches!(self, Self::Layout(_))
    }

    fn storage_key(self) -> String {
        match self {
            Self::Summon => HOTKEY_SUMMON_KEY.to_owned(),
            Self::Layout(layout) => hotkey_layout_key(layout),
        }
    }
}

/// A modifier-and-key combination as the hotkey editor holds it before
/// validation. Not every value is a usable hotkey — `validate` is what
/// checks that — but every value is representable, including the ones a
/// half-finished checkbox selection produces while the owner is still
/// choosing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotkeySelection {
    pub modifiers: Modifiers,
    pub code: Code,
}

impl HotkeySelection {
    /// # Errors
    /// Returns [`BindingError::MissingRequiredModifier`] when neither
    /// Command nor Control is selected (research.md D-03).
    pub fn validate(self) -> Result<Binding, BindingError> {
        Binding::new(self.modifiers, self.code)
    }

    fn to_json(self) -> Value {
        serde_json::json!({ "modifiers": self.modifiers.bits(), "code": self.code.to_string() })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let modifiers = object.get("modifiers")?.as_u64()?;
        let modifiers = Modifiers::from_bits_truncate(u32::try_from(modifiers).ok()?);
        let code = object.get("code")?.as_str()?.parse().ok()?;
        Some(Self { modifiers, code })
    }
}

/// The summon hotkey's shipped default: Control-Space, matching
/// `kestrel_platform::hotkey::Binding::default()`.
///
/// `Binding`'s fields are private with no accessor, so this cannot be read
/// off that value directly; adding one would mean editing
/// `kestrel-platform`, which is out of this crate's reach. The value is
/// documented there (research.md D-03: "Command-Space belongs to the system
/// search field") and duplicated here as a literal rather than guessed at.
pub const SUMMON_DEFAULT: HotkeySelection = HotkeySelection {
    modifiers: Modifiers::CONTROL,
    code: Code::Space,
};

/// The binding the hotkey editor should show for `action`: the stored
/// value, or — for [`HotkeyAction::Summon`] only — the shipped default when
/// nothing has been saved yet, since summon always has an effective
/// binding (FR-002). A layout with nothing stored is genuinely unbound, so
/// no fallback applies there.
#[must_use]
pub fn effective_selection(store: &Store, action: HotkeyAction) -> Option<HotkeySelection> {
    read_hotkey(store, action).or(match action {
        HotkeyAction::Summon => Some(SUMMON_DEFAULT),
        HotkeyAction::Layout(_) => None,
    })
}

/// Reads the stored binding for one action. `None` covers both "never set"
/// and a row explicitly holding JSON `null`, which is how [`clear_hotkey`]
/// records "no shortcut" for a layout — both mean the same thing to a
/// reader, so they are not distinguished here.
#[must_use]
pub fn read_hotkey(store: &Store, action: HotkeyAction) -> Option<HotkeySelection> {
    store
        .preference(&action.storage_key())
        .ok()
        .flatten()
        .and_then(|value| HotkeySelection::from_json(&value))
}

/// Reports every other action's stored binding, for conflict checking.
/// Excludes `action` itself, since comparing a candidate against its own
/// current value would always "conflict".
fn other_bindings(store: &Store, action: HotkeyAction) -> Vec<(HotkeyAction, HotkeySelection)> {
    HotkeyAction::all()
        .filter(|other| *other != action)
        .filter_map(|other| read_hotkey(store, other).map(|selection| (other, selection)))
        .collect()
}

/// The already-bound Kestrel action `candidate` would collide with, if any.
///
/// Pure and store-free so it is testable without a window server; this is
/// the check that does not need the OS (two Kestrel actions cannot share a
/// combination) as distinct from the OS-level conflict a live registration
/// probe would find (research.md D-03, T033).
#[must_use]
pub fn conflicting_action(
    candidate: HotkeySelection,
    bindings: &[(HotkeyAction, HotkeySelection)],
) -> Option<HotkeyAction> {
    bindings
        .iter()
        .find(|(_, bound)| bound.modifiers == candidate.modifiers && bound.code == candidate.code)
        .map(|(action, _)| *action)
}

#[derive(Debug)]
pub enum HotkeyWriteError {
    /// FR-002: the summon hotkey always exists; this is not a punt, it is
    /// what keeps "the hotkey stopped working" from ever being the answer.
    SummonCannotBeCleared,
    ConflictsWith(HotkeyAction),
    Invalid(BindingError),
    Store(StoreError),
}

impl std::fmt::Display for HotkeyWriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SummonCannotBeCleared => {
                write!(f, "the summon hotkey is required and cannot be cleared")
            }
            Self::ConflictsWith(action) => {
                write!(f, "already bound to {}", action.label())
            }
            Self::Invalid(error) => write!(f, "{error}"),
            Self::Store(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for HotkeyWriteError {}

/// Validates `selection` against FR-002/FR-037's rules, checks it against
/// every other Kestrel action already bound, and persists it.
///
/// Does not probe the operating system: a combination another application
/// already owns still saves here and is reported as a live conflict only
/// when the running launcher next tries to register it (T033), matching how
/// `expansion_enabled` and every other preference here already take effect
/// on next launch rather than live.
///
/// # Errors
/// See [`HotkeyWriteError`].
pub fn write_hotkey(
    store: &Store,
    action: HotkeyAction,
    selection: HotkeySelection,
) -> Result<Binding, HotkeyWriteError> {
    let binding = selection.validate().map_err(HotkeyWriteError::Invalid)?;
    if let Some(other) = conflicting_action(selection, &other_bindings(store, action)) {
        return Err(HotkeyWriteError::ConflictsWith(other));
    }
    store
        .set_preference(&action.storage_key(), &selection.to_json())
        .map_err(HotkeyWriteError::Store)?;
    Ok(binding)
}

/// # Errors
/// Returns [`HotkeyWriteError::SummonCannotBeCleared`] for
/// [`HotkeyAction::Summon`], or a store error.
pub fn clear_hotkey(store: &Store, action: HotkeyAction) -> Result<(), HotkeyWriteError> {
    if !action.can_be_cleared() {
        return Err(HotkeyWriteError::SummonCannotBeCleared);
    }
    store
        .set_preference(&action.storage_key(), &Value::Null)
        .map_err(HotkeyWriteError::Store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kestrel_store::Store;
    use serde_json::json;
    use tempfile::TempDir;

    fn store() -> (TempDir, Store) {
        let dir = TempDir::new().unwrap();
        let store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
        (dir, store)
    }

    #[test]
    fn a_hotkey_selection_round_trips_through_json_including_every_modifier() {
        let selection = HotkeySelection {
            modifiers: Modifiers::CONTROL | Modifiers::ALT,
            code: Code::ArrowLeft,
        };
        let json = selection.to_json();
        assert_eq!(HotkeySelection::from_json(&json), Some(selection));
    }

    #[test]
    fn a_malformed_stored_hotkey_is_read_as_absent_not_a_crash() {
        assert_eq!(HotkeySelection::from_json(&json!("not an object")), None);
        assert_eq!(
            HotkeySelection::from_json(&json!({"modifiers": "nope", "code": "KeyA"})),
            None
        );
        assert_eq!(
            HotkeySelection::from_json(&json!({"modifiers": 8, "code": "NotARealCode"})),
            None
        );
    }

    #[test]
    fn writing_and_reading_the_summon_hotkey_round_trips() {
        let (_dir, store) = store();
        let selection = HotkeySelection {
            modifiers: Modifiers::CONTROL,
            code: Code::Space,
        };
        write_hotkey(&store, HotkeyAction::Summon, selection).unwrap();
        assert_eq!(read_hotkey(&store, HotkeyAction::Summon), Some(selection));
    }

    #[test]
    fn the_summon_hotkey_has_an_effective_binding_before_anything_is_ever_saved() {
        let (_dir, store) = store();
        assert_eq!(read_hotkey(&store, HotkeyAction::Summon), None);
        assert_eq!(
            effective_selection(&store, HotkeyAction::Summon),
            Some(SUMMON_DEFAULT)
        );
    }

    #[test]
    fn an_unbound_layout_has_no_effective_binding_to_fall_back_to() {
        let (_dir, store) = store();
        let action = HotkeyAction::Layout(Layout::Center);
        assert_eq!(effective_selection(&store, action), None);
    }

    #[test]
    fn once_a_summon_hotkey_is_saved_it_is_the_effective_one_not_the_default() {
        let (_dir, store) = store();
        let chosen = HotkeySelection {
            modifiers: Modifiers::META,
            code: Code::KeyK,
        };
        write_hotkey(&store, HotkeyAction::Summon, chosen).unwrap();
        assert_eq!(
            effective_selection(&store, HotkeyAction::Summon),
            Some(chosen)
        );
    }

    #[test]
    fn the_summon_hotkey_refuses_to_clear() {
        let (_dir, store) = store();
        let error = clear_hotkey(&store, HotkeyAction::Summon).unwrap_err();
        assert!(matches!(error, HotkeyWriteError::SummonCannotBeCleared));
    }

    #[test]
    fn a_layout_hotkey_clears_to_no_binding_rather_than_an_error() {
        let (_dir, store) = store();
        let action = HotkeyAction::Layout(Layout::Maximize);
        let selection = HotkeySelection {
            modifiers: Modifiers::CONTROL | Modifiers::ALT,
            code: Code::ArrowUp,
        };
        write_hotkey(&store, action, selection).unwrap();
        assert!(read_hotkey(&store, action).is_some());
        clear_hotkey(&store, action).unwrap();
        assert_eq!(read_hotkey(&store, action), None);
    }

    #[test]
    fn a_binding_missing_command_or_control_is_rejected_before_it_is_saved() {
        let (_dir, store) = store();
        let selection = HotkeySelection {
            modifiers: Modifiers::SHIFT,
            code: Code::KeyK,
        };
        let error = write_hotkey(&store, HotkeyAction::Summon, selection).unwrap_err();
        assert!(matches!(error, HotkeyWriteError::Invalid(_)));
        assert_eq!(read_hotkey(&store, HotkeyAction::Summon), None);
    }

    #[test]
    fn binding_a_layout_to_an_already_used_combination_is_refused_and_names_the_owner() {
        let (_dir, store) = store();
        let combo = HotkeySelection {
            modifiers: Modifiers::CONTROL | Modifiers::ALT,
            code: Code::ArrowLeft,
        };
        write_hotkey(&store, HotkeyAction::Layout(Layout::LeftHalf), combo).unwrap();

        let error =
            write_hotkey(&store, HotkeyAction::Layout(Layout::RightHalf), combo).unwrap_err();
        assert!(matches!(
            error,
            HotkeyWriteError::ConflictsWith(HotkeyAction::Layout(Layout::LeftHalf))
        ));
        // The rejected write must not have replaced the first binding.
        assert_eq!(
            read_hotkey(&store, HotkeyAction::Layout(Layout::RightHalf)),
            None
        );
    }

    #[test]
    fn rebinding_an_action_to_its_own_current_combination_is_not_a_conflict() {
        let (_dir, store) = store();
        let action = HotkeyAction::Layout(Layout::Center);
        let combo = HotkeySelection {
            modifiers: Modifiers::CONTROL | Modifiers::ALT,
            code: Code::ArrowDown,
        };
        write_hotkey(&store, action, combo).unwrap();
        // Saving the same action with the same value again must succeed.
        write_hotkey(&store, action, combo).unwrap();
    }

    #[test]
    fn every_hotkey_action_is_listed_exactly_once() {
        // `HotkeyAction` carries `kestrel_core::layouts::Layout`, which does
        // not derive `Hash`, so uniqueness is checked by linear scan rather
        // than a `HashSet`; seventeen entries make that perfectly cheap.
        let actions: Vec<_> = HotkeyAction::all().collect();
        assert_eq!(actions.len(), 17, "summon plus sixteen layouts");
        assert_eq!(actions[0], HotkeyAction::Summon);
        for (index, action) in actions.iter().enumerate() {
            assert!(
                !actions[..index].contains(action),
                "{action:?} listed twice"
            );
        }
    }
}
