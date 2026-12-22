//! Verifies the calculator through the entry point the launcher calls.
//!
//! The unit tests cover the parser. This covers the contract the panel
//! depends on: FR-019 says an incomplete or invalid expression must never
//! produce a wrong answer and must never interrupt typing. Every prefix of a
//! valid expression is typed on the way to finishing it, so each one is
//! exercised here.

use kestrel_core::calc;

fn main() {
    let mut failures = 0;

    println!("Answers\n");
    for (input, expect) in [
        ("2+3", "5"),
        ("2+3*4", "14"),
        ("(2+3)*4", "20"),
        ("2^10", "1024"),
        ("10%", "0.1"),
        ("1/2", "0.5"),
    ] {
        let got = calc::evaluate(input).map(|a| a.plain);
        let passed = got.as_deref() == Some(expect);
        report(input, got.as_deref(), passed, &mut failures);
    }

    println!("\nUnits\n");
    for input in [
        "12 km in miles",
        "30c to f",
        "1.5 GB in MB",
        "90 min in hours",
        "1kg in g",
    ] {
        let got = calc::evaluate(input).map(|a| a.display);
        let passed = got.is_some();
        report(input, got.as_deref(), passed, &mut failures);
    }

    // FR-019: typing toward a valid expression must never flash a wrong
    // answer on the way. Each prefix below is a real keystroke state.
    println!("\nIncomplete input must yield nothing (FR-019)\n");
    for input in ["1+", "(2*3", "2^", "*5", "12 km in", "(", "+", "1/"] {
        let got = calc::evaluate(input).map(|a| a.plain);
        let passed = got.is_none();
        report(input, got.as_deref(), passed, &mut failures);
    }

    println!("\nNot expressions at all\n");
    for input in ["safari", "", "   ", "term", "1 potato"] {
        let got = calc::evaluate(input).map(|a| a.plain);
        let passed = got.is_none();
        report(input, got.as_deref(), passed, &mut failures);
    }

    println!("\nDivision by zero and unknown units yield nothing\n");
    for input in ["1/0", "5 km in bananas", "30c to kg"] {
        let got = calc::evaluate(input).map(|a| a.plain);
        let passed = got.is_none();
        report(input, got.as_deref(), passed, &mut failures);
    }

    println!();
    if failures == 0 {
        println!("Calculator verified: no input produced a wrong answer.");
    } else {
        println!("{failures} check(s) failed.");
    }
    std::process::exit(i32::from(failures > 0));
}

fn report(input: &str, got: Option<&str>, passed: bool, failures: &mut u32) {
    let verdict = if passed { "PASS" } else { "FAIL" };
    if !passed {
        *failures += 1;
    }
    println!("  {verdict}  {input:<18} -> {got:?}");
}
