use kestrel_core::snippets::{SnippetContext, resolve};

const CONTEXT: SnippetContext<'static> = SnippetContext {
    date: "22/12/2026",
    time: "09:15",
    clipboard: "Việt",
};

#[test]
fn substitutes_caller_values_and_handles_adjacent_placeholders() {
    for (body, expected, caret) in [
        ("{date}", "22/12/2026", 10),
        ("{time}", "09:15", 5),
        ("{clipboard}", "Việt", 4),
        (
            "{date} {time}{clipboard}{cursor}!",
            "22/12/2026 09:15Việt!",
            20,
        ),
    ] {
        let result = resolve(body, &CONTEXT);
        assert_eq!(
            (result.text.as_str(), result.caret_utf16),
            (expected, caret)
        );
    }
}

#[test]
fn first_cursor_sets_the_caret_and_all_markers_disappear() {
    for (body, expected, caret) in [
        ("{cursor}", "", 0),
        ("{cursor}ab", "ab", 0),
        ("a{cursor}b", "ab", 1),
        ("ab{cursor}", "ab", 2),
        ("ab", "ab", 2),
        ("a{cursor}b{cursor}c", "abc", 1),
        ("", "", 0),
    ] {
        let result = resolve(body, &CONTEXT);
        assert_eq!(
            (result.text.as_str(), result.caret_utf16),
            (expected, caret)
        );
    }
}

#[test]
fn preserves_unknown_placeholders_and_unmatched_braces() {
    let result = resolve("}{foo}{Date}{date}{unfinished{", &CONTEXT);
    assert_eq!(result.text, "}{foo}{Date}22/12/2026{unfinished{");
}

#[test]
fn counts_utf16_units_after_inserting_clipboard_text_verbatim() {
    let context = SnippetContext {
        clipboard: "\u{1f680}{cursor}",
        ..CONTEXT
    };
    let result = resolve("Chào {clipboard}{cursor} bạn", &context);
    assert_eq!(result.text, "Chào \u{1f680}{cursor} bạn");
    assert_eq!(result.caret_utf16, 15);
}
