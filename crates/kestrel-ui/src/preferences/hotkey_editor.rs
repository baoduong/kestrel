//! The hotkey editor (FR-002, FR-037): one shared sub-view for the summon
//! hotkey and all sixteen layout hotkeys, rather than seventeen separate
//! editors. An action pop-up selects what is being edited; four checkboxes
//! and a key pop-up choose the combination; Save validates it, checks it
//! against every other Kestrel action already bound, and persists it; Clear
//! removes a layout's binding (the summon hotkey cannot be cleared, FR-002).
//!
//! Every control here is a standard `NSPopUpButton`/`NSButton`: arrow keys,
//! Space and Return already drive them exactly as System Settings' own
//! shortcut pickers work, so nothing here overrides key handling.

mod controller;

use std::rc::Rc;

use kestrel_store::Store;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadOnly, msg_send, sel};
use objc2_app_kit::{NSButton, NSPopUpButton, NSView};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};

use controller::{ControllerState, HotkeyEditorController};

use super::keys::KEY_CHOICES;
use super::state::HotkeyAction;
use super::widgets;

const ROW_GAP: f64 = 8.0;
const CHECKBOX_WIDTH: f64 = 90.0;
const BUTTON_WIDTH: f64 = 90.0;

/// The hotkey editor section: a title, the action pop-up, the four modifier
/// checkboxes and key pop-up, a status line, and Save/Clear buttons.
pub struct HotkeyEditorSection {
    pub view: Retained<NSView>,
    pub action_popup: Retained<NSPopUpButton>,
    pub command_box: Retained<NSButton>,
    pub control_box: Retained<NSButton>,
    pub option_box: Retained<NSButton>,
    pub shift_box: Retained<NSButton>,
    pub key_popup: Retained<NSPopUpButton>,
    pub save_button: Retained<NSButton>,
    pub clear_button: Retained<NSButton>,
    #[expect(
        dead_code,
        reason = "AppKit's target/action properties are weak; this keeps the controller alive"
    )]
    controller: Retained<HotkeyEditorController>,
}

/// The four modifier checkboxes, laid out left to right starting at `y`.
fn modifier_checkboxes(mtm: MainThreadMarker, y: f64) -> [Retained<NSButton>; 4] {
    let titles = ["Command", "Control", "Option", "Shift"];
    let mut boxes = Vec::with_capacity(titles.len());
    for (index, title) in titles.into_iter().enumerate() {
        let x = f64::from(u32::try_from(index).unwrap_or(0)) * CHECKBOX_WIDTH;
        boxes.push(widgets::checkbox(
            mtm,
            NSRect::new(
                NSPoint::new(x, y),
                NSSize::new(CHECKBOX_WIDTH, widgets::ROW_HEIGHT),
            ),
            title,
        ));
    }
    boxes
        .try_into()
        .unwrap_or_else(|_| unreachable!("exactly four titles were given"))
}

/// Wires Save, Clear and the action pop-up to `controller`, in one place so
/// every selector name and its `(sender:)` safety contract are checked
/// together rather than scattered across the constructor.
///
/// # Safety
/// `controller` must declare `actionChanged:`, `saveShortcut:` and
/// `clearShortcut:`, each with the single `(sender:)` signature
/// `NSControl`'s target-action contract requires, and must outlive every
/// control wired here.
unsafe fn wire_actions(
    controller: &Retained<HotkeyEditorController>,
    action_popup: &NSPopUpButton,
    save_button: &NSButton,
    clear_button: &NSButton,
) {
    let target: &AnyObject = controller;
    // SAFETY: the caller's contract, documented above, is this function's.
    unsafe {
        action_popup.setTarget(Some(target));
        action_popup.setAction(Some(sel!(actionChanged:)));
        save_button.setTarget(Some(target));
        save_button.setAction(Some(sel!(saveShortcut:)));
        clear_button.setTarget(Some(target));
        clear_button.setAction(Some(sel!(clearShortcut:)));
    }
}

impl HotkeyEditorSection {
    #[must_use]
    pub fn new(mtm: MainThreadMarker, store: Rc<Store>, width: f64) -> Self {
        let actions: Vec<HotkeyAction> = HotkeyAction::all().collect();
        let labels: Vec<&str> = actions.iter().map(|action| action.label()).collect();

        let mut y = 0.0;
        let action_popup = widgets::popup(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, y),
                NSSize::new(width, widgets::ROW_HEIGHT),
            ),
            &labels,
        );
        y += widgets::ROW_HEIGHT + ROW_GAP;

        let [command_box, control_box, option_box, shift_box] = modifier_checkboxes(mtm, y);
        y += widgets::ROW_HEIGHT + ROW_GAP;

        let key_labels: Vec<&str> = KEY_CHOICES.iter().map(|(label, _)| *label).collect();
        let key_popup = widgets::popup(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, y),
                NSSize::new(width, widgets::ROW_HEIGHT),
            ),
            &key_labels,
        );
        y += widgets::ROW_HEIGHT + ROW_GAP;

        let save_button = widgets::push_button(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, y),
                NSSize::new(BUTTON_WIDTH, widgets::ROW_HEIGHT),
            ),
            "Save Shortcut",
        );
        let clear_button = widgets::push_button(
            mtm,
            NSRect::new(
                NSPoint::new(BUTTON_WIDTH + ROW_GAP, y),
                NSSize::new(BUTTON_WIDTH, widgets::ROW_HEIGHT),
            ),
            "Clear Shortcut",
        );
        y += widgets::ROW_HEIGHT + ROW_GAP;

        let status = widgets::label(
            mtm,
            NSRect::new(NSPoint::new(0.0, y), NSSize::new(width, 14.0)),
            "",
            false,
        );
        y += 14.0 + ROW_GAP;

        let title = widgets::label(
            mtm,
            NSRect::new(NSPoint::new(0.0, y), NSSize::new(width, 16.0)),
            "Global and Layout Hotkeys",
            true,
        );
        let section_height = y + 16.0;

        let container = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, section_height)),
        );
        container.addSubview(&title);
        container.addSubview(&action_popup);
        for checkbox in [&command_box, &control_box, &option_box, &shift_box] {
            container.addSubview(checkbox);
        }
        container.addSubview(&key_popup);
        container.addSubview(&save_button);
        container.addSubview(&clear_button);
        container.addSubview(&status);

        let controller = HotkeyEditorController::alloc(mtm).set_ivars(ControllerState {
            store,
            actions,
            action_popup: action_popup.clone(),
            command_box: command_box.clone(),
            control_box: control_box.clone(),
            option_box: option_box.clone(),
            shift_box: shift_box.clone(),
            key_popup: key_popup.clone(),
            status: status.clone(),
        });
        let controller: Retained<HotkeyEditorController> =
            unsafe { msg_send![super(controller), init] };

        // SAFETY: `HotkeyEditorController` declares all three selectors
        // `wire_actions` requires, and `controller` outlives every control
        // here as a field of the same `HotkeyEditorSection`.
        unsafe { wire_actions(&controller, &action_popup, &save_button, &clear_button) };
        controller.refresh();

        Self {
            view: container,
            action_popup,
            command_box,
            control_box,
            option_box,
            shift_box,
            key_popup,
            save_button,
            clear_button,
            controller,
        }
    }
}
