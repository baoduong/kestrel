//! The snippet-expansion toggle half of the Snippets tab (FR-032). The
//! exclusion list half is a [`super::list_editor::ListSection`] built
//! alongside this one; both share the tab, this one owns only the single
//! on/off switch and its own Apply button.

use std::rc::Rc;

use kestrel_store::Store;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSButton, NSControlStateValueOn, NSTextField, NSView};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use super::widgets;

const ROW_GAP: f64 = 8.0;

struct ControllerState {
    store: Rc<Store>,
    checkbox: Retained<NSButton>,
    status: Retained<NSTextField>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KestrelSnippetsTabController"]
    #[ivars = ControllerState]
    struct SnippetsTabController;

    unsafe impl NSObjectProtocol for SnippetsTabController {}

    impl SnippetsTabController {
        #[unsafe(method(applyExpansionToggle:))]
        fn apply(&self, _sender: &AnyObject) {
            self.commit();
        }
    }
);

impl SnippetsTabController {
    fn commit(&self) {
        let state = self.ivars();
        let enabled = state.checkbox.state() == NSControlStateValueOn;
        let message = match state.store.set_expansion_enabled(enabled) {
            Ok(()) => {
                if enabled {
                    "Saved: snippet expansion enabled".to_owned()
                } else {
                    "Saved: snippet expansion disabled".to_owned()
                }
            }
            Err(error) => error.to_string(),
        };
        state.status.setStringValue(&NSString::from_str(&message));
    }
}

pub struct SnippetsToggleSection {
    pub view: Retained<NSView>,
    pub checkbox: Retained<NSButton>,
    pub apply_button: Retained<NSButton>,
    #[expect(
        dead_code,
        reason = "AppKit's target/action properties are weak; this keeps the controller alive"
    )]
    controller: Retained<SnippetsTabController>,
}

impl SnippetsToggleSection {
    #[must_use]
    pub fn new(mtm: MainThreadMarker, store: Rc<Store>, width: f64) -> Self {
        let mut y = 0.0;

        let checkbox = widgets::checkbox(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, y),
                NSSize::new(width, widgets::ROW_HEIGHT),
            ),
            "Enable Snippet Expansion",
        );
        checkbox.setState(if store.expansion_enabled().unwrap_or(true) {
            NSControlStateValueOn
        } else {
            objc2_app_kit::NSControlStateValueOff
        });
        y += widgets::ROW_HEIGHT + ROW_GAP;

        let apply_button = widgets::push_button(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, y),
                NSSize::new(100.0, widgets::ROW_HEIGHT),
            ),
            "Apply",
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
            "Keyword Expansion",
            true,
        );
        let section_height = y + 16.0;

        let container = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, section_height)),
        );
        container.addSubview(&title);
        container.addSubview(&status);
        container.addSubview(&checkbox);
        container.addSubview(&apply_button);

        let controller = SnippetsTabController::alloc(mtm).set_ivars(ControllerState {
            store,
            checkbox: checkbox.clone(),
            status: status.clone(),
        });
        let controller: Retained<SnippetsTabController> =
            unsafe { msg_send![super(controller), init] };

        // SAFETY: `SnippetsTabController` declares `applyExpansionToggle:`
        // with the single `(sender:)` signature `NSControl`'s target-action
        // contract requires, and `controller` outlives `apply_button` as a
        // field of the same `SnippetsToggleSection`.
        unsafe {
            let target: &AnyObject = &controller;
            apply_button.setTarget(Some(target));
            apply_button.setAction(Some(sel!(applyExpansionToggle:)));
        }

        Self {
            view: container,
            checkbox,
            apply_button,
            controller,
        }
    }
}
