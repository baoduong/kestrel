//! The preferences window (T133), covering every key FR-053 names: the
//! global hotkey, per-layout hotkeys, appearance, result limits, snippet
//! expansion, excluded applications and folders, and extension management.
//!
//! Laid out as five `NSTabView` tabs rather than one long scroll: General
//! (appearance, result limit), Hotkeys, Search (excluded applications and
//! folders), Snippets (expansion), and Extensions. `NSTabView` is a
//! genuinely needed container here — switching tabs by Ctrl-Tab is standard
//! AppKit behaviour this crate gets for free, and it is what keeps six
//! FR-053 sections from becoming one overwhelming column.
//!
//! Every section builds its own key view loop with `setNextKeyView`, and
//! each tab item's `initialFirstResponder` is its first control, so Tab
//! after switching tabs always lands somewhere useful rather than nowhere
//! (constitution Principle III: every control reachable by keyboard alone).
//! The window itself overrides `cancelOperation:` so Escape closes it: this
//! app has no menu bar (`LSUIElement`, FR-001), so nothing wires the usual
//! Cmd-W, and Escape is the dismissal key the summon panel already trained
//! the owner to expect (`panel.rs`).
//!
//! FR-066 forbids an in-application log viewer, so there is deliberately no
//! log section here: diagnostic detail stays in the log file, read with
//! standard macOS tools.
//!
//! Every value here persists through `kestrel-store`'s existing JSON
//! preferences API (see `state.rs`) and, like `expansion_enabled` already
//! does, takes effect at next launch: this crate does not own the running
//! hotkey manager, result list or corpus that `kestrel-app` wires elsewhere.

pub mod extensions_tab;
mod general_tab;
mod hotkey_editor;
mod keys;
mod list_editor;
mod snippets_tab;
mod state;
mod widgets;

use std::rc::Rc;

use kestrel_store::Store;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSTabView, NSTabViewItem, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

pub use state::{AppearanceMode, HotkeyAction, ResultLimit, StringListKind};

use extensions_tab::ExtensionsSection;
use general_tab::GeneralSection;
use hotkey_editor::HotkeyEditorSection;
use list_editor::ListSection;
use snippets_tab::SnippetsToggleSection;

const WIDTH: f64 = 620.0;
/// What `NSTabView`'s own control strip takes above the pane it shows.
/// Measured rather than guessed would need a laid-out tab view to ask, and
/// the strip is a fixed system control.
const TAB_STRIP: f64 = 34.0;
const MARGIN: f64 = 18.0;
const SECTION_GAP: f64 = 16.0;

define_class!(
    // A normal titled window already answers `cancelOperation:` through a
    // menu-bar "Close" item bound to Cmd-W, but Kestrel runs with no menu
    // bar (`LSUIElement`, FR-001), so nothing installs that binding here.
    // Overriding it directly is what makes Escape close this window the
    // same way it already dismisses the summon panel.
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "KestrelPreferencesWindow"]
    struct Window;

    impl Window {
        #[unsafe(method(cancelOperation:))]
        fn cancel_operation(&self, _sender: &AnyObject) {
            self.close();
        }
    }
);

/// Chains `views` into one Tab key-view loop, wrapping from the last
/// control back to the first.
///
/// AppKit can compute a key view loop from subview order on its own, but
/// that order is an implementation detail of how each section happened to
/// add its subviews, not a contract. Setting it explicitly is what makes
/// "every control reachable by keyboard alone" a guarantee this code holds
/// rather than a property that happens to fall out of today's layout.
fn chain_key_views(views: &[&NSView]) {
    // SAFETY: every view passed here is already in the window's view
    // hierarchy and stays there for the lifetime of the `PreferencesWindow`
    // that owns it, so none of these pointers can dangle.
    unsafe {
        for pair in views.windows(2) {
            pair[0].setNextKeyView(Some(pair[1]));
        }
        if let (Some(&last), Some(&first)) = (views.last(), views.first()) {
            last.setNextKeyView(Some(first));
        }
    }
}

fn tab(label: &str, content: &NSView, first_responder: &NSView) -> Retained<NSTabViewItem> {
    let item = NSTabViewItem::new();
    item.setLabel(&NSString::from_str(label));
    item.setView(Some(content));
    item.setInitialFirstResponder(Some(first_responder));
    item
}

/// Stacks already-built section views in one column, top to bottom.
fn stack(mtm: MainThreadMarker, width: f64, sections: &[&NSView]) -> Retained<NSView> {
    let mut total_height = 0.0;
    for section in sections {
        total_height += section.frame().size.height + SECTION_GAP;
    }
    let container = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, total_height)),
    );
    let mut y = total_height;
    for section in sections {
        y -= section.frame().size.height + SECTION_GAP;
        section.setFrameOrigin(NSPoint::new(0.0, y));
        container.addSubview(section);
    }
    container
}

/// Builds the Search tab's content: excluded folders above excluded
/// applications (FR-014), each its own [`ListSection`] with its own key
/// view loop, stacked into one tab view.
fn build_search_tab(
    mtm: MainThreadMarker,
    store: Rc<Store>,
    width: f64,
) -> (Retained<NSView>, ListSection, ListSection) {
    let excluded_applications = ListSection::new(
        mtm,
        Rc::clone(&store),
        StringListKind::ExcludedApplications,
        width,
    );
    let excluded_folders = ListSection::new(mtm, store, StringListKind::ExcludedFolders, width);
    let view = stack(
        mtm,
        width,
        &[&excluded_folders.view, &excluded_applications.view],
    );
    chain_key_views(&[
        &excluded_applications.entry_field,
        &excluded_applications.add_button,
        &excluded_applications.remove_button,
        &excluded_applications.table,
        &excluded_folders.entry_field,
        &excluded_folders.add_button,
        &excluded_folders.remove_button,
        &excluded_folders.table,
    ]);
    (view, excluded_applications, excluded_folders)
}

/// Builds the Snippets tab's content: the expansion on/off toggle above its
/// exclusion list (FR-032), stacked into one tab view.
fn build_snippets_tab(
    mtm: MainThreadMarker,
    store: Rc<Store>,
    width: f64,
) -> (Retained<NSView>, SnippetsToggleSection, ListSection) {
    let snippets_toggle = SnippetsToggleSection::new(mtm, Rc::clone(&store), width);
    let expansion_exclusions =
        ListSection::new(mtm, store, StringListKind::ExpansionExclusions, width);
    let view = stack(
        mtm,
        width,
        &[&expansion_exclusions.view, &snippets_toggle.view],
    );
    chain_key_views(&[
        &snippets_toggle.checkbox,
        &expansion_exclusions.entry_field,
        &expansion_exclusions.add_button,
        &expansion_exclusions.remove_button,
        &expansion_exclusions.table,
    ]);
    (view, snippets_toggle, expansion_exclusions)
}

/// Allocates and initializes the titled, closable preferences window itself
/// (not yet holding any content view).
fn build_window(mtm: MainThreadMarker, height: f64) -> Retained<Window> {
    let style =
        NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable;
    // The designated initializer is declared on NSWindow, so the typed
    // binding only accepts Allocated<NSWindow> and cannot take our
    // subclass; sending the selector directly runs the superclass
    // initializer against our allocation, matching `panel.rs`'s
    // `KestrelPanel` construction.
    //
    // SAFETY: `Window` is declared above with `NSWindow` as its superclass,
    // so it responds to this selector with these argument types, and the
    // initializer returns an instance of the receiver's class. Called on
    // the main thread, as `MainThreadMarker` proves.
    let window: Retained<Window> = unsafe {
        msg_send![
            Window::alloc(mtm),
            initWithContentRect: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, height)),
            styleMask: style,
            backing: NSBackingStoreType::Buffered,
            defer: false,
        ]
    };
    // macOS has called this Settings since Ventura.
    window.setTitle(&NSString::from_str("Settings"));
    // NSWindow releases itself when closed by default, which is right for a
    // document window the application forgets about and wrong for one it
    // keeps a handle to. The launcher builds this once and reopens it, so
    // without this the second `pref` found a window that had already let go
    // of itself and nothing appeared.
    // SAFETY: the launcher owns this window through a `Retained` for as
    // long as it runs, so telling AppKit not to release it on close removes
    // a release rather than leaking one.
    unsafe { window.setReleasedWhenClosed(false) };
    window.center();
    window
}

#[expect(
    dead_code,
    reason = "each section's own view is embedded in the window and its controller is held \
              weakly by AppKit; these fields exist only to keep the whole subsystem alive for \
              as long as the window is"
)]
pub struct PreferencesWindow {
    window: Retained<Window>,
    general: GeneralSection,
    hotkeys: HotkeyEditorSection,
    excluded_applications: ListSection,
    excluded_folders: ListSection,
    snippets_toggle: SnippetsToggleSection,
    expansion_exclusions: ListSection,
    #[expect(
        dead_code,
        reason = "keeps the extensions controller alive for the window's lifetime"
    )]
    extensions: ExtensionsSection,
}

impl PreferencesWindow {
    /// Builds the window and every tab, hidden until [`Self::show`].
    ///
    /// `store` is shared (`Rc`) rather than owned: `kestrel-app` opens the
    /// one `Store` for the process and this window reads and writes through
    /// the same handle, never a second connection to the same database.
    #[must_use]
    pub fn new(mtm: MainThreadMarker, store: Rc<Store>) -> Self {
        let content_width = WIDTH - 2.0 * MARGIN;

        let general = GeneralSection::new(mtm, Rc::clone(&store), content_width);
        chain_key_views(&[
            &general.appearance_popup,
            &general.result_limit_popup,
            &general.login_checkbox,
        ]);

        let hotkeys = HotkeyEditorSection::new(mtm, Rc::clone(&store), content_width);
        chain_key_views(&[
            &hotkeys.action_popup,
            &hotkeys.command_box,
            &hotkeys.control_box,
            &hotkeys.option_box,
            &hotkeys.shift_box,
            &hotkeys.key_popup,
            &hotkeys.save_button,
            &hotkeys.clear_button,
        ]);

        let (search_view, excluded_applications, excluded_folders) =
            build_search_tab(mtm, Rc::clone(&store), content_width);
        let (snippets_view, snippets_toggle, expansion_exclusions) =
            build_snippets_tab(mtm, Rc::clone(&store), content_width);

        // Every pane but Extensions measures itself as it lays out, so the
        // tallest of them is what the window actually needs. 540 was a
        // number that happened to be big enough, which is a different
        // thing and leaves slack under the short panes.
        let natural = [&general.view, &hotkeys.view, &search_view, &snippets_view]
            .into_iter()
            .map(|view| view.frame().size.height)
            .fold(0.0_f64, f64::max);

        // Extensions fills whatever it is given rather than measuring, so
        // it is built last and given the height the others settled on.
        let extensions = ExtensionsSection::new(mtm, store, content_width, natural);
        let content_height = natural;

        let tab_view = NSTabView::initWithFrame(
            NSTabView::alloc(mtm),
            NSRect::new(
                NSPoint::new(MARGIN, MARGIN),
                NSSize::new(content_width, content_height),
            ),
        );
        tab_view.addTabViewItem(&tab("General", &general.view, &general.appearance_popup));
        tab_view.addTabViewItem(&tab("Hotkeys", &hotkeys.view, &hotkeys.action_popup));
        tab_view.addTabViewItem(&tab("Search", &search_view, &excluded_folders.entry_field));
        tab_view.addTabViewItem(&tab("Snippets", &snippets_view, &snippets_toggle.checkbox));
        tab_view.addTabViewItem(&tab("Extensions", &extensions.view, &extensions.table));

        let window = build_window(mtm, content_height + 2.0 * MARGIN + TAB_STRIP);
        window.setContentView(Some(&tab_view));
        window.setInitialFirstResponder(Some(&general.appearance_popup));

        Self {
            window,
            general,
            hotkeys,
            excluded_applications,
            excluded_folders,
            snippets_toggle,
            expansion_exclusions,
            extensions,
        }
    }

    /// Brings the window to the front and gives it key status, activating
    /// Kestrel in the process — a deliberate contrast with `panel.rs`'s
    /// `orderFrontRegardless`: the summon panel must never steal activation
    /// from the application the owner was using, but opening preferences is
    /// itself the owner choosing to work in Kestrel.
    pub fn show(&self) {
        self.window.makeKeyAndOrderFront(None);
    }

    #[must_use]
    pub fn window(&self) -> &NSWindow {
        &self.window
    }
}
