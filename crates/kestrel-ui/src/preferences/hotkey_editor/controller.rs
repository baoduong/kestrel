//! What the hotkey editor does: load the selected action's binding into its
//! controls, read a candidate back out, and act on Save/Clear. The view
//! construction that wires an instance of [`HotkeyEditorController`] to real
//! AppKit controls lives in the parent module.

use std::rc::Rc;

use global_hotkey::hotkey::Modifiers;
use kestrel_store::Store;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadOnly, define_class};
use objc2_app_kit::{
    NSButton, NSControlStateValueOff, NSControlStateValueOn, NSPopUpButton, NSTextField,
};
use objc2_foundation::NSString;

use super::super::keys::KEY_CHOICES;
use super::super::state::{HotkeyAction, HotkeySelection, HotkeyWriteError};

pub(super) struct ControllerState {
    pub(super) store: Rc<Store>,
    pub(super) actions: Vec<HotkeyAction>,
    pub(super) action_popup: Retained<NSPopUpButton>,
    pub(super) command_box: Retained<NSButton>,
    pub(super) control_box: Retained<NSButton>,
    pub(super) option_box: Retained<NSButton>,
    pub(super) shift_box: Retained<NSButton>,
    pub(super) key_popup: Retained<NSPopUpButton>,
    pub(super) status: Retained<NSTextField>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KestrelHotkeyEditorController"]
    #[ivars = ControllerState]
    pub(super) struct HotkeyEditorController;

    unsafe impl NSObjectProtocol for HotkeyEditorController {}

    impl HotkeyEditorController {
        #[unsafe(method(actionChanged:))]
        fn action_changed(&self, _sender: &AnyObject) {
            self.refresh();
        }

        #[unsafe(method(saveShortcut:))]
        fn save_shortcut(&self, _sender: &AnyObject) {
            self.commit_save();
        }

        #[unsafe(method(clearShortcut:))]
        fn clear_shortcut(&self, _sender: &AnyObject) {
            self.commit_clear();
        }
    }
);

impl HotkeyEditorController {
    fn selected_action(&self) -> HotkeyAction {
        let state = self.ivars();
        let index = usize::try_from(state.action_popup.indexOfSelectedItem()).unwrap_or(0);
        state
            .actions
            .get(index)
            .copied()
            .unwrap_or(HotkeyAction::Summon)
    }

    fn read_controls(&self) -> HotkeySelection {
        let state = self.ivars();
        let mut modifiers = Modifiers::empty();
        for (box_, flag) in [
            (&state.command_box, Modifiers::META),
            (&state.control_box, Modifiers::CONTROL),
            (&state.option_box, Modifiers::ALT),
            (&state.shift_box, Modifiers::SHIFT),
        ] {
            if box_.state() == NSControlStateValueOn {
                modifiers |= flag;
            }
        }
        let key_index = usize::try_from(state.key_popup.indexOfSelectedItem()).unwrap_or(0);
        let code = KEY_CHOICES
            .get(key_index)
            .map_or(KEY_CHOICES[0].1, |(_, code)| *code);
        HotkeySelection { modifiers, code }
    }

    fn write_controls(&self, selection: Option<HotkeySelection>) {
        let state = self.ivars();
        let selection = selection.unwrap_or(HotkeySelection {
            modifiers: Modifiers::empty(),
            code: KEY_CHOICES[0].1,
        });
        for (box_, flag) in [
            (&state.command_box, Modifiers::META),
            (&state.control_box, Modifiers::CONTROL),
            (&state.option_box, Modifiers::ALT),
            (&state.shift_box, Modifiers::SHIFT),
        ] {
            box_.setState(if selection.modifiers.contains(flag) {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        }
        if let Some(index) = KEY_CHOICES
            .iter()
            .position(|(_, code)| *code == selection.code)
        {
            state
                .key_popup
                .selectItemAtIndex(isize::try_from(index).unwrap_or(0));
        }
    }

    /// Loads the selected action's current binding into every control.
    pub(super) fn refresh(&self) {
        let action = self.selected_action();
        let current = super::super::state::effective_selection(&self.ivars().store, action);
        self.write_controls(current);
        let message = current.map_or_else(|| "No shortcut assigned".to_owned(), describe);
        self.ivars()
            .status
            .setStringValue(&NSString::from_str(&message));
    }

    fn commit_save(&self) {
        let action = self.selected_action();
        let candidate = self.read_controls();
        let state = self.ivars();
        match super::super::state::write_hotkey(&state.store, action, candidate) {
            Ok(binding) => {
                state.status.setStringValue(&NSString::from_str(&format!(
                    "Saved: {}",
                    binding.describe()
                )));
            }
            Err(error) => state
                .status
                .setStringValue(&NSString::from_str(&error.to_string())),
        }
    }

    fn commit_clear(&self) {
        let action = self.selected_action();
        let state = self.ivars();
        match super::super::state::clear_hotkey(&state.store, action) {
            Ok(()) => self.refresh(),
            Err(HotkeyWriteError::SummonCannotBeCleared) => state.status.setStringValue(
                &NSString::from_str(&HotkeyWriteError::SummonCannotBeCleared.to_string()),
            ),
            Err(error) => state
                .status
                .setStringValue(&NSString::from_str(&error.to_string())),
        }
    }
}

fn describe(selection: HotkeySelection) -> String {
    HotkeySelection::validate(selection).map_or_else(
        |error| error.to_string(),
        |binding| format!("Current: {}", binding.describe()),
    )
}
