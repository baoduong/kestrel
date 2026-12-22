use std::collections::HashMap;

/// Global coordinates in points, with y increasing toward the top of the display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    LeftHalf,
    RightHalf,
    TopHalf,
    BottomHalf,
    TopLeftQuarter,
    TopRightQuarter,
    BottomLeftQuarter,
    BottomRightQuarter,
    LeftThird,
    CenterThird,
    RightThird,
    LeftTwoThirds,
    RightTwoThirds,
    Maximize,
    Center,
    ReasonableSize,
}

impl Layout {
    /// `visible` already excludes system UI. Center keeps the window's size up to
    /// the available space; reasonable size leaves one eighth free at each edge.
    #[must_use]
    pub fn target(self, visible: Rect, current: Rect) -> Rect {
        let left = visible.x;
        let bottom = visible.y;
        let right = left + visible.width;
        let top = bottom + visible.height;
        let mid_x = left + visible.width / 2.0;
        let mid_y = bottom + visible.height / 2.0;
        // Share the cut coordinates: three independently rounded widths can miss the far edge.
        let third = visible.width / 3.0;
        let first = left + third;
        let second = left + 2.0 * third;
        let (x, end_x, y, end_y) = match self {
            Self::LeftHalf => (left, mid_x, bottom, top),
            Self::RightHalf => (mid_x, right, bottom, top),
            Self::TopHalf => (left, right, mid_y, top),
            Self::BottomHalf => (left, right, bottom, mid_y),
            Self::TopLeftQuarter => (left, mid_x, mid_y, top),
            Self::TopRightQuarter => (mid_x, right, mid_y, top),
            Self::BottomLeftQuarter => (left, mid_x, bottom, mid_y),
            Self::BottomRightQuarter => (mid_x, right, bottom, mid_y),
            Self::LeftThird => (left, first, bottom, top),
            Self::CenterThird => (first, second, bottom, top),
            Self::RightThird => (second, right, bottom, top),
            Self::LeftTwoThirds => (left, second, bottom, top),
            Self::RightTwoThirds => (first, right, bottom, top),
            Self::Maximize => return visible,
            Self::Center | Self::ReasonableSize => {
                let (width, height) = if self == Self::Center {
                    (
                        current.width.min(visible.width),
                        current.height.min(visible.height),
                    )
                } else {
                    (visible.width * 0.75, visible.height * 0.75)
                };
                return Rect {
                    x: left + (visible.width - width) / 2.0,
                    y: bottom + (visible.height - height) / 2.0,
                    width,
                    height,
                };
            }
        };
        Rect {
            x,
            y,
            width: end_x - x,
            height: end_y - y,
        }
    }
}

/// Session-only `WindowLayout` state (data-model.md): successive snaps share one restore point.
#[derive(Debug, Default)]
pub struct RestoreState {
    originals: HashMap<u64, Rect>,
}

impl RestoreState {
    pub fn capture_if_absent(&mut self, window: u64, frame: Rect) {
        self.originals.entry(window).or_insert(frame);
    }

    pub fn take(&mut self, window: u64) -> Option<Rect> {
        self.originals.remove(&window)
    }

    pub fn forget(&mut self, window: u64) {
        self.originals.remove(&window);
    }
}

#[cfg(test)]
mod tests {
    use super::{Layout::*, Rect, RestoreState};

    const VISIBLE: Rect = Rect {
        x: -1240.0,
        y: 32.0,
        width: 1200.0,
        height: 800.0,
    };
    const WINDOW: Rect = Rect {
        x: -850.0,
        y: 57.0,
        width: 600.0,
        height: 200.0,
    };

    #[test]
    fn layouts_use_the_visible_origin_and_extent() {
        for (layout, x, y, width, height) in [
            (LeftHalf, -1240.0, 32.0, 600.0, 800.0),
            (RightHalf, -640.0, 32.0, 600.0, 800.0),
            (TopHalf, -1240.0, 432.0, 1200.0, 400.0),
            (BottomHalf, -1240.0, 32.0, 1200.0, 400.0),
            (LeftTwoThirds, -1240.0, 32.0, 800.0, 800.0),
            (RightTwoThirds, -840.0, 32.0, 800.0, 800.0),
            (Center, -940.0, 332.0, 600.0, 200.0),
            (ReasonableSize, -1090.0, 132.0, 900.0, 600.0),
        ] {
            assert_eq!(
                layout.target(VISIBLE, WINDOW),
                Rect {
                    x,
                    y,
                    width,
                    height
                },
                "{layout:?}"
            );
        }
        assert_eq!(Maximize.target(VISIBLE, WINDOW), VISIBLE);
        assert_eq!(Center.target(WINDOW, VISIBLE), WINDOW);
    }

    #[test]
    fn thirds_meet_at_both_seams_even_when_the_width_is_indivisible() {
        let visible = Rect {
            width: 1001.0,
            ..VISIBLE
        };
        let mut edge = visible.x;
        for layout in [LeftThird, CenterThird, RightThird] {
            let tile = layout.target(visible, WINDOW);
            assert_eq!(
                (tile.x, tile.y, tile.height),
                (edge, visible.y, visible.height)
            );
            // Only the ideal width needs slack: subtracting two rounded global cuts
            // can cost a unit of precision at each cut's coordinate magnitude.
            assert!(
                (tile.width - visible.width / 3.0).abs() <= 2.0 * f64::EPSILON * visible.x.abs()
            );
            edge = tile.x + tile.width;
        }
        assert_eq!(edge.to_bits(), (visible.x + visible.width).to_bits());
    }

    #[test]
    fn four_quarters_tile_an_odd_sized_display_without_rounding_away_half_points() {
        let visible = Rect {
            width: 1001.0,
            height: 801.0,
            ..VISIBLE
        };
        for (layout, x, y) in [
            (BottomLeftQuarter, -1240.0, 32.0),
            (BottomRightQuarter, -739.5, 32.0),
            (TopLeftQuarter, -1240.0, 432.5),
            (TopRightQuarter, -739.5, 432.5),
        ] {
            assert_eq!(
                layout.target(visible, WINDOW),
                Rect {
                    x,
                    y,
                    width: 500.5,
                    height: 400.5
                }
            );
        }
    }

    #[test]
    fn restore_after_left_then_right_half_returns_the_frame_before_either_snap() {
        let mut state = RestoreState::default();
        let mut frame = WINDOW;
        for layout in [LeftHalf, RightHalf] {
            state.capture_if_absent(7, frame);
            frame = layout.target(VISIBLE, frame);
        }
        assert_eq!(state.take(7), Some(WINDOW));
        assert_eq!(state.take(7), None);
        state.capture_if_absent(7, frame);
        assert_eq!(state.take(7), Some(frame));
    }

    #[test]
    fn forgetting_a_closed_window_leaves_other_restore_points_intact() {
        let mut state = RestoreState::default();
        state.capture_if_absent(7, WINDOW);
        state.capture_if_absent(8, VISIBLE);
        state.forget(7);
        assert_eq!(state.take(7), None);
        assert_eq!(state.take(8), Some(VISIBLE));
    }
}
