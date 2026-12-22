mod support;

use std::time::Duration;

#[tokio::test]
async fn a_memory_flood_is_detected_a_sample_late_and_then_given_the_ordinary_termination_grace() {
    let pool = support::supervisor();
    let elapsed = support::flood(&pool).await;
    support::assert_responsive(&pool).await;
    // One sampling interval is the detection cost, not the whole bound. The
    // watchdog then follows the ordinary termination path, which gives the
    // child SIGTERM and 500 ms to leave before SIGKILL. Asserting the
    // narrower figure would be asserting a guarantee the supervisor never
    // offered, and the obvious way to satisfy it would be to delete the
    // grace period — which is exactly the kind of false guarantee this file
    // exists to prevent.
    let sample = Duration::from_millis(250);
    let grace = Duration::from_millis(500);
    let scheduling_margin = Duration::from_millis(250);
    let bound = sample + grace + scheduling_margin;
    assert!(
        elapsed <= bound,
        "after confirmed overshoot the child held its socket for {elapsed:?}, \
         beyond detection ({sample:?}) plus termination grace ({grace:?}) \
         plus scheduling margin ({scheduling_margin:?})"
    );
}
