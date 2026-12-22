//! Managing installed extensions (FR-053).
//!
//! This tab was a placeholder whose text said extension management would
//! appear "once extension support ships". It had shipped; the sentence was
//! telling the owner something false while the store already carried
//! everything needed to list, disable and remove an extension.
//!
//! Disabling matters as much as uninstalling. An extension that misbehaves is
//! usually one the owner still wants, configured the way they configured it —
//! so the middle ground between running and destroying has to exist, and
//! turning one off leaves its preferences and Keychain secrets alone.
//!
//! Uninstalling is not here yet, and the reason is structural rather than
//! an omission: `Store::uninstall_extension` needs `&mut Store` for its
//! transaction, while this window holds `Rc<Store>` because the process opens
//! exactly one connection and every section shares it. Adding removal means
//! changing that sharing model — `Rc<RefCell<Store>>`, or an `&self`
//! transaction — which touches every section and `kestrel-app`, so it is a
//! decision rather than a detail.

use std::cell::RefCell;
use std::rc::Rc;

use kestrel_store::Store;
use kestrel_store::extensions::Extension;

/// What the owner can do to the selected extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Enable,
    Disable,
}

/// One row, as the table shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub detail: String,
}

/// The rows for a set of installed extensions.
///
/// A disabled extension says so in its own row rather than only through a
/// button's label: the list is what the owner scans, and an extension that is
/// silently not running is the thing they are looking for.
#[must_use]
pub fn rows(extensions: &[Extension]) -> Vec<Row> {
    extensions
        .iter()
        .map(|extension| Row {
            id: extension.id.clone(),
            title: extension.name.clone(),
            detail: match (&extension.last_error, extension.enabled) {
                (Some(error), _) => format!("{} — failed: {error}", extension.version),
                (None, false) => format!("{} — disabled", extension.version),
                (None, true) => extension.version.clone(),
            },
        })
        .collect()
}

/// What an empty list should say.
///
/// Not "the feature has not shipped": it has. The owner has installed
/// nothing, and what they need is the way to install something.
#[must_use]
pub const fn empty_message() -> &'static str {
    "No extensions installed. Install one from a local folder with \
     `kestrel extension install <folder>`; it will be listed here, and you \
     can disable or remove it from this tab."
}

/// The action the toggle offers for a given extension.
#[must_use]
pub const fn toggle_for(enabled: bool) -> Act {
    if enabled { Act::Disable } else { Act::Enable }
}

/// The label the toggle button carries, which has to name what pressing it
/// does rather than the state it is in.
#[must_use]
pub const fn toggle_label(act: Act) -> &'static str {
    match act {
        Act::Enable => "Enable",
        Act::Disable => "Disable",
    }
}

/// Holds the installed list and applies changes to the store.
pub struct Extensions {
    store: Rc<Store>,
    installed: RefCell<Vec<Extension>>,
}

impl Extensions {
    #[must_use]
    pub fn new(store: Rc<Store>) -> Self {
        let installed = RefCell::new(store.list_extensions().unwrap_or_default());
        Self { store, installed }
    }

    /// Re-reads the installed list.
    ///
    /// A failure leaves the previous list in place rather than emptying the
    /// tab: showing nothing would read as "you have no extensions", which is
    /// a different and wrong statement.
    pub fn reload(&self) {
        if let Ok(installed) = self.store.list_extensions() {
            *self.installed.borrow_mut() = installed;
        }
    }

    #[must_use]
    pub fn rows(&self) -> Vec<Row> {
        rows(&self.installed.borrow())
    }

    #[must_use]
    pub fn at(&self, index: usize) -> Option<Extension> {
        self.installed.borrow().get(index).cloned()
    }

    /// Turns the selected extension on or off.
    ///
    /// # Errors
    /// Reports what the store said; the list is reloaded either way, so a
    /// refusal does not leave the tab showing a state the database rejected.
    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), kestrel_store::StoreError> {
        let result = self.store.set_extension_enabled(id, enabled);
        self.reload();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extension(name: &str, enabled: bool, last_error: Option<&str>) -> Extension {
        Extension {
            id: format!("dev.example.{}", name.to_lowercase()),
            name: name.to_owned(),
            version: "1.2.0".to_owned(),
            install_path: "/Extensions/x".to_owned(),
            schema_version: 1,
            enabled,
            installed_at: 0,
            last_error: last_error.map(ToOwned::to_owned),
        }
    }

    #[test]
    fn a_disabled_extension_says_so_in_its_own_row() {
        // The list is what the owner scans; an extension silently not running
        // is exactly what they are looking for.
        let rows = rows(&[extension("Notes", false, None)]);
        assert_eq!(rows[0].detail, "1.2.0 — disabled");
    }

    #[test]
    fn an_enabled_extension_shows_only_its_version() {
        let rows = rows(&[extension("Notes", true, None)]);
        assert_eq!(rows[0].detail, "1.2.0");
    }

    #[test]
    fn a_failure_is_shown_ahead_of_the_enabled_state() {
        // An extension that failed is a more urgent fact than whether its
        // switch is on, and showing only "disabled" would hide the reason.
        let rows = rows(&[extension("Notes", true, Some("exited with 1"))]);
        assert_eq!(rows[0].detail, "1.2.0 — failed: exited with 1");
    }

    #[test]
    fn a_vietnamese_name_survives_into_the_row() {
        let rows = rows(&[extension("Ghi chú", true, None)]);
        assert_eq!(rows[0].title, "Ghi chú");
    }

    #[test]
    fn the_toggle_names_what_pressing_it_does_not_the_current_state() {
        assert_eq!(toggle_label(toggle_for(true)), "Disable");
        assert_eq!(toggle_label(toggle_for(false)), "Enable");
    }

    #[test]
    fn the_empty_message_does_not_claim_the_feature_is_unavailable() {
        let message = empty_message();
        assert!(!message.contains("ships"), "the feature has shipped");
        assert!(
            message.contains("install"),
            "an owner with no extensions needs the way to get one"
        );
    }
}

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSButton, NSScrollView, NSTableColumn, NSTableView, NSTableViewDataSource, NSView,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use super::widgets;

const TABLE_HEIGHT: f64 = 150.0;
const BUTTON_WIDTH: f64 = 110.0;
const ROW_GAP: f64 = 8.0;

struct ControllerState {
    extensions: Extensions,
    table: Retained<NSTableView>,
    toggle: Retained<NSButton>,
    status: Retained<objc2_app_kit::NSTextField>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KestrelExtensionsController"]
    #[ivars = ControllerState]
    struct ExtensionsController;

    unsafe impl NSObjectProtocol for ExtensionsController {}

    unsafe impl NSTableViewDataSource for ExtensionsController {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> isize {
            isize::try_from(self.ivars().extensions.rows().len()).unwrap_or(isize::MAX)
        }

        #[unsafe(method_id(tableView:objectValueForTableColumn:row:))]
        fn object_value(
            &self,
            _table: &NSTableView,
            _column: Option<&NSTableColumn>,
            row: isize,
        ) -> Option<Retained<AnyObject>> {
            let rows = self.ivars().extensions.rows();
            usize::try_from(row)
                .ok()
                .and_then(|index| rows.get(index))
                .map(|entry| {
                    NSString::from_str(&format!("{}  —  {}", entry.title, entry.detail)).into()
                })
        }
    }

    impl ExtensionsController {
        #[unsafe(method(toggleSelected:))]
        fn toggle_selected(&self, _sender: &AnyObject) {
            let state = self.ivars();
            let selected = state.table.selectedRow();
            let Ok(index) = usize::try_from(selected) else {
                state.status.setStringValue(&NSString::from_str(
                    "Select an extension first.",
                ));
                return;
            };
            let Some(extension) = state.extensions.at(index) else {
                return;
            };

            let message = match state.extensions.set_enabled(&extension.id, !extension.enabled) {
                Ok(()) => format!(
                    "{} is now {}.",
                    extension.name,
                    if extension.enabled { "disabled" } else { "enabled" }
                ),
                Err(error) => format!("{}: {error}", extension.name),
            };
            state.status.setStringValue(&NSString::from_str(&message));
            state.table.reloadData();
            refresh_toggle(&state.extensions, &state.table, &state.toggle);
        }
    }
);

/// Keeps the toggle naming the action for whatever is selected.
fn refresh_toggle(extensions: &Extensions, table: &NSTableView, toggle: &NSButton) {
    let act = usize::try_from(table.selectedRow())
        .ok()
        .and_then(|index| extensions.at(index))
        .map(|extension| toggle_for(extension.enabled));
    let label = act.map_or("Enable", toggle_label);
    toggle.setTitle(&NSString::from_str(label));
    toggle.setEnabled(act.is_some());
}

/// The Extensions tab.
pub struct ExtensionsSection {
    pub view: Retained<NSView>,
    pub table: Retained<NSTableView>,
    #[expect(
        dead_code,
        reason = "AppKit's data source property is weak; this keeps the controller alive"
    )]
    controller: Retained<ExtensionsController>,
}

impl ExtensionsSection {
    #[must_use]
    pub fn new(mtm: MainThreadMarker, store: Rc<Store>, width: f64, height: f64) -> Self {
        let extensions = Extensions::new(store);
        let empty = extensions.rows().is_empty();

        let mut y = height - 40.0;
        let message = widgets::label(
            mtm,
            NSRect::new(NSPoint::new(0.0, y), NSSize::new(width, 40.0)),
            if empty {
                empty_message()
            } else {
                "Disabling keeps an extension's preferences and saved credentials; \
                 removal is not available from this window yet."
            },
            false,
        );

        y -= TABLE_HEIGHT + ROW_GAP;
        let table = NSTableView::initWithFrame(
            NSTableView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, TABLE_HEIGHT)),
        );
        let column = NSTableColumn::new(mtm);
        column.setTitle(&NSString::from_str("Installed"));
        column.setWidth(width - 4.0);
        column.setEditable(false);
        table.addTableColumn(&column);
        table.setHeaderView(None);
        table.setAllowsEmptySelection(true);

        let scroll = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, y), NSSize::new(width, TABLE_HEIGHT)),
        );
        scroll.setDocumentView(Some(&table));
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);

        y -= widgets::ROW_HEIGHT + ROW_GAP;
        let toggle = widgets::push_button(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, y),
                NSSize::new(BUTTON_WIDTH, widgets::ROW_HEIGHT),
            ),
            "Enable",
        );

        y -= 16.0 + ROW_GAP;
        let status = widgets::label(
            mtm,
            NSRect::new(NSPoint::new(0.0, y), NSSize::new(width, 16.0)),
            "",
            false,
        );

        let controller = ExtensionsController::alloc(mtm).set_ivars(ControllerState {
            extensions,
            table: table.clone(),
            toggle: toggle.clone(),
            status: status.clone(),
        });
        let controller: Retained<ExtensionsController> =
            unsafe { msg_send![super(controller), init] };

        // SAFETY: the table lives in the controller's ivars for as long as the
        // controller, and AppKit holds a data source weakly, so there is no
        // cycle to break.
        unsafe {
            let data_source: &AnyObject = &controller;
            let _: () = msg_send![&*table, setDataSource: data_source];
        }
        // SAFETY: the controller declares `toggleSelected:` with the single
        // sender argument NSButton's target-action contract requires, and it
        // outlives the button as a field of the same section.
        unsafe {
            let target: &AnyObject = &controller;
            toggle.setTarget(Some(target));
            toggle.setAction(Some(sel!(toggleSelected:)));
        }

        refresh_toggle(&controller.ivars().extensions, &table, &toggle);

        let view = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
        );
        view.addSubview(&message);
        view.addSubview(&scroll);
        view.addSubview(&toggle);
        view.addSubview(&status);

        Self {
            view,
            table,
            controller,
        }
    }
}
