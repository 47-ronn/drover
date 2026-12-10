
//! The watchdog's one decision, pinned: speak on the TRANSITION into a
//! stall only — not on every 5 s check while stalled, and not on a
//! healthy loop (the wave-732 instrumentation: the next freeze must
//! leave a LOG LINE, not /proc archaeology).

use super::stall_speaks;

#[test]
fn a_fresh_stall_speaks_exactly_once() {
    assert!(
        stall_speaks(16_000, false),
        "first observation over the line"
    );
    assert!(
        !stall_speaks(16_000, true),
        "the same stall must not flood: already spoken"
    );
}

#[test]
fn a_healthy_loop_never_speaks() {
    assert!(!stall_speaks(0, false));
    assert!(
        !stall_speaks(5_000, false),
        "one missed breath is not a stall"
    );
    assert!(
        !stall_speaks(15_000, false),
        "AT the line is still breathing"
    );
}

#[test]
fn recovery_re_arms_the_voice() {
    // Spoken, then the loop breathes (age back under the line), then it
    // stalls AGAIN — the second stall must speak too.
    let mut spoken = stall_speaks(20_000, false);
    assert!(spoken);
    spoken = stall_speaks(200, spoken); // recovered — the voice re-arms
    assert!(!spoken);
    assert!(stall_speaks(30_000, spoken), "the next stall speaks");
}
