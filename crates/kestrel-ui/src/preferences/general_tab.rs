//! The General tab: Kestrel's own appearance and how many results the list
//! shows per query (FR-053). Both read on demand when Apply is pressed,
//! consistent with how a changed hotkey or exclusion list here takes effect
//! at next launch rather than live — kestrel-app owns the running panel and
//! result list this crate cannot reach into from here.

use std::rc::Rc;

use kestrel_platform::login_item::{self, RegistrationStatus};
use kestrel_store::Store;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSButton, NSControlStateValueOff, NSControlStateValueOn, NSPopUpButton, NSTextField, NSView,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};

use super::state::{self, AppearanceMode, ResultLimit};
use super::widgets;

const ROW_GAP: f64 = 8.0;

struct ControllerState {
    store: Rc<Store>,
    appearance_popup: Retained<NSPopUpButton>,
    result_limit_popup: Retained<NSPopUpButton>,
    login_checkbox: Retained<NSButton>,
    status: Retained<NSTextField>,
}

/// Whether the box should be ticked for a given registration status.
///
/// Only `Enabled` counts. `RequiresApproval` means macOS is waiting for the
/// owner to allow it in System Settings, so showing it as on would claim
/// something that has not happened yet.
#[must_use]
pub const fn starts_at_login(status: &RegistrationStatus) -> bool {
    matches!(status, RegistrationStatus::Enabled)
}

/// What to tell the owner after asking macOS to change the setting.
///
/// A registration that needs approval is not a failure and not a success:
/// the switch is set and macOS will ask. Saying "saved" would be wrong and
/// saying "failed" would be worse.
#[must_use]
pub fn login_message(wanted: bool, now: &RegistrationStatus) -> &'static str {
    match (wanted, now) {
        (true, RegistrationStatus::Enabled) => "starts at login",
        (true, RegistrationStatus::RequiresApproval) => {
            "allow Kestrel in System Settings > General > Login Items"
        }
        (true, _) => "could not be set to start at login",
        (false, RegistrationStatus::Enabled) => "could not be stopped from starting at login",
        (false, _) => "does not start at login",
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KestrelGeneralTabController"]
    #[ivars = ControllerState]
    struct GeneralTabController;

    unsafe impl NSObjectProtocol for GeneralTabController {}

    impl GeneralTabController {
        #[unsafe(method(applyGeneral:))]
        fn apply(&self, _sender: &AnyObject) {
            self.commit();
        }
    }
);

impl GeneralTabController {
    fn commit(&self) {
        let state = self.ivars();
        let appearance_index =
            usize::try_from(state.appearance_popup.indexOfSelectedItem()).unwrap_or(0);
        let mode = AppearanceMode::ALL
            .get(appearance_index)
            .copied()
            .unwrap_or_default();

        let limit_index = state.result_limit_popup.indexOfSelectedItem();
        let limit =
            u8::try_from(limit_index + 1).map_or(ResultLimit::DEFAULT, ResultLimit::clamped);

        // Asked for before the status is read back, because the answer to
        // "did it take?" is the status afterwards, not what was requested.
        let wanted = state.login_checkbox.state() == NSControlStateValueOn;
        let _ = if wanted {
            login_item::register()
        } else {
            login_item::unregister()
        };
        let login = login_message(wanted, &login_item::status());

        let result = state::write_appearance(&state.store, mode)
            .and_then(|()| state::write_result_limit(&state.store, limit));
        let message = match result {
            Ok(()) => format!(
                "Saved: {} appearance, {} results, {login}",
                mode.label(),
                limit.get()
            ),
            Err(error) => error.to_string(),
        };
        state
            .status
            .setStringValue(&objc2_foundation::NSString::from_str(&message));
    }
}

/// The start-at-login box, ticked to match what macOS currently reports.
///
/// FR-059 says Kestrel starts at login "when the user enables that option".
/// Until this existed there was no option to enable: the platform call was
/// written and nothing in the application reached it.
fn login_box(mtm: MainThreadMarker, y: f64, width: f64) -> Retained<NSButton> {
    let box_ = widgets::checkbox(
        mtm,
        NSRect::new(
            NSPoint::new(0.0, y),
            NSSize::new(width, widgets::ROW_HEIGHT),
        ),
        "Start Kestrel at login",
    );
    box_.setState(if starts_at_login(&login_item::status()) {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
    box_
}

pub struct GeneralSection {
    pub view: Retained<NSView>,
    pub appearance_popup: Retained<NSPopUpButton>,
    pub result_limit_popup: Retained<NSPopUpButton>,
    pub login_checkbox: Retained<NSButton>,
    #[expect(
        dead_code,
        reason = "AppKit's target/action properties are weak; this keeps the controller alive"
    )]
    controller: Retained<GeneralTabController>,
}

impl GeneralSection {
    #[must_use]
    pub fn new(mtm: MainThreadMarker, store: Rc<Store>, width: f64) -> Self {
        let mut y = 0.0;

        let appearance_labels: Vec<&str> = AppearanceMode::ALL.iter().map(|m| m.label()).collect();
        let appearance_popup = widgets::popup(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, y),
                NSSize::new(width, widgets::ROW_HEIGHT),
            ),
            &appearance_labels,
        );
        let current_appearance = state::read_appearance(&store);
        if let Some(index) = AppearanceMode::ALL
            .iter()
            .position(|m| *m == current_appearance)
        {
            appearance_popup.selectItemAtIndex(isize::try_from(index).unwrap_or(0));
        }
        y += widgets::ROW_HEIGHT + ROW_GAP;

        let limit_labels: Vec<String> = (1..=ResultLimit::MAX).map(|n| n.to_string()).collect();
        let limit_label_refs: Vec<&str> = limit_labels.iter().map(String::as_str).collect();
        let result_limit_popup = widgets::popup(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, y),
                NSSize::new(width, widgets::ROW_HEIGHT),
            ),
            &limit_label_refs,
        );
        let current_limit = state::read_result_limit(&store).get();
        result_limit_popup.selectItemAtIndex(isize::from(current_limit) - 1);
        y += widgets::ROW_HEIGHT + ROW_GAP;

        let login_checkbox = login_box(mtm, y, width);
        y += widgets::ROW_HEIGHT + ROW_GAP;

        let status = widgets::label(
            mtm,
            NSRect::new(NSPoint::new(0.0, y), NSSize::new(width, 14.0)),
            "",
            false,
        );
        y += 14.0 + ROW_GAP;

        let appearance_title = widgets::label(
            mtm,
            NSRect::new(NSPoint::new(0.0, y), NSSize::new(width, 16.0)),
            "Appearance and Result Limit",
            true,
        );
        let section_height = y + 16.0;

        let container = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, section_height)),
        );
        for view in [&*appearance_title, &*status] {
            container.addSubview(view);
        }
        container.addSubview(&login_checkbox);
        container.addSubview(&result_limit_popup);
        container.addSubview(&appearance_popup);

        let controller = GeneralTabController::alloc(mtm).set_ivars(ControllerState {
            store,
            appearance_popup: appearance_popup.clone(),
            result_limit_popup: result_limit_popup.clone(),
            login_checkbox: login_checkbox.clone(),
            status: status.clone(),
        });
        let controller: Retained<GeneralTabController> =
            unsafe { msg_send![super(controller), init] };

        // SAFETY: `GeneralTabController` declares `applyGeneral:` with the
        // single `(sender:)` signature `NSControl`'s target-action contract
        // requires, and `controller` outlives `apply_button` as a field of
        // the same `GeneralSection`.
        unsafe {
            let target: &AnyObject = &controller;
            // Every control commits on change. macOS settings take effect
            // as you set them; an Apply button is a Windows dialog idea,
            // and it also lets the panel disagree with the database for as
            // long as the owner leaves the window open.
            appearance_popup.setTarget(Some(target));
            appearance_popup.setAction(Some(sel!(applyGeneral:)));
            result_limit_popup.setTarget(Some(target));
            result_limit_popup.setAction(Some(sel!(applyGeneral:)));
            login_checkbox.setTarget(Some(target));
            login_checkbox.setAction(Some(sel!(applyGeneral:)));
        }

        Self {
            view: container,
            appearance_popup,
            result_limit_popup,
            login_checkbox,
            controller,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_enabled_registration_shows_the_box_as_ticked() {
        assert!(starts_at_login(&RegistrationStatus::Enabled));
        for other in [
            RegistrationStatus::NotRegistered,
            RegistrationStatus::NotFound,
            RegistrationStatus::Unknown(7),
        ] {
            assert!(!starts_at_login(&other), "{other:?} is not enabled");
        }
    }

    #[test]
    fn awaiting_approval_is_not_shown_as_already_on() {
        // macOS is still waiting for the owner to allow it. A ticked box
        // would claim something that has not happened.
        assert!(!starts_at_login(&RegistrationStatus::RequiresApproval));
    }

    #[test]
    fn awaiting_approval_says_where_to_go_rather_than_claiming_success() {
        let message = login_message(true, &RegistrationStatus::RequiresApproval);
        assert!(message.contains("System Settings"));
        assert!(!message.contains("starts at login"));
    }

    #[test]
    fn a_request_that_did_not_take_is_not_reported_as_saved() {
        assert_eq!(
            login_message(true, &RegistrationStatus::NotRegistered),
            "could not be set to start at login"
        );
        assert_eq!(
            login_message(false, &RegistrationStatus::Enabled),
            "could not be stopped from starting at login"
        );
    }

    #[test]
    fn the_ordinary_outcomes_read_plainly() {
        assert_eq!(
            login_message(true, &RegistrationStatus::Enabled),
            "starts at login"
        );
        assert_eq!(
            login_message(false, &RegistrationStatus::NotRegistered),
            "does not start at login"
        );
    }
}
