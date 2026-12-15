//! The log's own honesty (BACKLOG #55, the wave-1103 find): the trace
//! stream went silent for 86 seconds while the loop breathed and the
//! screen updated — the tracing layer, not the UI, was the silent party,
//! and the log said NOTHING, so archaeology would have read "not
//! drawing" where the truth was "not logging". [`GapWatch`] wraps the
//! console log's writer: every write after a silent hole longer than the
//! threshold carries a one-line marker naming the hole's length — at the
//! next event, written straight into the same stream. The marker cannot
//! tell WHY the hole happened (nothing to log vs events lost), but it
//! preserves the FACT of the hole — which is what a hunt reads first.
//! A heartbeat trace was rejected deliberately: it rides the same
//! subscriber and would fall silent with it (the 1103 paint traces did).

use std::io::{self, Write};
use std::time::{Duration, Instant};

/// The silence that deserves a name: shorter holes are a quiet log's
/// normal (warn-level streams idle for minutes honestly); the 1103
/// sighting was 86s under a per-frame trace stream, so 5s separates
/// "nothing happened" from "frames stopped landing" in a hunt's log.
pub(crate) const GAP_SILENCE: Duration = Duration::from_secs(5);

/// One decision (pure, the `stall_speaks` shape): does a hole of this
/// length deserve the marker, and what length do we name? Below the
/// threshold the log stays clean.
fn gap_speaks(since_last: Duration, threshold: Duration) -> Option<u64> {
    (since_last >= threshold).then_some(since_last.as_millis() as u64)
}

/// The marker line written straight into the stream (not via tracing —
/// the suspect IS tracing's path).
fn gap_marker(gap_ms: u64) -> String {
    format!("-- trace gap {:.1}s --\n", gap_ms as f64 / 1000.0)
}

/// A [`Write`] wrapper that names silent holes. `last` is the previous
/// write's instant; the outer subscriber mutex serializes writes, so a
/// plain field is enough.
pub(crate) struct GapWatch<W> {
    inner: W,
    last: Option<Instant>,
}

impl<W> GapWatch<W> {
    pub(crate) fn new(inner: W) -> Self {
        Self { inner, last: None }
    }
}

impl<W: Write> Write for GapWatch<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let now = Instant::now();
        let marker = self.last.and_then(|last| {
            gap_speaks(
                now.checked_duration_since(last).unwrap_or_default(),
                GAP_SILENCE,
            )
            .map(gap_marker)
        });
        self.last = Some(now);
        if let Some(marker) = marker {
            // Best-effort: a failed marker must not eat the event it
            // introduces (the event's bytes are the evidence).
            let _ = self.inner.write_all(marker.as_bytes());
        }
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hole_at_or_past_the_threshold_speaks_its_length() {
        assert_eq!(
            gap_speaks(Duration::from_secs(86), GAP_SILENCE),
            Some(86_000)
        );
        assert_eq!(gap_speaks(GAP_SILENCE, GAP_SILENCE), Some(5_000));
        assert_eq!(
            gap_speaks(Duration::from_millis(4_999), GAP_SILENCE),
            None,
            "a quiet log's normal hole stays unnamed"
        );
        assert_eq!(gap_speaks(Duration::from_millis(0), GAP_SILENCE), None);
    }

    #[test]
    fn the_marker_names_the_seconds_greppably() {
        assert_eq!(gap_marker(86_000), "-- trace gap 86.0s --\n");
        assert_eq!(gap_marker(5_250), "-- trace gap 5.2s --\n");
    }

    #[test]
    fn writes_pass_through_byte_for_byte_without_a_hole() {
        let mut watch = GapWatch::new(Vec::new());
        watch.last = Some(Instant::now());
        watch.write_all(b"event one\n").unwrap();
        watch.write_all(b"event two\n").unwrap();
        assert_eq!(watch.inner, b"event one\nevent two\n".as_slice());
    }

    #[test]
    fn a_write_after_a_silent_hole_carries_the_marker_first() {
        let mut watch = GapWatch::new(Vec::new());
        // The 1103 sighting, replayed: the last write was 86s ago.
        watch.last = Instant::now().checked_sub(Duration::from_secs(86));
        watch.write_all(b"event after the hole\n").unwrap();
        assert_eq!(
            watch.inner,
            b"-- trace gap 86.0s --\nevent after the hole\n".as_slice()
        );
        // The hole's instant is updated: the NEXT write carries no marker.
        watch.write_all(b"next event\n").unwrap();
        assert!(watch.inner.ends_with(b"next event\n"));
        assert_eq!(
            watch.inner,
            b"-- trace gap 86.0s --\nevent after the hole\nnext event\n".as_slice()
        );
    }

    #[test]
    fn the_first_write_ever_carries_no_marker() {
        // A fresh log has no previous write to be silent after; a boot
        // must not open with a phantom gap.
        let mut watch = GapWatch::new(Vec::new());
        watch.write_all(b"boot line\n").unwrap();
        assert_eq!(watch.inner, b"boot line\n".as_slice());
    }
}
