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

use kestrel_platform::keychain;
use kestrel_store::Store;
use kestrel_store::extensions::Extension;

/// What the owner can do to the selected extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Enable,
    Disable,
}

/// What the confirmation asks before an uninstall.
///
/// Names the extension and what goes with it. An owner who only wanted it to
/// stop running wants Disable, so the prompt says so rather than letting them
/// discover the difference afterwards.
#[must_use]
pub fn uninstall_prompt(extension: &Extension) -> String {
    format!(
        "Remove {} and everything it stored, including its preferences and \
         any saved credentials? To stop it running without losing those, \
         disable it instead.",
        extension.name
    )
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

/// One configurable setting: which extension it belongs to, its id, and
/// whether its value belongs in the Keychain rather than the database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    pub extension_id: String,
    pub extension_name: String,
    pub preference_id: String,
    pub title: String,
    pub kind: kestrel_ext::manifest::Kind,
    /// What the manifest declares, shown when nothing has been saved yet so
    /// the owner edits the wording in force rather than a blank field.
    pub default: Option<String>,
}

impl Setting {
    /// Whether this value belongs in the Keychain rather than the database.
    #[must_use]
    pub fn is_secret(&self) -> bool {
        matches!(self.kind, kestrel_ext::manifest::Kind::Secret)
    }
}

impl Setting {
    /// What the popup shows. The extension's name leads because the owner
    /// is looking for the key belonging to a named extension, not for a bare
    /// preference id.
    #[must_use]
    pub fn label(&self) -> String {
        format!("{} — {}", self.extension_name, self.title)
    }
}

/// Every setting every installed extension declares, in list order.
///
/// Reading each manifest rather than the database because the manifest is
/// what declares a preference; the database only holds what has been set.
#[must_use]
pub fn settings(extensions: &[Extension]) -> Vec<Setting> {
    extensions
        .iter()
        .filter_map(|extension| {
            let root = std::path::Path::new(&extension.install_path);
            let text = std::fs::read_to_string(root.join("kestrel-extension.toml")).ok()?;
            let manifest = kestrel_ext::manifest::Manifest::parse(&text).ok()?;
            Some((extension, manifest))
        })
        .flat_map(|(extension, manifest)| {
            manifest
                .preferences
                .into_iter()
                .map(|preference| Setting {
                    extension_id: extension.id.clone(),
                    extension_name: extension.name.clone(),
                    preference_id: preference.id,
                    title: preference.title,
                    default: match &preference.default {
                        Some(kestrel_ext::manifest::DefaultValue::Text(text)) => Some(text.clone()),
                        Some(kestrel_ext::manifest::DefaultValue::Integer(n)) => {
                            Some(n.to_string())
                        }
                        Some(kestrel_ext::manifest::DefaultValue::Boolean(b)) => {
                            Some(b.to_string())
                        }
                        None => None,
                    },
                    kind: preference.kind,
                })
                .collect::<Vec<_>>()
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

/// What to say when the list could not be read.
///
/// Not "no extensions installed": that is a statement about the owner's
/// machine, and this is a statement about Kestrel's.
#[must_use]
pub const fn unreadable_message() -> &'static str {
    "Kestrel could not read its list of extensions. They may still be \
     installed; the database could not be opened."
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
    /// Whether the last read succeeded. An empty list means two different
    /// things — nothing installed, or nothing readable — and the tab has to
    /// say which, because "install one from a folder" is useless advice to
    /// someone whose database will not open.
    readable: std::cell::Cell<bool>,
}

impl Extensions {
    #[must_use]
    pub fn new(store: Rc<Store>) -> Self {
        let read = store.list_extensions();
        let readable = std::cell::Cell::new(read.is_ok());
        Self {
            store,
            installed: RefCell::new(read.unwrap_or_default()),
            readable,
        }
    }

    /// Whether the installed list could be read at all.
    #[must_use]
    pub fn readable(&self) -> bool {
        self.readable.get()
    }

    /// Re-reads the installed list.
    ///
    /// A failure leaves the previous list in place rather than emptying the
    /// tab: showing nothing would read as "you have no extensions", which is
    /// a different and wrong statement.
    pub fn reload(&self) {
        match self.store.list_extensions() {
            Ok(installed) => {
                *self.installed.borrow_mut() = installed;
                self.readable.set(true);
            }
            Err(_) => self.readable.set(false),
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

    /// Removes an extension and everything it stored.
    ///
    /// The Keychain sweep is injected rather than called directly so the
    /// decision logic stays testable without touching the real login
    /// keychain; `kestrel_platform::keychain::remove_all` is what the window
    /// passes.
    ///
    /// # Errors
    /// Reports what the store said. The list reloads either way, so a partial
    /// failure never leaves the tab showing something that is no longer true.
    pub fn uninstall(
        &self,
        id: &str,
        delete_items: &mut kestrel_store::extensions::DeleteKeychainItems<'_>,
    ) -> Result<(), kestrel_store::StoreError> {
        let result = self.store.uninstall_extension(id, delete_items);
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
    fn every_declared_setting_is_offered_and_a_secret_is_marked_as_one() {
        // The popup is the only place a value can be entered, so a
        // preference missing from this list is a preference nobody can set.
        let dir = tempfile::tempdir().expect("a temporary directory");
        std::fs::create_dir_all(dir.path().join("bin")).expect("bin/");
        std::fs::write(dir.path().join("bin/run"), "#!/bin/sh\nexit 0\n").expect("the script");
        std::fs::write(
            dir.path().join("kestrel-extension.toml"),
            "schema_version = 1\n\
             id = \"dev.example.ai\"\n\
             name = \"Dịch thuật\"\n\
             version = \"1.0.0\"\n\
             executable = \"bin/run\"\n\n\
             [[commands]]\n\
             id = \"go\"\n\
             title = \"Go\"\n\
             mode = \"action\"\n\n\
             [[preferences]]\n\
             id = \"api_key\"\n\
             title = \"API key\"\n\
             type = \"secret\"\n\
             required = true\n\n\
             [[preferences]]\n\
             id = \"model\"\n\
             title = \"Model\"\n\
             type = \"string\"\n",
        )
        .expect("the manifest");

        let mut extension = extension("Dịch thuật", true, None);
        extension.id = "dev.example.ai".to_owned();
        extension.install_path = dir.path().to_string_lossy().into_owned();

        let offered = settings(&[extension]);
        assert_eq!(
            offered.len(),
            2,
            "both declared preferences should be offered"
        );
        assert!(
            offered[0].is_secret(),
            "the API key belongs in the Keychain"
        );
        assert!(!offered[1].is_secret(), "the model does not");
        assert_eq!(
            offered[0].label(),
            "Dịch thuật — API key",
            "the owner looks for the extension's name, not the preference id"
        );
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
    fn the_uninstall_prompt_names_what_is_lost_and_offers_the_lesser_action() {
        let prompt = uninstall_prompt(&extension("Ghi chú", true, None));
        assert!(prompt.contains("Ghi chú"));
        assert!(prompt.contains("credentials"));
        assert!(
            prompt.contains("disable it instead"),
            "an owner who only wants it stopped should be told the lesser action exists"
        );
    }

    #[test]
    fn the_toggle_names_what_pressing_it_does_not_the_current_state() {
        assert_eq!(toggle_label(toggle_for(true)), "Disable");
        assert_eq!(toggle_label(toggle_for(false)), "Enable");
    }

    #[test]
    fn an_unreadable_list_is_not_reported_as_an_empty_one() {
        // Both end up showing no rows. One is a fact about the owner's
        // machine, the other about Kestrel's, and telling someone whose
        // database will not open to "install one from a folder" sends them
        // to fix the wrong thing.
        let empty = empty_message();
        let unreadable = unreadable_message();
        assert_ne!(empty, unreadable);
        assert!(
            !unreadable.contains("No extensions installed"),
            "an unreadable list must not claim the list is empty"
        );
        assert!(
            unreadable.contains("could not read"),
            "it has to say what actually happened"
        );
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
    remove: Retained<NSButton>,
    status: Retained<objc2_app_kit::NSTextField>,
    /// Every setting the installed extensions declare, in the popup's order.
    settings: RefCell<Vec<Setting>>,
    chooser: Retained<objc2_app_kit::NSPopUpButton>,
    value: Retained<objc2_app_kit::NSTextView>,
    /// The extension the owner has asked to remove, waiting for the separate
    /// confirm button. Cleared by anything else, so a stale arming cannot
    /// remove something the owner has since moved away from.
    armed: RefCell<Option<String>>,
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
        /// Loads the chosen setting's current value into the field.
        ///
        /// Without this the editor could set a value and never show one, so
        /// changing a long system prompt meant retyping it from nothing.
        /// A secret is the exception and stays blank: it is readable from
        /// the Keychain and putting it on screen to be edited is how it
        /// ends up read over a shoulder or in a screenshot.
        #[unsafe(method(settingChosen:))]
        fn setting_chosen(&self, _sender: &AnyObject) {
            let state = self.ivars();
            state.value.setString(&NSString::from_str(""));

            let settings = state.settings.borrow();
            let Some(setting) = usize::try_from(state.chooser.indexOfSelectedItem())
                .ok()
                .and_then(|index| settings.get(index))
            else {
                return;
            };

            if setting.is_secret() {
                let stored = keychain::read(&setting.extension_id, &setting.preference_id).is_ok();
                state.status.setStringValue(&NSString::from_str(if stored {
                    "Stored. Type a new value to replace it."
                } else {
                    "Not set."
                }));
                return;
            }

            let current = state
                .extensions
                .store
                .extension_preference_value(&setting.extension_id, &setting.preference_id)
                .ok()
                .flatten()
                .or_else(|| setting.default.clone())
                .unwrap_or_default();
            state.value.setString(&NSString::from_str(&current));
            state.status.setStringValue(&NSString::from_str(""));
        }

        /// Stores one value: a secret in the Keychain, anything else in the
        /// database, chosen from the manifest's declared type rather than
        /// from anything the owner has to get right.
        ///
        /// Until this existed the only way to set a preference was the CLI,
        /// and before that there was no way at all — `submit_secret` and
        /// `has_stored_value` sat here with no caller while an extension
        /// that needed an API key could never be told one.
        #[unsafe(method(saveSetting:))]
        fn save_setting(&self, _sender: &AnyObject) {
            let state = self.ivars();
            *state.armed.borrow_mut() = None;

            let settings = state.settings.borrow();
            let chosen = usize::try_from(state.chooser.indexOfSelectedItem())
                .ok()
                .and_then(|index| settings.get(index));
            let Some(setting) = chosen else {
                state
                    .status
                    .setStringValue(&NSString::from_str("No setting to save."));
                return;
            };

            let value = state.value.string().to_string();
            if value.is_empty() {
                state.status.setStringValue(&NSString::from_str(
                    "Type a value first. Clearing a setting is not the same as leaving it unset.",
                ));
                return;
            }

            let saved = if setting.is_secret() {
                keychain::store(&setting.extension_id, &setting.preference_id, &value)
                    .map_err(|error| error.to_string())
            } else {
                match crate::extension_install::preference_kind(&setting.kind) {
                    kestrel_store::extensions::PreferenceKind::Public(kind) => state
                        .extensions
                        .store
                        .set_public_extension_preference(
                            &setting.extension_id,
                            &setting.preference_id,
                            kind,
                            &value,
                        )
                        .map_err(|error| error.to_string()),
                    kestrel_store::extensions::PreferenceKind::Secret => {
                        Err("declared secret but not routed to the Keychain".to_owned())
                    }
                }
            };

            // A saved public value stays on screen: seeing what was stored
            // is the point of showing it at all. A secret does not, for the
            // same reason it is never loaded.
            if setting.is_secret() {
                state.value.setString(&NSString::from_str(""));
            }

            match saved {
                // The field is cleared either way: a key left on screen is
                // a key somebody can read over a shoulder, and a stale
                // value invites saving it to the next setting by accident.
                Ok(()) => {
                    state
                        .status
                        .setStringValue(&NSString::from_str(&format!("Saved {}", setting.title)));
                }
                Err(error) => {
                    state
                        .status
                        .setStringValue(&NSString::from_str(&format!("Could not save: {error}")));
                }
            }
        }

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
            disarm(state);
            refresh_toggle(&state.extensions, &state.table, &state.toggle);
        }

        #[unsafe(method(askToRemove:))]
        fn ask_to_remove(&self, _sender: &AnyObject) {
            let state = self.ivars();
            let Some(extension) = usize::try_from(state.table.selectedRow())
                .ok()
                .and_then(|index| state.extensions.at(index))
            else {
                state
                    .status
                    .setStringValue(&NSString::from_str("Select an extension first."));
                return;
            };

            // Arming only. The confirm is a different button, so pressing
            // this one twice — or holding Return on it — can never remove
            // anything.
            *state.armed.borrow_mut() = Some(extension.id.clone());
            state
                .status
                .setStringValue(&NSString::from_str(&uninstall_prompt(&extension)));
            state.remove.setEnabled(true);
        }

        #[unsafe(method(confirmRemove:))]
        fn confirm_remove(&self, _sender: &AnyObject) {
            let state = self.ivars();
            let Some(id) = state.armed.borrow_mut().take() else {
                return;
            };

            let message = match state
                .extensions
                .uninstall(&id, &mut |service, account| sweep(service, account))
            {
                Ok(()) => format!("Removed {id}."),
                Err(error) => format!("{id}: {error}"),
            };
            state.status.setStringValue(&NSString::from_str(&message));
            state.table.reloadData();
            state.remove.setEnabled(false);
            refresh_toggle(&state.extensions, &state.table, &state.toggle);
        }
    }
);

/// Clears a pending removal.
fn disarm(state: &ControllerState) {
    state.armed.borrow_mut().take();
    state.remove.setEnabled(false);
}

/// Deletes an extension's Keychain items, by key or by whole service.
///
/// Public because the launcher finishes interrupted uninstalls at startup and
/// needs the same mapping; duplicating it would be two chances to get the
/// prefix wrong.
///
/// # Errors
/// Reports what the Keychain said, as `StoreError::KeychainCleanup`, so an
/// uninstall that could not remove a credential says so rather than claiming
/// it left nothing behind.
///
/// The store hands a service name already prefixed; `keychain` builds that
/// prefix from an extension id, so the prefix is stripped back off rather
/// than applied twice.
pub fn sweep(service: &str, account: Option<&str>) -> Result<(), kestrel_store::StoreError> {
    let id = service.strip_prefix("com.kestrel.ext.").unwrap_or(service);
    let outcome = match account {
        Some(key) => keychain::remove(id, key),
        None => keychain::remove_all(id),
    };
    outcome.map_err(|error| kestrel_store::StoreError::KeychainCleanup(error.to_string()))
}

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

/// Puts the tab into the state a first look should find: the toggle
/// labelled for the selected extension, and the field already holding the
/// value the popup is pointing at.
fn prime(
    controller: &ExtensionsController,
    chooser: &objc2_app_kit::NSPopUpButton,
    table: &NSTableView,
    toggle: &NSButton,
) {
    refresh_toggle(&controller.ivars().extensions, table, toggle);
    // SAFETY: the controller declares `settingChosen:` with the single
    // sender argument this passes, and both outlive the call.
    unsafe {
        let _: () = msg_send![controller, settingChosen: chooser];
    }
}

/// The row that edits one setting: which one, its new value, and Save.
///
/// The popup lists every installed extension's declared settings rather
/// than the selected row's, so nothing has to stay in step with the
/// table's selection — the one thing here that would need a delegate and
/// could silently fall out of date.
fn setting_editor(
    mtm: MainThreadMarker,
    width: f64,
    top: f64,
    bottom: f64,
    declared: &[Setting],
) -> (
    Retained<objc2_app_kit::NSPopUpButton>,
    Retained<NSScrollView>,
    Retained<objc2_app_kit::NSTextView>,
    Retained<NSButton>,
) {
    let labels: Vec<String> = declared.iter().map(Setting::label).collect();
    let titles: Vec<&str> = labels.iter().map(String::as_str).collect();
    let chooser = widgets::popup(
        mtm,
        NSRect::new(
            NSPoint::new(0.0, top),
            NSSize::new(width - BUTTON_WIDTH - ROW_GAP, widgets::ROW_HEIGHT),
        ),
        &titles,
    );
    let save = widgets::push_button(
        mtm,
        NSRect::new(
            NSPoint::new(width - BUTTON_WIDTH, top),
            NSSize::new(BUTTON_WIDTH, widgets::ROW_HEIGHT),
        ),
        "Save",
    );

    // A system prompt is a paragraph. It was being edited in a one-line
    // field a third of the window wide, with the window's lower half empty
    // beneath it — so the control grows into that space instead.
    let frame = NSRect::new(
        NSPoint::new(0.0, bottom),
        NSSize::new(width, (top - ROW_GAP - bottom).max(widgets::ROW_HEIGHT)),
    );
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
    let text = objc2_app_kit::NSTextView::initWithFrame(
        objc2_app_kit::NSTextView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), frame.size),
    );
    text.setRichText(false);
    text.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize(12.0)));
    text.setHorizontallyResizable(false);
    text.setVerticallyResizable(true);
    scroll.setDocumentView(Some(&text));
    scroll.setHasVerticalScroller(true);
    scroll.setBorderType(objc2_app_kit::NSBorderType::BezelBorder);

    (chooser, scroll, text, save)
}

/// The row of actions: toggle, ask, and the separate confirm.
///
/// Three buttons rather than two because the confirm must not be the button
/// the owner just pressed. `confirm.rs` makes the same argument for the
/// keyboard gate: Return repeats when held, so a destructive action reachable
/// by pressing the same control twice is reachable by accident.
fn buttons(mtm: MainThreadMarker, y: f64) -> [Retained<NSButton>; 3] {
    let toggle = widgets::push_button(
        mtm,
        NSRect::new(
            NSPoint::new(0.0, y),
            NSSize::new(BUTTON_WIDTH, widgets::ROW_HEIGHT),
        ),
        "Enable",
    );
    let ask = widgets::push_button(
        mtm,
        NSRect::new(
            NSPoint::new(BUTTON_WIDTH + ROW_GAP, y),
            NSSize::new(BUTTON_WIDTH, widgets::ROW_HEIGHT),
        ),
        "Uninstall…",
    );
    let remove = widgets::push_button(
        mtm,
        NSRect::new(
            NSPoint::new((BUTTON_WIDTH + ROW_GAP) * 2.0, y),
            NSSize::new(BUTTON_WIDTH + 50.0, widgets::ROW_HEIGHT),
        ),
        "Remove permanently",
    );
    remove.setEnabled(false);
    [toggle, ask, remove]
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
        let unreadable = !extensions.readable();
        let empty = extensions.rows().is_empty();

        let mut y = height - 40.0;
        let message = widgets::label(
            mtm,
            NSRect::new(NSPoint::new(0.0, y), NSSize::new(width, 40.0)),
            if unreadable {
                unreadable_message()
            } else if empty {
                empty_message()
            } else {
                "Disabling keeps an extension's preferences and saved credentials. \
                 Removing discards both."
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
        let [toggle, ask, remove] = buttons(mtm, y);

        y -= widgets::ROW_HEIGHT + ROW_GAP;
        let declared = settings(&extensions.installed.borrow());
        let status_top = 16.0 + ROW_GAP;
        let (chooser, scroll_value, value, save) =
            setting_editor(mtm, width, y, status_top + 24.0, &declared);
        y = status_top;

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
            remove: remove.clone(),
            status: status.clone(),
            settings: RefCell::new(declared),
            chooser: chooser.clone(),
            value: value.clone(),
            armed: RefCell::new(None),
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
            ask.setTarget(Some(target));
            ask.setAction(Some(sel!(askToRemove:)));
            remove.setTarget(Some(target));
            remove.setAction(Some(sel!(confirmRemove:)));
            save.setTarget(Some(target));
            save.setAction(Some(sel!(saveSetting:)));
            chooser.setTarget(Some(target));
            chooser.setAction(Some(sel!(settingChosen:)));
        }

        super::chain_key_views(&[&table, &toggle, &ask, &remove, &chooser, &value, &save]);

        prime(&controller, &chooser, &table, &toggle);

        let view = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
        );
        view.addSubview(&message);
        view.addSubview(&scroll);
        view.addSubview(&toggle);
        view.addSubview(&ask);
        view.addSubview(&remove);
        view.addSubview(&chooser);
        view.addSubview(&scroll_value);
        view.addSubview(&save);
        view.addSubview(&status);

        Self {
            view,
            table,
            controller,
        }
    }
}
