//! The summon panel: borderless, non-activating, and able to appear over a
//! full-screen application.
//!
//! The panel is built once at launch and then only shown and hidden. That is
//! the architectural bet behind SC-001: a summon costs one show, never one
//! construction. Spike S-01 measured a show at 0.75-0.85 ms p95 against a
//! 100 ms budget, and a first-ever show at 21-25 ms, which is why construction
//! must not land on the hotkey path.

use objc2::DefinedClass;
use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSPanel, NSScreen, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};

use crate::search::{Command, Shared};

define_class!(
    // A borderless NSPanel returns false from canBecomeKeyWindow by default and
    // silently refuses key status, so every keystroke goes to the application
    // underneath. NonactivatingPanel is not sufficient on its own; this was
    // measured by crates/kestrel-bench/src/bin/verify_panel.rs, which failed
    // its key-status assertion before this subclass existed.
    #[unsafe(super(NSPanel, NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "KestrelPanel"]
    #[ivars = PanelState]
    pub struct KestrelPanel;

    impl KestrelPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            true
        }

        // Without this the panel cannot be the main window, which some AppKit
        // paths require before they will route text input to it.
        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            true
        }

        /// Closes the panel when the owner clicks somewhere else.
        ///
        /// A launcher that stays open after you have moved on is a launcher
        /// you have to come back to and dismiss, which is the opposite of
        /// what it is for. Escape still works; this removes the need to aim
        /// at the panel first in order to use it.
        ///
        /// The dismissal goes through the same queue as Escape rather than
        /// hiding the window here, so the state behind the panel — a
        /// pending confirmation, an argument half typed, a file-search
        /// session — is cleared the one way it is cleared everywhere else.
        #[unsafe(method(resignKeyWindow))]
        fn resign_key_window(&self) {
            // SAFETY: calling through to NSWindow's own implementation,
            // which this overrides and must not replace.
            unsafe {
                let _: () = msg_send![super(self), resignKeyWindow];
            }
            // `dismiss` orders the window out, which resigns key as well.
            // Pushing then would queue a dismissal for whatever the owner
            // summons next.
            if self.isVisible() {
                self.ivars().shared.pending.borrow_mut().push(Command::Dismiss);
            }
        }

        /// Claims Cmd-C and Cmd-V while an extension's answer is on screen.
        ///
        /// They have to be taken here. A key equivalent is matched against
        /// the main menu and then sent to the first responder, which is the
        /// field editor, and it copies and pastes the query text — useful
        /// everywhere except on top of an answer the owner is deciding what
        /// to do with. Returning false the rest of the time leaves the
        /// editor's own behaviour exactly as it was.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &objc2_app_kit::NSEvent) -> objc2::runtime::Bool {
            let state = self.ivars();
            if !event
                .modifierFlags()
                .contains(objc2_app_kit::NSEventModifierFlags::Command)
            {
                return objc2::runtime::Bool::NO;
            }

            let characters = event.charactersIgnoringModifiers();
            let command = match characters.map(|c| c.to_string()).as_deref() {
                // Always available: pinning is about the row under the
                // selection, which there always is one of.
                Some("\r") => Command::ToggleFavorite,
                // Only on top of an answer. Everywhere else these belong to
                // the field editor, which copies and pastes the query.
                Some("c") if state.answering.get() => Command::CopyAnswer,
                Some("v") if state.answering.get() => Command::ReplaceSelection,
                _ => return objc2::runtime::Bool::NO,
            };
            state.shared.pending.borrow_mut().push(command);
            objc2::runtime::Bool::YES
        }
    }
);

const WIDTH: f64 = 680.0;
const HEIGHT: f64 = 420.0;

/// Fraction of the screen height the panel's top edge sits below. Centring
/// vertically puts the query field lower than the eye expects; launchers in
/// this category sit high, and the eye tracks there without being led.
const VERTICAL_BIAS: f64 = 0.28;

/// Above normal windows but below the menu bar. `NSStatusWindowLevel` is 25;
/// using the raw value keeps the panel over full-screen content without
/// claiming the level the system reserves for alerts.
const PANEL_LEVEL: isize = 25;

/// What the panel class needs to decide whether a key equivalent is its own.
pub struct PanelState {
    shared: std::rc::Rc<Shared>,
    /// Set while an answer is on screen; the only time Cmd-C and Cmd-V mean
    /// something other than editing the query.
    answering: std::cell::Cell<bool>,
}

pub struct Panel {
    window: Retained<KestrelPanel>,
    content: Retained<NSVisualEffectView>,
    /// The line along the bottom naming what the keyboard can do right now.
    ///
    /// Empty most of the time. A footer that always shows something trains
    /// the eye to ignore it, and the one moment it matters — an answer on
    /// screen, waiting for Cmd-C or Cmd-V — is the moment it must be read.
    footer: Retained<objc2_app_kit::NSTextField>,
}

impl Panel {
    /// Builds the panel and leaves it hidden.
    pub fn new(mtm: MainThreadMarker, shared: std::rc::Rc<Shared>) -> Self {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, HEIGHT));

        // Borderless alone cannot take key status. NonactivatingPanel is what
        // lets the panel accept typing without stealing activation from the
        // application the owner was working in, which is what makes FR-004's
        // "restore focus on dismiss" possible at all.
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;

        // The designated initializer is declared on NSPanel, so the typed
        // binding only accepts Allocated<NSPanel> and cannot take our subclass.
        // Sending the selector directly is the supported way to run a
        // superclass initializer against a subclass allocation.
        //
        // SAFETY: KestrelPanel is declared above with NSPanel as its
        // superclass, so it responds to this selector with these argument
        // types, and the initializer returns an instance of the receiver's
        // class. Called on the main thread, as the MainThreadMarker proves.
        let allocated = KestrelPanel::alloc(mtm).set_ivars(PanelState {
            shared,
            answering: std::cell::Cell::new(false),
        });
        let window: Retained<KestrelPanel> = unsafe {
            msg_send![
                super(allocated),
                initWithContentRect: frame,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        };

        // CanJoinAllSpaces plus FullScreenAuxiliary is the pair that satisfies
        // FR-002: the panel appears over a full-screen application instead of
        // forcing a space switch.
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        window.setLevel(PANEL_LEVEL);
        window.setOpaque(false);
        window.setHasShadow(true);
        window.setBackgroundColor(Some(&NSColor::clearColor()));

        // Dismissing on focus loss is FR-004. Letting AppKit do it avoids a
        // race between our own resign-key handling and the panel ordering out.
        window.setHidesOnDeactivate(false);

        let content = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
        content.setMaterial(NSVisualEffectMaterial::HUDWindow);
        content.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        content.setState(NSVisualEffectState::Active);
        let footer = {
            let frame = NSRect::new(NSPoint::new(18.0, 12.0), NSSize::new(WIDTH - 36.0, 18.0));
            let field = objc2_app_kit::NSTextField::initWithFrame(
                objc2_app_kit::NSTextField::alloc(mtm),
                frame,
            );
            field.setBezeled(false);
            field.setDrawsBackground(false);
            field.setEditable(false);
            field.setSelectable(false);
            field.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize(12.0)));
            field.setTextColor(Some(&objc2_app_kit::NSColor::secondaryLabelColor()));
            field.setStringValue(&objc2_foundation::NSString::from_str(""));
            field
        };
        content.addSubview(&footer);

        // Borderless means no title bar to grab. Dragging the background
        // is the only way left to move the panel off whatever it is
        // covering, which an answer the owner is comparing against the text
        // underneath makes necessary.
        window.setMovableByWindowBackground(true);

        window.setContentView(Some(&content));

        Self {
            window,
            content,
            footer,
        }
    }

    /// Names what the keyboard can do, or nothing when it can do nothing
    /// beyond the usual.
    pub fn set_footer(&self, text: &str) {
        self.footer
            .setStringValue(&objc2_foundation::NSString::from_str(text));
    }

    /// Says whether an answer is on screen, which is what makes Cmd-C and
    /// Cmd-V belong to the panel rather than to the query field.
    pub fn set_answering(&self, answering: bool) {
        self.window.ivars().answering.set(answering);
    }

    /// The content view, for the query field and result list to attach to.
    #[must_use]
    pub fn content_view(&self) -> &NSVisualEffectView {
        &self.content
    }

    /// Shows the panel centred horizontally and biased toward the top of the
    /// screen holding the pointer.
    ///
    /// `orderFrontRegardless` rather than `makeKeyAndOrderFront` because the
    /// latter activates the application, which would take focus away from the
    /// window the owner was typing in.
    pub fn show(&self, mtm: MainThreadMarker) {
        self.position(mtm);
        self.window.orderFrontRegardless();
        self.window.makeKeyWindow();
    }

    pub fn hide(&self) {
        self.window.orderOut(None);
    }

    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.window.isVisible()
    }

    /// Whether the panel currently holds key status, meaning keystrokes reach
    /// it. False after a show means the style mask is not sufficient and a
    /// `canBecomeKeyWindow` override is required.
    #[must_use]
    pub fn is_key(&self) -> bool {
        self.window.isKeyWindow()
    }

    #[must_use]
    pub fn window(&self) -> &NSPanel {
        &self.window
    }

    /// Places the panel on the screen the pointer is on, not the one holding
    /// the frontmost window. The owner looks where the pointer is.
    fn position(&self, mtm: MainThreadMarker) {
        let Some(screen) = NSScreen::mainScreen(mtm) else {
            return;
        };
        let visible = screen.visibleFrame();

        let x = visible.origin.x + (visible.size.width - WIDTH) / 2.0;
        let y =
            visible.origin.y + visible.size.height - HEIGHT - (visible.size.height * VERTICAL_BIAS);

        self.window.setFrameOrigin(NSPoint::new(x, y));
    }
}
