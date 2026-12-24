//! Photographs the real panel so its author can look at it.
//!
//! Every visual defect in this project was found by the owner sending a
//! screenshot. `check.sh` and the test suite draw no pixels, so a change
//! that compiles, passes and renders wrong is indistinguishable from one
//! that renders right — which is how a title ended up three points above
//! its icon in every row, and how the footer's keys sat mid-bar.
//!
//! This builds the same `Panel` and `ResultList` the launcher does, fills
//! them with known content, shows them, and captures the window to a file.
//! Compare the result against `figcraft/kestrel-concept.png`.
//!
//! Usage: `cargo run --release -p kestrel-bench --bin capture_panel`
//! Writes one PNG per state into `figcraft/shot-*.png`.

use std::process::Command;
use std::time::Duration;

use kestrel_ui::panel::Panel;
use kestrel_ui::results::{Emphasis, ResultList, Row};
use kestrel_ui::runloop;
use objc2_foundation::MainThreadMarker;

const OUT: &str = "figcraft";

fn row(title: &str, subtitle: &str, symbol: &str, pinned: bool) -> Row {
    Row {
        emphasis: Emphasis::Normal,
        title: title.to_owned(),
        subtitle: Some(subtitle.to_owned()),
        highlights: Vec::new(),
        pinned,
        symbol: Some(symbol.to_owned()),
        icon_path: None,
    }
}

fn heading(title: &str) -> Row {
    Row {
        emphasis: Emphasis::Heading,
        title: title.to_owned(),
        subtitle: None,
        highlights: Vec::new(),
        pinned: false,
        symbol: None,
        icon_path: None,
    }
}

/// Shows the panel, lets the window server catch up, and captures it.
fn shoot(mtm: MainThreadMarker, panel: &Panel, field: &kestrel_ui::search::QueryField, name: &str) {
    // The panel takes key focus when shown, so anything typed at the
    // terminal while this runs lands in the query and ends up in the
    // capture. Evidence has to be the same every run.
    field.clear();
    panel.show(mtm);
    // The window server needs turns of this run loop before it has drawn
    // what was just asked for; capturing immediately photographs the frame
    // before the change.
    runloop::pump_until(mtm, Duration::from_millis(700));

    let number = panel.window().windowNumber();
    let path = format!("{OUT}/shot-{name}.png");
    let status = Command::new("/usr/sbin/screencapture")
        .args(["-o", "-x", &format!("-l{number}"), &path])
        .status();
    match status {
        Ok(status) if status.success() => println!("  {path}"),
        Ok(status) => println!("  FAIL {path}: screencapture exited {status:?}"),
        Err(error) => println!("  FAIL {path}: {error}"),
    }
}

/// The launcher's own arithmetic, so a capture is laid out the way the
/// running panel is rather than the way this file guesses.
fn place(
    mtm: MainThreadMarker,
    panel: &Panel,
    list: &ResultList,
    field: &kestrel_ui::search::QueryField,
    rows: f64,
) {
    let bottom = Panel::rows_bottom();
    list.view().setFrameOrigin(objc2_foundation::NSPoint::new(
        0.0,
        bottom + rows - 38.0 * 8.0,
    ));
    let inset = field.inset_in(kestrel_ui::panel::QUERY_HEIGHT);
    field.view().setFrameOrigin(objc2_foundation::NSPoint::new(
        18.0,
        bottom + rows + kestrel_ui::panel::GAP + inset,
    ));
    panel.set_content_height(mtm, rows);
}

fn show_actions(list: &mut ResultList, panel: &Panel) {
    let mut menu =
        kestrel_ui::actions::ActionMenu::new(vec![("Open".into(), ()), ("Unpin".into(), ())])
            .expect("two actions");
    menu.handle(kestrel_ui::search::Command::MoveDown);
    list.set_actions(&menu);
    panel.set_footer(
        "Zentty",
        &[("↑↓", "Move"), ("↩", "Choose"), ("Esc", "Cancel")],
    );
}

fn main() {
    let mtm = MainThreadMarker::new().expect("probes run on the main thread");
    let _ = std::fs::create_dir_all(OUT);

    let field = kestrel_ui::search::QueryField::new(mtm, 680.0 - 36.0);
    let panel = Panel::new(mtm, field.shared());
    panel.content_view().addSubview(field.view());
    let mut list = ResultList::new(mtm, 680.0, 38.0 * 8.0);
    panel.content_view().addSubview(list.view());
    panel.raise_footer();

    println!("Captured:");
    let capture = |list: &ResultList, name: &str| {
        place(mtm, &panel, list, &field, list.content_height());
        shoot(mtm, &panel, &field, name);
    };

    list.set_rows(&[
        heading("Favourites"),
        row("Zentty", "be.zenjoy.zentty", "app.badge", true),
        heading("Suggestions"),
        row("Passwords", "com.apple.Passwords", "key.fill", false),
        row("TextEdit", "com.apple.TextEdit", "doc.text", false),
    ]);
    panel.set_footer(
        "Applications",
        &[("⌘K", "Actions"), ("⌘↩", "Unpin"), ("↩", "Open")],
    );
    capture(&list, "favourites");

    show_actions(&mut list, &panel);
    capture(&list, "actions");

    list.set_message("No matches");
    panel.set_footer("Applications", &[]);
    capture(&list, "no-matches");

    list.set_rows(&[Row {
        emphasis: Emphasis::Answer,
        title: "84".to_owned(),
        subtitle: Some("12 * 7".to_owned()),
        highlights: Vec::new(),
        pinned: false,
        symbol: Some("equal".to_owned()),
        icon_path: None,
    }]);
    panel.set_footer("Calculator", &[("↩", "Copy")]);
    capture(&list, "calculation");

    list.set_rows(&[
        Row {
            emphasis: Emphasis::Question,
            title: "Empty Trash?".to_owned(),
            subtitle: None,
            highlights: Vec::new(),
            pinned: false,
            symbol: None,
            icon_path: None,
        },
        Row {
            emphasis: Emphasis::Normal,
            title: "Cancel".to_owned(),
            subtitle: None,
            highlights: Vec::new(),
            pinned: false,
            symbol: None,
            icon_path: None,
        },
        Row {
            emphasis: Emphasis::Danger,
            title: "Confirm".to_owned(),
            subtitle: None,
            highlights: Vec::new(),
            pinned: false,
            symbol: Some("trash".to_owned()),
            icon_path: None,
        },
    ]);
    list.select(1);
    panel.set_footer(
        "Empty Trash",
        &[("↑↓", "Move"), ("↩", "Choose"), ("Esc", "Cancel")],
    );
    capture(&list, "gate");

    // Tabular figures or not: with a proportional face "1111" is visibly
    // narrower than "8888", with tabular ones they are the same width.
    let digits = |text: &str| Row {
        emphasis: Emphasis::Answer,
        title: text.to_owned(),
        subtitle: None,
        highlights: Vec::new(),
        pinned: false,
        symbol: None,
        icon_path: None,
    };
    list.set_rows(&[digits("1111"), digits("8888")]);
    panel.set_footer("Calculator", &[("↩", "Copy")]);
    capture(&list, "tabular-figures");

    // A message straight after an answer: proves the 28 pt styling does not
    // survive into the state that follows it.
    list.set_message("No matches");
    panel.set_footer("Applications", &[]);
    capture(&list, "message-after-answer");

    panel.hide();
    println!("\nCompare against figcraft/kestrel-concept.png");
}
