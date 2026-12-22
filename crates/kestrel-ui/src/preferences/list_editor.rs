//! A keyboard-navigable editor for a bounded list of free-text entries:
//! excluded applications, excluded folders, and snippet-expansion
//! exclusions (FR-014, FR-032) all share this one widget.
//!
//! `NSTableView` earns its complexity here, unlike `results.rs`'s fixed
//! eight rows: an owner can accumulate an arbitrary number of exclusions
//! over years of use, and this is the one list in the window that can
//! plausibly need to scroll. Arrow-key row selection and Tab/Return
//! activation on the Add and Remove buttons are standard `NSTableView` and
//! `NSButton` behaviour; nothing here overrides key handling.
//!
//! Persists immediately on every Add or Remove, through the same
//! `kestrel-store` preference the section was constructed for, so there is
//! no separate "unsaved changes" state to track or lose.

use std::cell::RefCell;
use std::rc::Rc;

use kestrel_store::Store;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSButton, NSScrollView, NSTableColumn, NSTableView, NSTableViewDataSource, NSTextField, NSView,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use super::state::StringListKind;
use super::widgets;

const FIELD_WIDTH_FRACTION: f64 = 0.62;
const BUTTON_WIDTH: f64 = 90.0;
const TABLE_HEIGHT: f64 = 110.0;
const ROW_GAP: f64 = 8.0;

struct ControllerState {
    store: Rc<Store>,
    kind: StringListKind,
    entries: RefCell<Vec<String>>,
    table: Retained<NSTableView>,
    entry_field: Retained<NSTextField>,
    status: Retained<NSTextField>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KestrelListController"]
    #[ivars = ControllerState]
    struct ListController;

    unsafe impl NSObjectProtocol for ListController {}

    unsafe impl NSTableViewDataSource for ListController {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table_view: &NSTableView) -> isize {
            isize::try_from(self.ivars().entries.borrow().len()).unwrap_or(isize::MAX)
        }

        #[unsafe(method_id(tableView:objectValueForTableColumn:row:))]
        fn object_value(
            &self,
            _table_view: &NSTableView,
            _column: Option<&NSTableColumn>,
            row: isize,
        ) -> Option<Retained<AnyObject>> {
            let entries = self.ivars().entries.borrow();
            usize::try_from(row)
                .ok()
                .and_then(|index| entries.get(index))
                .map(|text| NSString::from_str(text).into())
        }
    }

    impl ListController {
        #[unsafe(method(addEntry:))]
        fn add_entry(&self, _sender: &AnyObject) {
            self.commit_add();
        }

        #[unsafe(method(removeEntry:))]
        fn remove_entry(&self, _sender: &AnyObject) {
            self.commit_remove();
        }
    }
);

impl ListController {
    fn commit_add(&self) {
        let state = self.ivars();
        let typed = state.entry_field.stringValue().to_string();
        match state.kind.validate(&typed) {
            Ok(normalized) => {
                state.entries.borrow_mut().push(normalized);
                self.persist();
                state.entry_field.setStringValue(&NSString::from_str(""));
                state.status.setStringValue(&NSString::from_str(""));
                state.table.reloadData();
            }
            Err(message) => state.status.setStringValue(&NSString::from_str(message)),
        }
    }

    fn commit_remove(&self) {
        let state = self.ivars();
        let selected = state.table.selectedRow();
        let Ok(index) = usize::try_from(selected) else {
            state
                .status
                .setStringValue(&NSString::from_str("select an entry to remove first"));
            return;
        };
        if index >= state.entries.borrow().len() {
            return;
        }
        state.entries.borrow_mut().remove(index);
        self.persist();
        state.status.setStringValue(&NSString::from_str(""));
        state.table.reloadData();
    }

    fn persist(&self) {
        let state = self.ivars();
        if let Err(error) =
            super::state::write_string_list(&state.store, state.kind, &state.entries.borrow())
        {
            state
                .status
                .setStringValue(&NSString::from_str(&error.to_string()));
        }
    }
}

/// One exclusion-list section: a title, a scrolling table of entries, an
/// entry field, Add and Remove buttons, and a status line for validation
/// errors. Returned as a plain view plus the ordered controls within it, so
/// the window that lays out every section can chain them into its own key
/// view loop (constitution Principle III: an order nothing sets is an order
/// nothing guarantees).
pub struct ListSection {
    pub view: Retained<NSView>,
    pub table: Retained<NSTableView>,
    pub entry_field: Retained<NSTextField>,
    pub add_button: Retained<NSButton>,
    pub remove_button: Retained<NSButton>,
    #[expect(
        dead_code,
        reason = "AppKit's data source property is weak; this keeps the controller alive"
    )]
    controller: Retained<ListController>,
}

impl ListSection {
    #[must_use]
    pub fn new(mtm: MainThreadMarker, store: Rc<Store>, kind: StringListKind, width: f64) -> Self {
        let mut y = 0.0;

        let field_width = width * FIELD_WIDTH_FRACTION;
        let entry_field = widgets::text_field(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, y),
                NSSize::new(field_width, widgets::ROW_HEIGHT),
            ),
            kind.placeholder(),
        );
        let add_button = widgets::push_button(
            mtm,
            NSRect::new(
                NSPoint::new(field_width + ROW_GAP, y),
                NSSize::new(BUTTON_WIDTH, widgets::ROW_HEIGHT),
            ),
            "Add",
        );
        let remove_button = widgets::push_button(
            mtm,
            NSRect::new(
                NSPoint::new(field_width + ROW_GAP * 2.0 + BUTTON_WIDTH, y),
                NSSize::new(BUTTON_WIDTH, widgets::ROW_HEIGHT),
            ),
            "Remove",
        );
        y += widgets::ROW_HEIGHT + ROW_GAP;

        let table = NSTableView::initWithFrame(
            NSTableView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, TABLE_HEIGHT)),
        );
        let column = NSTableColumn::new(mtm);
        column.setTitle(&NSString::from_str(kind.title()));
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
        y += TABLE_HEIGHT + ROW_GAP;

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
            kind.title(),
            true,
        );
        let section_height = y + 16.0;

        let container = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, section_height)),
        );
        for view in [&*title, &*status, &*entry_field] {
            container.addSubview(view);
        }
        container.addSubview(&add_button);
        container.addSubview(&remove_button);
        container.addSubview(&scroll);

        let entries = super::state::read_string_list(&store, kind);
        let controller = ListController::alloc(mtm).set_ivars(ControllerState {
            store,
            kind,
            entries: RefCell::new(entries),
            table: table.clone(),
            entry_field: entry_field.clone(),
            status: status.clone(),
        });
        let controller: Retained<ListController> = unsafe { msg_send![super(controller), init] };

        // SAFETY: `table` lives in `controller`'s own ivars for exactly as
        // long as `table` itself, and AppKit holds the data source weakly,
        // so there is no retain cycle to break.
        unsafe {
            let data_source: &AnyObject = &controller;
            let _: () = msg_send![&*table, setDataSource: data_source];
        }
        // SAFETY: `ListController` declares both selectors above with the
        // single `(sender:)` signature `NSButton`'s target-action contract
        // requires, and `controller` outlives both buttons as a field of
        // the same `ListSection`.
        unsafe {
            let target: &AnyObject = &controller;
            add_button.setTarget(Some(target));
            add_button.setAction(Some(sel!(addEntry:)));
            remove_button.setTarget(Some(target));
            remove_button.setAction(Some(sel!(removeEntry:)));
        }
        table.reloadData();

        Self {
            view: container,
            table,
            entry_field,
            add_button,
            remove_button,
            controller,
        }
    }
}
