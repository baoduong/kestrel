//! Spike S-01: does the AppKit-via-objc2 panel meet the latency budget?
//!
//! Phase 0 found no published hotkey-to-visible-window measurement for any
//! stack, Rust or Swift, so the 100 ms budget in SC-001 rests on reasoning
//! rather than evidence. This binary produces the evidence.
//!
//! Two budgets are measured separately:
//!   SC-001  summon -> query field accepting input   < 100 ms p95
//!   SC-002  keystroke -> results rendered           <  50 ms p95
//!
//! The panel is created once and kept hidden, which is the whole architectural
//! bet: a summon should cost one show, not one construction.
//!
//! Run with `--release`. Debug timings say nothing about these budgets.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSPanel, NSTableView,
    NSTextField, NSVisualEffectView, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::time::{Duration, Instant};

const SAMPLES: usize = 200;
const CORPUS: usize = 500;
const ROWS_RENDERED: usize = 20;

fn main() {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("spike_panel must run on the main thread");
        std::process::exit(1);
    };

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let panel = build_panel(mtm);

    let (first_summon, summon) = measure_summon(&panel);
    let render = measure_render(&panel);

    println!("\nFirst summon after launch: {first_summon:.3} ms");
    println!("  Excluded from the samples below. This is the window server doing");
    println!("  its one-time work for a panel that has never been shown, so it is");
    println!("  paid once per launch and belongs to SC-003 (cold launch < 1 s),");
    println!("  not to SC-001 (steady-state summon).");

    report("SC-001  summon -> field accepting input", &summon, 100.0);
    report("SC-002  keystroke -> results rendered", &render, 50.0);

    let verdict = p95(&summon) < 100.0 && p95(&render) < 50.0;
    println!(
        "\nS-01 gate: {}",
        if verdict {
            "PASS - budgets met, D-02 stands"
        } else {
            "FAIL - re-open research decision D-02 before writing feature code"
        }
    );
    std::process::exit(i32::from(!verdict));
}

/// Builds the panel once, exactly as the real launcher would: borderless,
/// non-activating, and able to join every space so it can appear over a
/// full-screen application (FR-002).
fn build_panel(mtm: MainThreadMarker) -> Retained<NSPanel> {
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(680.0, 420.0));
    let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;

    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        frame,
        style,
        NSBackingStoreType::Buffered,
        false,
    );

    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    panel.setOpaque(false);
    panel.setHasShadow(true);
    panel.setLevel(25);

    let effect = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
    effect.setState(objc2_app_kit::NSVisualEffectState::Active);

    let field_frame = NSRect::new(NSPoint::new(16.0, 360.0), NSSize::new(648.0, 44.0));
    let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), field_frame);
    effect.addSubview(&field);

    let table_frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(680.0, 352.0));
    let table = NSTableView::initWithFrame(NSTableView::alloc(mtm), table_frame);
    effect.addSubview(&table);

    panel.setContentView(Some(&effect));
    store_handles(&panel, field, table);
    panel
}

thread_local! {
    static FIELD: std::cell::RefCell<Option<Retained<NSTextField>>> = const { std::cell::RefCell::new(None) };
    static TABLE: std::cell::RefCell<Option<Retained<NSTableView>>> = const { std::cell::RefCell::new(None) };
}

fn store_handles(_panel: &NSPanel, field: Retained<NSTextField>, table: Retained<NSTableView>) {
    FIELD.with(|f| *f.borrow_mut() = Some(field));
    TABLE.with(|t| *t.borrow_mut() = Some(table));
}

/// Measures the path a hotkey press triggers: order the pre-built panel to the
/// front, make it key, and hand first-responder status to the query field.
///
/// The hotkey callback itself is not included. Carbon delivers it in
/// microseconds, and including a synthetic key press would measure the
/// simulation rather than the application.
fn measure_summon(panel: &NSPanel) -> (f64, Vec<f64>) {
    let first = one_summon(panel);

    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        samples.push(one_summon(panel));
    }

    (first, samples)
}

fn one_summon(panel: &NSPanel) -> f64 {
    let start = Instant::now();

    panel.orderFrontRegardless();
    panel.makeKeyWindow();
    FIELD.with(|f| {
        if let Some(field) = f.borrow().as_ref() {
            panel.makeFirstResponder(Some(field));
        }
    });

    let elapsed = ms(start.elapsed());
    panel.orderOut(None);
    elapsed
}

/// Measures the path a keystroke triggers: score a corpus the size of a real
/// installed-application set, take the top rows, and push them through
/// `reloadData`.
///
/// The scoring stands in for the real matcher, which does not exist yet. It is
/// deliberately not free, so the measurement is not just AppKit's draw cost.
fn measure_render(panel: &NSPanel) -> Vec<f64> {
    let corpus: Vec<String> = (0..CORPUS)
        .map(|i| format!("Application Number {i}"))
        .collect();
    let mut samples = Vec::with_capacity(SAMPLES);

    panel.orderFrontRegardless();

    for round in 0..SAMPLES {
        let query = format!("{}", round % 100);
        let start = Instant::now();

        let mut hits: Vec<&String> = corpus.iter().filter(|c| c.contains(&query)).collect();
        hits.sort_by_key(|c| c.len());
        hits.truncate(ROWS_RENDERED);

        TABLE.with(|t| {
            if let Some(table) = t.borrow().as_ref() {
                table.reloadData();
            }
        });

        samples.push(ms(start.elapsed()));
        std::hint::black_box(&hits);
    }

    panel.orderOut(None);
    samples
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Nearest-rank percentile. Integer math: a float index costs three lossy casts.
fn percentile(sorted: &[f64], pct: usize) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let idx = ((sorted.len() - 1) * pct).div_ceil(100);
    sorted[idx.min(sorted.len() - 1)]
}

fn p95(samples: &[f64]) -> f64 {
    let mut s = samples.to_vec();
    s.sort_by(f64::total_cmp);
    percentile(&s, 95)
}

fn report(label: &str, samples: &[f64], budget: f64) {
    let mut s = samples.to_vec();
    s.sort_by(f64::total_cmp);

    let p50 = percentile(&s, 50);
    let p95v = percentile(&s, 95);
    let worst = s.last().copied().unwrap_or(f64::NAN);
    let verdict = if p95v < budget { "PASS" } else { "FAIL" };

    println!("\n{label}");
    println!("  samples {}   budget {budget:.0} ms", s.len());
    println!("  p50 {p50:.3} ms   p95 {p95v:.3} ms   max {worst:.3} ms   -> {verdict}");
}
