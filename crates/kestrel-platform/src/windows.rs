//! Moving and resizing the window the owner is working in.
//!
//! Everything here goes through the Accessibility API, so it all depends on
//! the owner having granted that permission; see [`crate::permissions`].
//! Refusing costs window management alone (Principle V).
//!
//! Two traps shape this module. Accessibility measures from the top-left of
//! the global display arrangement while Cocoa measures from the bottom-left,
//! so every coordinate crossing that boundary passes through
//! [`ax_to_cocoa`] or [`cocoa_to_ax`] and nowhere else. And an application is
//! free to ignore what it is told: it may clamp to a minimum size, snap to a
//! grid, or refuse outright. So a write is always read back, and what the
//! window actually did is what gets reported (FR-038).

use objc2_app_kit::NSScreen;
use objc2_application_services::{AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{CFArray, CFBoolean, CFRetained, CFString, CFType};
use objc2_foundation::MainThreadMarker;
use std::ffi::c_void;
use std::ptr::NonNull;

/// Attribute names. objc2 does not export the `kAX...` constants, so they are
/// reconstructed from their documented string values.
const FOCUSED_WINDOW: &str = "AXFocusedWindow";
const POSITION: &str = "AXPosition";
const SIZE: &str = "AXSize";
const FULL_SCREEN: &str = "AXFullScreen";
const WINDOWS: &str = "AXWindows";

/// The application was asked something it could not answer. Usually it is
/// busy, unresponsive, or showing a modal sheet.
const CANNOT_COMPLETE: i32 = -25204;

/// A rectangle in Cocoa coordinates, measured from the bottom-left of the
/// global display arrangement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WindowError {
    /// No Accessibility permission, or no window has focus.
    NoFocusedWindow,
    /// The window is full-screen. Moving it would yank the owner out of a mode
    /// they chose deliberately, so Kestrel declines.
    FullScreen,
    /// The application refuses to let this attribute be set. Many do.
    NotSettable(&'static str),
    /// The application did not answer.
    CannotComplete,
    /// The application accepted the write and then placed the window
    /// somewhere else, which it is entitled to do.
    Adjusted { requested: Frame, actual: Frame },
}

impl std::fmt::Display for WindowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoFocusedWindow => write!(f, "no focused window"),
            Self::FullScreen => write!(f, "the window is full-screen"),
            Self::NotSettable(attribute) => {
                write!(f, "this application will not let its {attribute} be set")
            }
            Self::CannotComplete => write!(f, "the application did not respond"),
            Self::Adjusted { requested, actual } => write!(
                f,
                "the application placed the window at {}x{} +{},{} instead of {}x{} +{},{}",
                actual.width,
                actual.height,
                actual.x,
                actual.y,
                requested.width,
                requested.height,
                requested.x,
                requested.y
            ),
        }
    }
}

/// Height of the global display arrangement, which is what the two coordinate
/// systems are flipped around.
///
/// Read fresh on every call rather than cached: displays get connected,
/// disconnected and rearranged, and a stale height silently places windows on
/// the wrong screen (spec edge case, FR-035).
fn arrangement_height(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm)
        .iter()
        .map(|screen| {
            let frame = screen.frame();
            frame.origin.y + frame.size.height
        })
        .fold(0.0, f64::max)
}

/// Converts a top-left-origin y to a bottom-left-origin one.
///
/// The flip is its own function because scattering it guarantees a sign bug
/// somewhere. `height` is the height of whatever is being positioned, since
/// the two systems disagree about which edge the origin names.
#[must_use]
pub fn ax_to_cocoa(y: f64, height: f64, arrangement_height: f64) -> f64 {
    arrangement_height - y - height
}

/// The inverse of [`ax_to_cocoa`], and the same arithmetic: the flip is its
/// own inverse.
#[must_use]
pub fn cocoa_to_ax(y: f64, height: f64, arrangement_height: f64) -> f64 {
    arrangement_height - y - height
}

/// The window the owner is working in.
///
/// Returns nothing when Accessibility is not granted, which is
/// indistinguishable from nothing having focus and means the same thing here.
#[must_use]
pub fn focused_window() -> Option<CFRetained<AXUIElement>> {
    let pid = crate::focus::frontmost_pid()?;

    // SAFETY: `pid` came from NSWorkspace, so it names a live process.
    let app = unsafe { AXUIElement::new_application(pid) };
    let window = attribute(&app, FOCUSED_WINDOW)?;
    window.downcast::<AXUIElement>().ok()
}

/// A key identifying this window, stable for as long as it exists.
///
/// Restore state is per-window, and two `AXUIElement`s describing the same
/// window are equal without being the same object, so the address will not
/// do. `CFHash` is the documented way to ask; objc2 exposes the callback
/// types but not the function, so it is declared here.
#[must_use]
pub fn window_key(window: &AXUIElement) -> u64 {
    unsafe extern "C-unwind" {
        fn CFHash(cf: *const c_void) -> usize;
    }

    // SAFETY: an AXUIElement is a CFType, which is what CFHash accepts.
    unsafe { CFHash(std::ptr::from_ref::<AXUIElement>(window).cast()) as u64 }
}

/// Every window of a running application, in the order it reports them.
///
/// Returns nothing without Accessibility, and an empty list for an
/// application that has no windows, which are different situations with the
/// same remedy from here.
#[must_use]
pub fn application_windows(pid: libc::pid_t) -> Vec<CFRetained<AXUIElement>> {
    // SAFETY: the caller supplies a pid from NSWorkspace, naming a live
    // process.
    let app = unsafe { AXUIElement::new_application(pid) };
    let Some(windows) = attribute(&app, WINDOWS) else {
        return Vec::new();
    };
    let Ok(windows) = windows.downcast::<CFArray>() else {
        return Vec::new();
    };

    (0..windows.count())
        .filter_map(|index| {
            // SAFETY: `index` is within the array's reported count.
            let raw = unsafe { windows.value_at_index(index) };
            let value =
                unsafe { CFRetained::retain(NonNull::new(raw.cast_mut())?.cast::<CFType>()) };
            value.downcast::<AXUIElement>().ok()
        })
        .collect()
}

fn attribute(element: &AXUIElement, name: &'static str) -> Option<CFRetained<CFType>> {
    let key = CFString::from_static_str(name);
    let mut value: *const CFType = std::ptr::null();

    // SAFETY: `value` is live and writable for the call. A non-zero AXError
    // means it was not written, so the null check guards the only read.
    let error = unsafe { element.copy_attribute_value(&key, NonNull::from(&mut value).cast()) };
    if error.0 != 0 || value.is_null() {
        return None;
    }

    // SAFETY: the call succeeded, so `value` holds a +1 reference this takes.
    Some(unsafe { CFRetained::from_raw(NonNull::new(value.cast_mut())?) })
}

/// Whether the application will let an attribute be written.
///
/// Asked before writing because a refusal is worth reporting as a refusal
/// rather than as a silent no-op.
fn settable(element: &AXUIElement, name: &'static str) -> bool {
    let key = CFString::from_static_str(name);
    let mut answer: u8 = 0;

    // SAFETY: `answer` is live and writable for the duration of the call.
    let error = unsafe { element.is_attribute_settable(&key, NonNull::from(&mut answer)) };
    error.0 == 0 && answer != 0
}

/// Reads a `CGPoint`- or `CGSize`-shaped attribute as a pair.
fn read_pair(element: &AXUIElement, name: &'static str, kind: AXValueType) -> Option<(f64, f64)> {
    let value = attribute(element, name)?;
    let value = value.downcast::<AXValue>().ok()?;
    let mut pair = [0.0f64; 2];

    // SAFETY: `pair` is two f64s, which is the layout of both CGPoint and
    // CGSize on this platform, and is live for the call.
    let ok = unsafe { value.value(kind, NonNull::from(&mut pair).cast::<c_void>()) };
    ok.then_some((pair[0], pair[1]))
}

/// Writes a `CGPoint`- or `CGSize`-shaped attribute.
fn write_pair(
    element: &AXUIElement,
    name: &'static str,
    kind: AXValueType,
    pair: (f64, f64),
) -> Result<(), WindowError> {
    if !settable(element, name) {
        return Err(WindowError::NotSettable(name));
    }

    let mut raw = [pair.0, pair.1];
    // SAFETY: `raw` matches the layout the value type expects and outlives the
    // call that copies out of it.
    let value = unsafe { AXValue::new(kind, NonNull::from(&mut raw).cast::<c_void>()) }
        .ok_or(WindowError::CannotComplete)?;

    let key = CFString::from_static_str(name);
    // SAFETY: both the key and the value outlive the call.
    let error = unsafe { element.set_attribute_value(&key, &value) };

    match error.0 {
        0 => Ok(()),
        CANNOT_COMPLETE => Err(WindowError::CannotComplete),
        _ => Err(WindowError::NotSettable(name)),
    }
}

/// Whether the window is full-screen.
///
/// A window in full-screen belongs to a mode the owner chose; rearranging it
/// would throw them out of it, so callers decline instead.
#[must_use]
pub fn is_full_screen(window: &AXUIElement) -> bool {
    attribute(window, FULL_SCREEN)
        .and_then(|value| value.downcast::<CFBoolean>().ok())
        .is_some_and(|flag| flag.as_bool())
}

/// Whether the window's size can be set at all.
///
/// SC-011 is about resizable windows. An application that fixes its size
/// refuses every layout by design, and counting that as a placement error
/// measures the application rather than the arithmetic; Scenario 4d covers
/// those windows separately.
#[must_use]
pub fn is_resizable(window: &AXUIElement) -> bool {
    let key = CFString::from_static_str(SIZE);
    // objc2 keeps its `Boolean` alias private; it is this.
    let mut settable: u8 = 0;
    // SAFETY: the key outlives the call and `settable` is live and writable.
    // A non-zero AXError means it was not written, which the check rejects.
    let error = unsafe { window.is_attribute_settable(&key, NonNull::from(&mut settable)) };
    error.0 == 0 && settable != 0
}

/// The window's current frame, in Cocoa coordinates.
#[must_use]
pub fn frame(window: &AXUIElement, mtm: MainThreadMarker) -> Option<Frame> {
    let (x, ax_y) = read_pair(window, POSITION, AXValueType::CGPoint)?;
    let (width, height) = read_pair(window, SIZE, AXValueType::CGSize)?;
    Some(Frame {
        x,
        y: ax_to_cocoa(ax_y, height, arrangement_height(mtm)),
        width,
        height,
    })
}

/// Places the window at `target`, then reads back where it actually went.
///
/// # Errors
/// Reports a refusal, an unresponsive application, or — the common case worth
/// knowing about — that the window was accepted and then placed somewhere
/// else, because the application clamped or snapped it (FR-038).
///
/// Position is written, then size, then position again. A resize can push a
/// window past the edge of the destination display, and the second write puts
/// it back (FR-035).
pub fn set_frame(
    window: &AXUIElement,
    target: Frame,
    mtm: MainThreadMarker,
) -> Result<(), WindowError> {
    if is_full_screen(window) {
        return Err(WindowError::FullScreen);
    }

    let height = arrangement_height(mtm);
    let ax_y = cocoa_to_ax(target.y, target.height, height);

    write_pair(window, POSITION, AXValueType::CGPoint, (target.x, ax_y))?;
    write_pair(
        window,
        SIZE,
        AXValueType::CGSize,
        (target.width, target.height),
    )?;
    write_pair(window, POSITION, AXValueType::CGPoint, (target.x, ax_y))?;

    let actual = frame(window, mtm).ok_or(WindowError::CannotComplete)?;
    if approximately(actual, target) {
        Ok(())
    } else {
        Err(WindowError::Adjusted {
            requested: target,
            actual,
        })
    }
}

/// Whether two frames agree to within a point.
///
/// Displays are addressed in points, so a sub-point difference is below what
/// the owner can see and not worth reporting as the application having
/// overruled the request.
fn approximately(a: Frame, b: Frame) -> bool {
    let close = |x: f64, y: f64| (x - y).abs() < 1.0;
    close(a.x, b.x) && close(a.y, b.y) && close(a.width, b.width) && close(a.height, b.height)
}

/// Visible frames of every display, in Cocoa coordinates, in the order macOS
/// reports them.
///
/// "Visible" already excludes the menu bar and the Dock. Read fresh each time
/// so a display connected or rearranged since the last command is used as it
/// is now (spec edge case).
#[must_use]
pub fn visible_frames(mtm: MainThreadMarker) -> Vec<Frame> {
    NSScreen::screens(mtm)
        .iter()
        .map(|screen| {
            let visible = screen.visibleFrame();
            Frame {
                x: visible.origin.x,
                y: visible.origin.y,
                width: visible.size.width,
                height: visible.size.height,
            }
        })
        .collect()
}

/// The display a frame mostly sits on, as an index into [`visible_frames`].
///
/// Chosen by largest overlap rather than by the window's origin, because a
/// window straddling two displays belongs to the one showing more of it.
#[must_use]
pub fn display_of(frame: Frame, displays: &[Frame]) -> Option<usize> {
    displays
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| {
            overlap(frame, **a)
                .partial_cmp(&overlap(frame, **b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .filter(|(_, display)| overlap(frame, **display) > 0.0)
        .map(|(index, _)| index)
}

fn overlap(a: Frame, b: Frame) -> f64 {
    let width = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let height = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    if width <= 0.0 || height <= 0.0 {
        0.0
    } else {
        width * height
    }
}

/// Where a frame lands when moved to the next display, keeping its relative
/// position and proportions within the visible area.
///
/// Returns nothing when there is only one display, which is not a failure:
/// there is simply nowhere to move to.
#[must_use]
pub fn next_display_frame(frame: Frame, displays: &[Frame]) -> Option<Frame> {
    if displays.len() < 2 {
        return None;
    }
    let current = display_of(frame, displays)?;
    let from = displays[current];
    let to = displays[(current + 1) % displays.len()];

    let scale_x = to.width / from.width;
    let scale_y = to.height / from.height;

    Some(Frame {
        x: to.x + (frame.x - from.x) * scale_x,
        y: to.y + (frame.y - from.y) * scale_y,
        width: frame.width * scale_x,
        height: frame.height * scale_y,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISPLAY: Frame = Frame {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1080.0,
    };
    const SECOND: Frame = Frame {
        x: 1920.0,
        y: 0.0,
        width: 2560.0,
        height: 1440.0,
    };

    #[test]
    fn the_coordinate_flip_is_its_own_inverse() {
        let arrangement = 1080.0;
        let cocoa = ax_to_cocoa(100.0, 300.0, arrangement);
        assert!((cocoa_to_ax(cocoa, 300.0, arrangement) - 100.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_window_at_the_top_in_ax_is_at_the_top_in_cocoa() {
        // AX y=0 is the top edge; in Cocoa that is the arrangement height
        // minus the window's own height, not 0.
        assert!((ax_to_cocoa(0.0, 200.0, 1080.0) - 880.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_window_belongs_to_the_display_showing_most_of_it() {
        let displays = [DISPLAY, SECOND];
        let mostly_second = Frame {
            x: 1820.0,
            y: 0.0,
            width: 400.0,
            height: 400.0,
        };
        assert_eq!(display_of(mostly_second, &displays), Some(1));
    }

    #[test]
    fn a_window_off_every_display_belongs_to_none() {
        let stranded = Frame {
            x: -5000.0,
            y: -5000.0,
            width: 100.0,
            height: 100.0,
        };
        assert_eq!(display_of(stranded, &[DISPLAY]), None);
    }

    #[test]
    fn one_display_means_nowhere_to_move_to() {
        assert_eq!(next_display_frame(DISPLAY, &[DISPLAY]), None);
    }

    #[test]
    fn moving_to_the_next_display_keeps_relative_placement() {
        let half_left = Frame {
            x: 0.0,
            y: 0.0,
            width: 960.0,
            height: 1080.0,
        };
        let moved = next_display_frame(half_left, &[DISPLAY, SECOND]).unwrap();
        // Still the left half, now of a larger display.
        assert!((moved.x - 1920.0).abs() < f64::EPSILON);
        assert!((moved.width - 1280.0).abs() < f64::EPSILON);
        assert!((moved.height - 1440.0).abs() < f64::EPSILON);
    }

    #[test]
    fn the_next_display_wraps_back_to_the_first() {
        let on_second = Frame {
            x: 1920.0,
            y: 0.0,
            width: 500.0,
            height: 500.0,
        };
        let moved = next_display_frame(on_second, &[DISPLAY, SECOND]).unwrap();
        assert!(moved.x < 1920.0, "should have wrapped to the first display");
    }

    #[test]
    fn frames_within_a_point_count_as_placed() {
        let asked = DISPLAY;
        let got = Frame { x: 0.4, ..DISPLAY };
        assert!(approximately(got, asked));
    }

    #[test]
    fn a_clamped_window_does_not_count_as_placed() {
        let asked = DISPLAY;
        let clamped = Frame {
            width: 400.0,
            ..DISPLAY
        };
        assert!(!approximately(clamped, asked));
    }
}
