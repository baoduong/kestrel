use kestrel_core::calc::{DecimalSeparator, evaluate};

#[test]
fn operators_obey_precedence_and_associativity() {
    for (query, expected) in [
        ("12 - 2 * 3 + 8 / 4", "8"),
        ("(12 - 2) * (3 + 1)", "40"),
        ("2^3^2", "512"),
        ("-2^2", "-4"),
        ("2^-2", "0.25"),
        ("24 / 4 / 2", "3"),
        ("200 * 12.5%", "25"),
        ("(20 + 5)%", "0.25"),
    ] {
        assert_eq!(evaluate(query).unwrap().plain, expected, "{query}");
    }
}

#[test]
fn typing_never_evaluates_an_unfinished_prefix() {
    let query = "((2*3)+4^2)";
    for end in 0..query.len() {
        assert!(evaluate(&query[..end]).is_none(), "{}", &query[..end]);
    }
    assert_eq!(evaluate(query).unwrap().plain, "22");
    for query in [
        "1+",
        "(2*3",
        "2+3)",
        "2+3x",
        "2 3",
        "2(3)",
        "1+2.",
        "2*1e-",
        "1 / (2-2)",
        "notes",
        "2+🪶",
    ] {
        assert!(evaluate(query).is_none(), "{query}");
    }
}

#[test]
fn deep_input_falls_back_without_exhausting_the_stack() {
    for query in [
        "(".repeat(100_000),
        "-".repeat(100_000),
        "2^".repeat(100_000),
    ] {
        assert!(evaluate(&query).is_none());
    }
}

#[test]
fn decimals_use_one_separator_and_clipboard_values_omit_units() {
    assert_eq!(evaluate("1,25 + 0,5").unwrap().display, "1,75");
    assert_eq!(
        DecimalSeparator::Comma.evaluate("1/2").unwrap().display,
        "0,5"
    );
    let answer = evaluate("1,5 kg to kg").unwrap();
    assert_eq!(answer.display, "1,5 kg");
    assert_eq!(answer.plain, "1,5");
    for query in ["1,2.3 + 4", "1,2,3 + 4", "(2, 3)", "1.2+3,4"] {
        assert!(evaluate(query).is_none(), "{query}");
    }
}

#[test]
fn extremes_remain_readable_and_preserve_their_meaning() {
    for (query, expected) in [("1e250 * 10", 1e251_f64), ("1e-250 / 10", 1e-251)] {
        let answer = evaluate(query).unwrap();
        assert!(answer.display.len() < 30 && answer.display.contains('e'));
        assert!((answer.plain.parse::<f64>().unwrap() / expected - 1.0).abs() < 1e-14);
    }
    for (query, expected) in [
        ("10^400", "Infinity"),
        ("-(10^400)", "-Infinity"),
        ("(-1)^0.5", "NaN"),
    ] {
        assert_eq!(evaluate(query).unwrap().display, expected);
    }
}

#[test]
fn conversions_match_known_values_in_both_directions() {
    for (quantity, source, target, expected) in [
        (12.0, "km", "miles", 7.456_454_306_848_007),
        (1.0, "lb", "kg", 0.453_592_37),
        (30.0, "c", "f", 86.0),
        (32.0, "f", "K", 273.15),
        (0.0, "K", "C", -273.15),
        (1.5, "GB", "MB", 1500.0),
        (90.0, "min", "hours", 1.5),
    ] {
        let answer = evaluate(&format!("{quantity}{source} to {target}")).unwrap();
        assert!(
            (answer.value - expected).abs() < 1e-10,
            "{source} to {target}"
        );
        assert_eq!(answer.display, format!("{} {target}", answer.plain));
        let back = evaluate(&format!("{} {target} in {source}", answer.plain)).unwrap();
        assert!(
            (back.value - quantity).abs() < 1e-10,
            "{target} to {source}"
        );
    }
}

#[test]
fn invalid_units_and_incomplete_conversions_fall_back() {
    for query in [
        "2 km to",
        "3 quux in kg",
        "1 m in s",
        "1 km in miles today",
        "2 USD in EUR",
        "1 Mb in MB",
    ] {
        assert!(evaluate(query).is_none(), "{query}");
    }
}
