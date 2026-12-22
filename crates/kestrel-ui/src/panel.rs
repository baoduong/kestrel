//! The summon panel: borderless, non-activating, and able to appear over a
//! full-screen application.
//!
//! The panel is built once at launch and then only shown and hidden. That is
//! the architectural bet behind SC-001: a summon costs one show, never one
//! construction. Spike S-01 measured a show at 0.75-0.85 ms p95 against a
//! 100 ms budget, and a first-ever show at 21-25 ms, which is why construction
//! must not land on the hotkey path.

use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSPanel, NSScreen, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};

define_class!(
    // A borderless NSPanel returns false from canBecomeKeyWindow by default and
    // silently refuses key status, so every keystroke goes to the application
    // underneath. NonactivatingPanel is not sufficient on its own; this was
    // measured by crates/kestrel-bench/src/bin/verify_panel.rs, which failed
    // its key-status assertion before this subclass existed.
    #[unsafe(super(NSPanel, NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "KestrelPanel"]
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

pub struct Panel {
    window: Retained<KestrelPanel>,
    content: Retained<NSVisualEffectView>,
}

impl Panel {
    /// Builds the panel and leaves it hidden.
    pub fn new(mtm: MainThreadMarker) -> Self {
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
        let window: Retained<KestrelPanel> = unsafe {
            msg_send![
                KestrelPanel::alloc(mtm),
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
        window.setContentView(Some(&content));

        Self { window, content }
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
