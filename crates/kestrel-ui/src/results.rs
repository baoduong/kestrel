//! The result list.
//!
//! Deliberately not an `NSTableView`, which the plan named. A table earns its
//! complexity through cell reuse over hundreds of rows; this list shows at
//! most `VISIBLE_ROWS`. Fixed labels need no data source, no delegate kept
//! alive against AppKit's weak reference, and no `reloadData` — updating eight
//! strings is both less code and less work per keystroke.
//!
//! Revisit if the list ever scrolls.

mod spotlight;
pub use spotlight::{FileEmptyState, empty_state_for_query, empty_state_for_scope};

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSColor, NSFont, NSImageView, NSLineBreakMode, NSTextField, NSView, NSWorkspace,
};
use objc2_foundation::{
    MainThreadMarker, NSAttributedString, NSMutableAttributedString, NSPoint, NSRange, NSRect,
    NSSize, NSString,
};

pub const VISIBLE_ROWS: usize = 8;

const ROW_HEIGHT: f64 = 38.0;
const PADDING: f64 = 18.0;
const ICON_SIZE: f64 = 24.0;
const TITLE_FONT_SIZE: f64 = 17.0;
/// Headings sit above a group rather than in it, so they read as smaller.
const HEADER_FONT_SIZE: f64 = 12.0;
const SUBTITLE_FONT_SIZE: f64 = 13.0;
/// A calculation's result, large enough to be the thing you came for.
const ANSWER_FONT_SIZE: f64 = 28.0;
/// The pin mark beside a pinned row's title.
const PIN_SIZE: f64 = 11.0;
/// How far a heading sits above the floor of its slot: close to the group
/// it introduces, far from the one it follows.
const HEADING_BASELINE: f64 = 5.0;
/// Where a 28 pt label sits inside a 38 pt row so its text centres on the
/// same line as the 24 pt icon. It was 8 for titles and 10 for subtitles,
/// which put the words three points above the icon in every row.
/// One line of text at `size`, measured from the font rather than guessed.
///
/// `size + 4` was close enough at 13 and 17 pt that icons lined up, and
/// wrong at 28 pt, where it was shorter than the glyphs and pressed the
/// answer against the bottom of its own highlight.
fn line_height(size: f64) -> f64 {
    let font = NSFont::systemFontOfSize(size);
    let ascender = font.ascender();
    let descender = font.descender();
    // `descender` is negative, so this is the full ink box of one line.
    (ascender - descender).ceil()
}

/// Where a label of that size sits so its line centres on the row, level
/// with the 24 pt icon.
fn text_inset(size: f64) -> f64 {
    (ROW_HEIGHT - line_height(size)) / 2.0
}
/// The subtitle's own width; its right edge sits on the row's right margin.
const SUBTITLE_WIDTH: f64 = 240.0;
/// What the title gets: everything from the icon gutter to 12 pt short of
/// where the subtitle begins.
const TITLE_WIDTH: f64 = 680.0 - PADDING * 2.0 - ICON_SIZE - 12.0 - SUBTITLE_WIDTH - 12.0;

/// How much weight a row carries.
///
/// Every row was one size and one colour, so a sum, a question about
/// deleting things and a label on a group all read as an ordinary result.
/// The list draws the difference; callers only say which kind it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Emphasis {
    /// An ordinary result.
    Normal,
    /// A label on a group. Smaller, dimmer, and skipped by the arrow keys:
    /// a heading you can land on is one Return does nothing useful from.
    Heading,
    /// A calculation's result — the reason the panel was summoned, so it is
    /// drawn as the answer rather than as one more row.
    Answer,
    /// A question that must be answered before anything happens.
    Question,
    /// The choice that destroys something.
    Danger,
}

pub struct Row {
    pub emphasis: Emphasis,
    pub title: String,
    pub subtitle: Option<String>,
    /// Grapheme positions in `title` that the query matched, from the matcher.
    pub highlights: Vec<u32>,
    /// Whether the owner has pinned this. Drawn as a small mark after the
    /// title, because in a search there is no Favourites heading overhead
    /// to say so and the row would look like any other.
    pub pinned: bool,
    /// An SF Symbol to draw when there is no file icon, so a row without
    /// one keeps the same anatomy as a row with one instead of leaving a
    /// hole where the gutter is.
    pub symbol: Option<String>,
    /// Bundle path whose icon to show. Only the visible rows are ever loaded,
    /// so the cost is eight icons rather than one per installed application.
    pub icon_path: Option<String>,
}

pub struct ResultList {
    /// The hairline under the query field, drawn only when rows exist. With
    /// none, the footer's own rule is the only line the panel needs.
    rule: Retained<objc2_app_kit::NSBox>,
    /// Which rows are headings, so navigation can step over them.
    headers: Vec<bool>,
    /// One behind each row, filled only for the selected one.
    highlights: Vec<Retained<objc2_app_kit::NSBox>>,
    /// The pin mark after each row's title, hidden unless that row is one.
    pins: Vec<Retained<NSImageView>>,
    container: Retained<NSView>,
    icons: Vec<Retained<NSImageView>>,
    titles: Vec<Retained<NSTextField>>,
    subtitles: Vec<Retained<NSTextField>>,
    selected: usize,
    shown: usize,
    /// How many row slots are actually drawn into, which is not the same as
    /// `shown`: a message occupies a row and selects none. Sizing the panel
    /// from `shown` collapsed the empty state onto its own footer.
    occupied: usize,
}

impl ResultList {
    /// Paint the visible choices using the same row slots as the underlying results.
    pub fn set_actions<T: Copy>(&mut self, menu: &crate::actions::ActionMenu<T>) {
        let (page, selected) = menu.page();
        let rows: Vec<_> = page
            .iter()
            .map(|(title, _)| Row {
                emphasis: Emphasis::Normal,
                title: title.clone(),
                subtitle: None,
                highlights: Vec::new(),
                pinned: false,
                symbol: None,
                icon_path: None,
            })
            .collect();
        self.set_rows(&rows);
        self.select(selected);
    }

    #[must_use]
    pub fn new(mtm: MainThreadMarker, width: f64, height: f64) -> Self {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height));
        let container = NSView::initWithFrame(NSView::alloc(mtm), frame);

        let rule = objc2_app_kit::NSBox::initWithFrame(
            objc2_app_kit::NSBox::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, height - 1.0), NSSize::new(width, 1.0)),
        );
        rule.setBoxType(objc2_app_kit::NSBoxType::Custom);
        rule.setBorderWidth(0.0);
        rule.setTitlePosition(objc2_app_kit::NSTitlePosition::NoTitle);
        rule.setFillColor(&NSColor::separatorColor());
        rule.setHidden(true);
        container.addSubview(&rule);

        let mut highlights = Vec::with_capacity(VISIBLE_ROWS);
        let mut pins = Vec::with_capacity(VISIBLE_ROWS);
        let mut icons = Vec::with_capacity(VISIBLE_ROWS);
        let mut titles = Vec::with_capacity(VISIBLE_ROWS);
        let mut subtitles = Vec::with_capacity(VISIBLE_ROWS);

        for index in 0..VISIBLE_ROWS {
            // Rows are laid out from the top down, but AppKit's origin is at
            // the bottom left, so row 0 sits highest.
            let offset = f64::from(u32::try_from(index + 1).unwrap_or(0)) * ROW_HEIGHT;
            let y = height - offset;

            let highlight = objc2_app_kit::NSBox::initWithFrame(
                objc2_app_kit::NSBox::alloc(mtm),
                NSRect::new(
                    NSPoint::new(PADDING - 6.0, y + 2.0),
                    NSSize::new(width - (PADDING - 6.0) * 2.0, ROW_HEIGHT - 4.0),
                ),
            );
            highlight.setBoxType(objc2_app_kit::NSBoxType::Custom);
            highlight.setBorderWidth(0.0);
            highlight.setCornerRadius(6.0);
            highlight.setTitlePosition(objc2_app_kit::NSTitlePosition::NoTitle);
            highlight.setFillColor(&NSColor::clearColor());
            container.addSubview(&highlight);

            let icon_frame = NSRect::new(
                NSPoint::new(PADDING, y + 7.0),
                NSSize::new(ICON_SIZE, ICON_SIZE),
            );
            let icon = NSImageView::initWithFrame(NSImageView::alloc(mtm), icon_frame);

            // A title loses its end; a path loses its middle, which keeps the
            // volume root and the containing folder, the two parts that say
            // where the file actually is.
            let title = label(
                mtm,
                TITLE_WIDTH,
                y + text_inset(TITLE_FONT_SIZE),
                TITLE_FONT_SIZE,
                true,
                NSLineBreakMode::ByTruncatingTail,
            );
            title.setFrameOrigin(NSPoint::new(
                PADDING + ICON_SIZE + 12.0,
                y + text_inset(TITLE_FONT_SIZE),
            ));
            // Full contrast on every title. Dimming the unselected ones made
            // seven results out of eight read as disabled, and the selection
            // already has a fill of its own to say which is which.
            title.setTextColor(Some(&NSColor::labelColor()));
            // Right-aligned and ending where the row ends, so the two ends
            // of a row connect instead of reading as two unrelated lists
            // with a gap down the middle.
            let subtitle = label(
                mtm,
                SUBTITLE_WIDTH,
                y + text_inset(SUBTITLE_FONT_SIZE),
                SUBTITLE_FONT_SIZE,
                false,
                NSLineBreakMode::ByTruncatingMiddle,
            );
            subtitle.setAlignment(objc2_app_kit::NSTextAlignment::Right);
            subtitle.setTextColor(Some(&NSColor::tertiaryLabelColor()));
            // Anchored so its right edge lands on the row's right margin,
            // with a 12 pt gap guaranteed before the title's right edge.
            subtitle.setFrameOrigin(NSPoint::new(
                width - PADDING - SUBTITLE_WIDTH,
                y + text_inset(SUBTITLE_FONT_SIZE),
            ));

            container.addSubview(&icon);
            container.addSubview(&title);
            container.addSubview(&subtitle);
            let pin = NSImageView::initWithFrame(
                NSImageView::alloc(mtm),
                NSRect::new(NSPoint::new(0.0, y + 13.0), NSSize::new(PIN_SIZE, PIN_SIZE)),
            );
            pin.setImage(symbol_for(Some("pin.fill")).as_deref());
            pin.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
            pin.setHidden(true);
            container.addSubview(&pin);

            highlights.push(highlight);
            pins.push(pin);
            icons.push(icon);
            titles.push(title);
            subtitles.push(subtitle);
        }

        Self {
            rule,
            pins,
            headers: vec![false; VISIBLE_ROWS],
            highlights,
            container,
            icons,
            titles,
            subtitles,
            selected: 0,
            shown: 0,
            occupied: 0,
        }
    }

    #[must_use]
    pub fn view(&self) -> &NSView {
        &self.container
    }

    pub fn set_rows(&mut self, rows: &[Row]) {
        self.shown = rows.len().min(VISIBLE_ROWS);
        self.occupied = self.shown;
        self.rule.setHidden(self.shown == 0);
        self.indent_titles(true);
        for index in 0..VISIBLE_ROWS {
            self.headers[index] = rows
                .get(index)
                .is_some_and(|row| row.emphasis == Emphasis::Heading);
        }
        // Opening on a heading would make Return do nothing on first press.
        self.selected = (0..self.shown).find(|i| !self.headers[*i]).unwrap_or(0);

        for index in 0..VISIBLE_ROWS {
            if let Some(row) = rows.get(index) {
                let subtitle = row.subtitle.clone().unwrap_or_default();
                self.subtitles[index].setStringValue(&NSString::from_str(&subtitle));
                let (font, colour) = style_for(row.emphasis);
                self.titles[index].setFont(Some(&font));
                self.titles[index].setTextColor(Some(&colour));
                // The frame follows the font. Setting one without the other
                // is what put the answer on the floor of its own row.
                let size = font_size_for(row.emphasis);
                let row_y = self.container.frame().size.height
                    - f64::from(u32::try_from(index + 1).unwrap_or(0)) * ROW_HEIGHT;
                let frame = self.titles[index].frame();
                self.titles[index].setFrame(NSRect::new(
                    NSPoint::new(frame.origin.x, row_y + inset_for(row.emphasis)),
                    NSSize::new(frame.size.width, line_height(size)),
                ));

                if row.emphasis == Emphasis::Normal {
                    // Only an ordinary result has matched characters to
                    // mark; every other kind is text the caller wrote.
                    let attributed = highlighted(&row.title, &row.highlights);
                    self.titles[index].setAttributedStringValue(&attributed);
                } else {
                    self.titles[index].setStringValue(&NSString::from_str(&row.title));
                }

                // A heading, a question and an answer are text, not things
                // with a picture. Everything else shows whatever it has.
                let wants_icon = !matches!(
                    row.emphasis,
                    Emphasis::Heading | Emphasis::Question | Emphasis::Answer
                );
                let image = wants_icon
                    .then(|| {
                        icon_for(row.icon_path.as_deref())
                            .or_else(|| symbol_for(row.symbol.as_deref()))
                    })
                    .flatten();
                self.icons[index].setImage(image.as_deref());
                // A heading labels the group, so it starts where the panel
                // starts. Only a result's title belongs past the icon.
                // Indent for an icon that is actually there. Keying this
                // off the row's kind instead left Cancel — an ordinary row
                // with nothing to show — sitting in a gutter of its own.
                let title_x = if image.is_some() {
                    PADDING + ICON_SIZE + 12.0
                } else {
                    PADDING
                };
                let title_y = self.titles[index].frame().origin.y;
                self.titles[index].setFrameOrigin(NSPoint::new(title_x, title_y));

                self.place_pin(index, row);
            } else {
                self.subtitles[index].setStringValue(&NSString::from_str(""));
                self.titles[index].setStringValue(&NSString::from_str(""));
                self.icons[index].setImage(None);
                // Cleared with the rest: a pin from a longer list stayed on
                // screen and floated over whatever came next.
                self.pins[index].setHidden(true);
            }
        }
        self.paint_selection();
    }

    /// Puts every row back to plain body text with nothing beside it.
    ///
    /// `set_rows` leaves a row styled for whatever it last held, and the
    /// message states write text without restoring any of it — so a plain
    /// "No matches" shown after a calculation inherited the answer's 28 pt
    /// font and the frame that went with it.
    fn reset_rows(&self) {
        let height = self.container.frame().size.height;
        for pin in &self.pins {
            // The message states cleared icons and text and left these, so
            // a pin outlived the list it belonged to. The short empty-state
            // panel then drew it over the footer, beside "Applications".
            pin.setHidden(true);
        }
        for (index, title) in self.titles.iter().enumerate() {
            let (font, colour) = style_for(Emphasis::Normal);
            title.setFont(Some(&font));
            title.setTextColor(Some(&colour));
            let row_y = height - f64::from(u32::try_from(index + 1).unwrap_or(0)) * ROW_HEIGHT;
            let frame = title.frame();
            title.setFrame(NSRect::new(
                NSPoint::new(frame.origin.x, row_y + text_inset(TITLE_FONT_SIZE)),
                NSSize::new(frame.size.width, line_height(TITLE_FONT_SIZE)),
            ));
        }
    }

    /// Shows a message in place of results, for the empty state.
    pub fn set_message(&mut self, message: &str) {
        self.shown = 0;
        self.reset_rows();
        // Selects nothing, but occupies the row it is drawn into.
        self.occupied = 1;
        self.selected = 0;
        self.indent_titles(false);
        for index in 0..VISIBLE_ROWS {
            self.subtitles[index].setStringValue(&NSString::from_str(""));
            self.icons[index].setImage(None);
            let text = if index == 0 { message } else { "" };
            self.titles[index].setStringValue(&NSString::from_str(text));
        }
        self.paint_selection();
    }

    /// Lays an extension's answer across the rows so it can be read.
    ///
    /// A row is a result, and a result is one line — right until an
    /// extension answers with a sentence. Put through the usual path the
    /// translation of a long sentence arrived truncated at the width of a
    /// title column, which is the one thing the owner must be able to read
    /// before deciding whether to paste it.
    ///
    /// Wrapped at word boundaries into the full panel width, and silently
    /// cut after the last row: the whole answer is still on the pasteboard
    /// and in the selection, and a scrolling result list is a different
    /// feature.
    pub fn set_answer(&mut self, answer: &str) {
        const CHARS_PER_ROW: usize = 76;

        self.shown = 0;
        self.reset_rows();
        self.selected = 0;
        self.indent_titles(false);
        for title in &self.titles {
            let frame = title.frame();
            title.setFrameSize(NSSize::new(
                self.container.frame().size.width - PADDING * 2.0,
                frame.size.height,
            ));
        }

        let lines = wrap(answer, CHARS_PER_ROW);
        // One row per wrapped line, so the panel is as tall as the answer
        // rather than collapsing onto its own footer.
        self.occupied = lines.len().clamp(1, VISIBLE_ROWS);
        for index in 0..VISIBLE_ROWS {
            self.icons[index].setImage(None);
            self.subtitles[index].setStringValue(&NSString::from_str(""));
            let line = lines.get(index).map_or("", String::as_str);
            self.titles[index].setStringValue(&NSString::from_str(line));
        }
        self.paint_selection();
    }

    /// Shows one of the four file-search empty states (T137), two lines:
    /// what is going on, then what to do about it. `set_message` collapses
    /// to one line because the generic FR-008 empty state has one answer
    /// ("try a different query"); the Spotlight states do not all share that
    /// answer, so flattening them onto `set_message` would hide which one
    /// applies and erase the only thing that distinguishes them.
    pub fn set_file_search_state(&mut self, state: FileEmptyState) {
        self.set_two_line_message(state.headline(), state.remedy());
    }

    /// Shows a headline and, beneath it, what to do about it.
    ///
    /// The second line is the whole point: "indexing is off for this volume"
    /// and "the folder cannot be read" are the same shrug without the
    /// sentence that says where to go and what to turn on.
    pub fn set_two_line_message(&mut self, headline: &str, remedy: &str) {
        self.shown = 0;
        self.reset_rows();
        self.occupied = 1;
        self.selected = 0;
        self.indent_titles(false);
        for index in 0..VISIBLE_ROWS {
            self.icons[index].setImage(None);
            let (title, subtitle) = if index == 0 {
                (headline, remedy)
            } else {
                ("", "")
            };
            self.titles[index].setStringValue(&NSString::from_str(title));
            self.subtitles[index].setStringValue(&NSString::from_str(subtitle));
        }
        self.paint_selection();
    }

    pub fn move_down(&mut self) {
        self.step(1);
    }

    pub fn move_up(&mut self) {
        self.step(-1);
    }

    /// Moves the selection, wrapping, and never resting on a heading.
    ///
    /// Bounded by the row count so a list that is all headings cannot spin
    /// here forever.
    fn step(&mut self, by: isize) {
        if self.shown == 0 {
            return;
        }
        let count = self.shown;
        let mut index = self.selected;
        for _ in 0..count {
            index = usize::try_from(
                (isize::try_from(index).unwrap_or(0) + by)
                    .rem_euclid(isize::try_from(count).unwrap_or(1)),
            )
            .unwrap_or(0);
            if !self.headers[index] {
                self.selected = index;
                self.paint_selection();
                return;
            }
        }
    }

    /// How tall the rows area needs to be for what is on screen.
    ///
    /// The panel asks this to size itself, so a one-row answer gets a
    /// one-row panel instead of eight rows of empty.
    #[must_use]
    pub fn content_height(&self) -> f64 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "at most VISIBLE_ROWS, which is 8"
        )]
        let rows = self.occupied.min(VISIBLE_ROWS) as f64;
        rows * ROW_HEIGHT
    }

    /// Puts the pin mark just past the end of the title's drawn text.
    ///
    /// Measured rather than set at a fixed column: at a fixed one it floats
    /// away from short titles and reads as belonging to the subtitle.
    fn place_pin(&self, index: usize, row: &Row) {
        let pin = &self.pins[index];
        if !row.pinned {
            pin.setHidden(true);
            return;
        }
        // Asking the field how wide its text wants to be: objc2 exports
        // neither NSAttributedString::size nor sizeWithAttributes.
        let drawn = self.titles[index]
            .sizeThatFits(NSSize::new(TITLE_WIDTH, ROW_HEIGHT))
            .width;
        let title_x = self.titles[index].frame().origin.x;
        let limit = title_x + TITLE_WIDTH - PIN_SIZE;
        let y = pin.frame().origin.y;
        pin.setFrameOrigin(NSPoint::new((title_x + drawn + 6.0).min(limit), y));
        pin.setHidden(false);
    }

    /// Moves the selection to a row chosen by the caller rather than by the
    /// arrow keys.
    ///
    /// The confirmation gate tracks its own answer, so without this the
    /// tint stayed on row zero while the answer moved underneath it — which
    /// is why the gate used to draw its own radio marks.
    pub fn select(&mut self, index: usize) {
        if index < self.shown && !self.headers[index] {
            self.selected = index;
            self.paint_selection();
        }
    }

    #[must_use]
    pub fn selected(&self) -> Option<usize> {
        (self.shown > 0 && !self.headers[self.selected]).then_some(self.selected)
    }

    /// Moves the titles in or out of the icon gutter.
    ///
    /// A message has no icon, so leaving it in the gutter indents it like a
    /// result whose icon failed to load rather than reading as a statement
    /// about the search.
    fn indent_titles(&self, for_rows: bool) {
        let x = if for_rows {
            PADDING + ICON_SIZE + 12.0
        } else {
            PADDING
        };
        for title in &self.titles {
            let y = title.frame().origin.y;
            title.setFrameOrigin(NSPoint::new(x, y));
        }
    }

    /// Selection is a filled bar behind the row.
    ///
    /// It was text colour until the owner reported being unable to tell
    /// which row was active, and could not have worked: a title is set with
    /// `setAttributedStringValue`, and an attributed string carries its own
    /// colours, so `setTextColor` on the field was never going to reach it.
    /// The bar does not depend on how the text was set.
    fn paint_selection(&self) {
        for index in 0..VISIBLE_ROWS {
            let active = index == self.selected && index < self.shown && !self.headers[index];
            let fill = if active {
                // The unemphasised selection, not the accent one. The
                // accent is a strong blue that needs white text, and a
                // title here is an attributed string whose colours cannot
                // be overridden from the field — so the fill has to be
                // something the existing text stays readable on.
                // The unemphasised grey disappears into this material. The
                // accent at a fifth reads as a selection and still leaves
                // label-coloured text legible on top of it.
                NSColor::controlAccentColor().colorWithAlphaComponent(0.20)
            } else {
                NSColor::clearColor()
            };
            self.highlights[index].setFillColor(&fill);
        }
    }
}

/// Breaks text into lines of at most `width` characters, at spaces where
/// there is one and mid-word only when a single word is longer than a line.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let candidate =
                line.chars().count() + usize::from(!line.is_empty()) + word.chars().count();
            if !line.is_empty() && candidate > width {
                lines.push(std::mem::take(&mut line));
            }
            if word.chars().count() > width {
                // One unbroken word longer than a row: cut it rather than
                // let it push everything after it off the end.
                for chunk in word.chars().collect::<Vec<_>>().chunks(width) {
                    lines.push(chunk.iter().collect());
                }
                continue;
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines
}

/// The font and colour one kind of row is drawn in.
/// Where this kind of row's label sits in its slot.
///
/// Everything is centred except a heading, which belongs to the group
/// underneath it. Centred, it sat the same distance from the row above as
/// from the one below and read as separating them rather than introducing
/// one, so it is weighted low in its own slot.
fn inset_for(emphasis: Emphasis) -> f64 {
    let size = font_size_for(emphasis);
    if emphasis == Emphasis::Heading {
        HEADING_BASELINE
    } else {
        text_inset(size)
    }
}

/// The size `style_for` draws this kind of row at.
///
/// A label's frame is built for one size and its font set to another, so
/// the two have to be derived from the same place: a 28 pt answer left in a
/// 17 pt frame overflowed and was pressed against the bottom of its row.
const fn font_size_for(emphasis: Emphasis) -> f64 {
    match emphasis {
        Emphasis::Heading => HEADER_FONT_SIZE,
        Emphasis::Answer => ANSWER_FONT_SIZE,
        Emphasis::Normal | Emphasis::Question | Emphasis::Danger => TITLE_FONT_SIZE,
    }
}

fn style_for(emphasis: Emphasis) -> (Retained<NSFont>, Retained<NSColor>) {
    match emphasis {
        Emphasis::Normal => (
            NSFont::systemFontOfSize(TITLE_FONT_SIZE),
            NSColor::labelColor(),
        ),
        Emphasis::Heading => (
            NSFont::systemFontOfSize(HEADER_FONT_SIZE),
            NSColor::secondaryLabelColor(),
        ),
        // Tabular figures, so a result that updates on every keystroke does
        // not shuffle sideways as its digits change width. This was written
        // as impossible — objc2 does export the constructor, behind the
        // NSFontDescriptor feature the crate was not asking for.
        //
        // SAFETY: NSFontWeightRegular is a CGFloat constant exported by
        // AppKit, read on the main thread as every caller of style_for is.
        Emphasis::Answer => (
            NSFont::monospacedDigitSystemFontOfSize_weight(ANSWER_FONT_SIZE, unsafe {
                objc2_app_kit::NSFontWeightRegular
            }),
            NSColor::labelColor(),
        ),
        Emphasis::Question => (
            NSFont::boldSystemFontOfSize(TITLE_FONT_SIZE),
            NSColor::labelColor(),
        ),
        Emphasis::Danger => (
            NSFont::systemFontOfSize(TITLE_FONT_SIZE),
            NSColor::systemRedColor(),
        ),
    }
}

/// Builds the title with matched characters drawn in the accent colour.
///
/// Positions arrive as grapheme offsets but `NSAttributedString` ranges are in
/// UTF-16 code units, so each position is converted through the actual string.
/// Skipping that step miscolours every title containing a non-ASCII character,
/// which on a Vietnamese system is most of them.
fn highlighted(title: &str, positions: &[u32]) -> Retained<NSAttributedString> {
    let full = NSString::from_str(title);
    let attributed = NSMutableAttributedString::from_nsstring(&full);

    if positions.is_empty() {
        return attributed.into_super();
    }

    let mut utf16_offset = 0usize;
    let mut marks: Vec<(usize, usize)> = Vec::with_capacity(positions.len());
    for (index, grapheme) in title.chars().enumerate() {
        let width = grapheme.len_utf16();
        if positions.contains(&u32::try_from(index).unwrap_or(u32::MAX)) {
            marks.push((utf16_offset, width));
        }
        utf16_offset += width;
    }

    // Weight rather than colour. Accent-blue text on the accent-tinted
    // selection loses contrast exactly on the row that matters most, and
    // Spotlight marks its matches the same way.
    let bold = NSFont::boldSystemFontOfSize(TITLE_FONT_SIZE);
    for (location, length) in marks {
        let range = NSRange { location, length };
        // SAFETY: every range is counted in UTF-16 units from the same
        // string this attributed string was built from.
        unsafe {
            attributed.addAttribute_value_range(objc2_app_kit::NSFontAttributeName, &bold, range);
        }
    }

    attributed.into_super()
}

/// An SF Symbol, for rows with no file of their own to show.
fn symbol_for(name: Option<&str>) -> Option<Retained<objc2_app_kit::NSImage>> {
    let name = name?;
    objc2_app_kit::NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        None,
    )
}

fn icon_for(path: Option<&str>) -> Option<Retained<objc2_app_kit::NSImage>> {
    let path = path?;
    let path = NSString::from_str(path);

    // An image file is meant to be shown, not represented. `iconForFile`
    // answers for anything, which is why it is the fallback and not the
    // first try: handed a PNG it returns the icon macOS uses for PNG
    // documents, so every extension declaring one would show the same
    // picture of a file.
    if let Some(image) = objc2_app_kit::NSImage::initWithContentsOfFile(
        <objc2_app_kit::NSImage as objc2::AllocAnyThread>::alloc(),
        &path,
    ) {
        return Some(image);
    }

    let workspace = NSWorkspace::sharedWorkspace();
    Some(workspace.iconForFile(&path))
}

fn label(
    mtm: MainThreadMarker,
    width: f64,
    y: f64,
    size: f64,
    leading: bool,
    truncation: NSLineBreakMode,
) -> Retained<NSTextField> {
    let x = if leading { PADDING } else { 0.0 };
    // One line tall, so centring the field centres the glyphs. A field
    // taller than its text draws that text at the top of itself, which put
    // every title above its own icon no matter where the frame was placed.
    let frame = NSRect::new(NSPoint::new(x, y), NSSize::new(width, line_height(size)));
    let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), frame);

    field.setBezeled(false);
    field.setDrawsBackground(false);
    field.setEditable(false);
    field.setSelectable(false);
    field.setFont(Some(&NSFont::systemFontOfSize(size)));
    field.setTextColor(Some(&NSColor::secondaryLabelColor()));
    // Without these a label that does not fit is cut at whatever character
    // lands on the edge, with nothing to say it was cut — a path ending in
    // "/Downloads/session-" reads as a real name.
    field.setUsesSingleLineMode(true);
    field.setLineBreakMode(truncation);
    field
}

#[cfg(test)]
mod tests {
    use super::wrap;

    #[test]
    fn an_answer_wraps_at_words_and_keeps_every_one() {
        // A long translation arrived cut at the width of a title column,
        // which is the one thing the owner must read before pasting it.
        let answer = "Điều này là dự kiến. Thành phần Hydraulic là một phần của \
                      hệ thống và nó cần được kiểm tra lại trước khi chạy.";
        let lines = wrap(answer, 30);

        assert!(
            lines.len() > 1,
            "a long answer must occupy more than one line"
        );
        for line in &lines {
            assert!(
                line.chars().count() <= 30,
                "{line:?} is wider than the row it goes in"
            );
        }
        let rejoined = lines.join(" ");
        for word in answer.split_whitespace() {
            assert!(rejoined.contains(word), "{word:?} was lost in wrapping");
        }
    }

    #[test]
    fn a_word_longer_than_a_row_is_cut_rather_than_overflowing() {
        // Otherwise one unbroken token pushes the rest of the answer off
        // the end, which hides more than it shows.
        let lines = wrap(&"x".repeat(25), 10);
        assert_eq!(lines.len(), 3);
        assert!(lines.iter().all(|line| line.chars().count() <= 10));
    }
}
