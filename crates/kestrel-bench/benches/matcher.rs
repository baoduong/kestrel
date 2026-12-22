//! Spike S-03: is a synchronous full-corpus match actually sub-millisecond?
//!
//! Research decision D-10 chose `nucleo-matcher` used directly over the
//! threaded `nucleo` wrapper, on the reasoning that Kestrel's corpus is ~500
//! items rather than the millions `nucleo` is built for, so threads and a
//! notify callback would be complexity with no payoff.
//!
//! That reasoning is only sound if a full synchronous pass is cheap enough to
//! run on every keystroke inside SC-002's 50 ms budget. This measures it.

use criterion::{Criterion, criterion_group, criterion_main};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher};
use std::hint::black_box;

const CORPUS: usize = 500;

/// Stands in for an installed-application set: real-world names are short,
/// mixed-case, and share prefixes, which is the shape that actually stresses a
/// fuzzy matcher.
fn corpus() -> Vec<String> {
    let bases = [
        "Safari",
        "Terminal",
        "Xcode",
        "Activity Monitor",
        "System Settings",
        "Visual Studio Code",
        "Notes",
        "Reminders",
        "Calendar",
        "Mail",
        "Preview",
        "Disk Utility",
        "Keychain Access",
        "Font Book",
        "Console",
    ];
    (0..CORPUS)
        .map(|i| format!("{} {}", bases[i % bases.len()], i / bases.len()))
        .collect()
}

fn full_pass(matcher: &mut Matcher, items: &[String], query: &str) -> usize {
    let pattern = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
    pattern.match_list(items, matcher).len()
}

fn bench_matcher(c: &mut Criterion) {
    let items = corpus();
    let mut matcher = Matcher::new(Config::DEFAULT);

    let mut group = c.benchmark_group("full_corpus_pass");

    // Each query length is a distinct keystroke in the same typing session, so
    // the per-length cost is what the user actually feels while typing.
    for query in ["s", "sa", "saf", "safa", "safari"] {
        group.bench_function(format!("len_{}", query.len()), |b| {
            b.iter(|| black_box(full_pass(&mut matcher, &items, black_box(query))));
        });
    }

    // A query matching nothing still walks the whole corpus, so it is the
    // worst case for a pass that cannot stop early.
    group.bench_function("no_match", |b| {
        b.iter(|| black_box(full_pass(&mut matcher, &items, black_box("zzzqqqxxx"))));
    });

    group.finish();
}

criterion_group!(benches, bench_matcher);
criterion_main!(benches);
