//! The ghost's third eye (the 1101 hunt's flush/diff leg): instruments
//! for the "invisible modal eats keys" class. The first two eyes (wave
//! 1102) proved STATE and PAINT agree on every faithful redrive — keys
//! say Confirm, frames say Confirm, capture clean. What they cannot see
//! is the leg BETWEEN paint and screen: ratatui's diff and the bytes the
//! backend actually writes. In 0.29 the diff baseline is unreachable
//! from outside (swap_buffers resets the visible buffer; the previous
//! frame has no getter), so the honest probe is the WRITTEN BYTES: the
//! diff's own output. [`FrameWatch`] keeps each frame's byte count and a
//! bounded text tail of the byte stream; the loop drains it once per
//! frame and traces it on the "paint" target beside the paint traces.
//!
//! Reading the streams together names every ghost branch live: paint
//! claims content + the bytes CARRY the claimed words → the paint went
//! out the door (a clean capture then lies below us — transport). Paint
//! claims content + bytes flow but DON'T carry the words → the diff
//! skipped the popup: its baseline already held it — diff-blindness
//! caught red-handed (an earlier flush was lost, and ratatui never
//! re-emits what its baseline holds: the 1101 sighting's only surviving
//! explanation). Bytes zero under a paint claim → nothing was emitted at
//! all. The FIX rides the same leg ([`repaint_on_modal_transition`]): a
//! modal transition answers one `clear()` in the loop, which resets the
//! baseline — the next frame re-emits the whole viewport, so a lost
//! first paint costs at most one tick of invisibility instead of
//! forever, for opening (an invisible eater) and closing (a visible
//! zombie) alike.

use std::io::{self, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// How much of a drain window's byte stream the text tail keeps. A
/// transition frame (the clear() full repaint) can be tens of KB; the
/// popup sits in the top half of the viewport, so the head carries it.
const TEXT_CAP: usize = 65_536;

/// The console's byte watcher, shared between the backend's writer and
/// the loop. `bytes` is exact for every window; `text` keeps the head of
/// the window's byte stream (the tail beyond TEXT_CAP is counted, not
/// kept — the head is where a top-half popup's bytes live).
pub(crate) struct FrameWatch {
    bytes: AtomicU64,
    text: Mutex<Vec<u8>>,
}

impl FrameWatch {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            bytes: AtomicU64::new(0),
            text: Mutex::new(Vec::new()),
        })
    }

    /// Read-and-reset one frame's window: the exact byte count and the
    /// byte stream's head as text (escape codes included — they are part
    /// of what the terminal actually received).
    pub(crate) fn drain(&self) -> (u64, String) {
        let bytes = self.bytes.swap(0, Ordering::Relaxed);
        let mut text = self.text.lock().unwrap_or_else(|e| e.into_inner());
        let taken = std::mem::take(&mut *text);
        (bytes, String::from_utf8_lossy(&taken).into_owned())
    }

    fn record(&self, buf: &[u8]) {
        self.bytes.fetch_add(buf.len() as u64, Ordering::Relaxed);
        let mut text = self.text.lock().unwrap_or_else(|e| e.into_inner());
        if text.len() < TEXT_CAP {
            let room = TEXT_CAP - text.len();
            text.extend_from_slice(&buf[..room.min(buf.len())]);
        }
    }
}

/// A [`Write`] wrapper feeding the watch — the backend's writer.
pub(crate) struct WatchWriter<W> {
    inner: W,
    watch: Arc<FrameWatch>,
}

impl<W> WatchWriter<W> {
    pub(crate) fn new(inner: W, watch: Arc<FrameWatch>) -> Self {
        Self { inner, watch }
    }
}

impl<W: Write> Write for WatchWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.watch.record(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// The anti-diff-blind guard (pure): a modal transition — OPENING or
/// CLOSING — re-arms the diff baseline. Steady frames never do: a full
/// re-emit belongs to the transition, not to every tick.
pub(crate) fn repaint_on_modal_transition(was_open: bool, now_open: bool) -> bool {
    was_open != now_open
}

/// The flush eye's match (pure): does the byte stream carry the needle?
/// BOTH sides are stripped of ANSI and squashed of whitespace — the live
/// wave-1103 lesson: ratatui's diff SKIPS cells equal to the baseline
/// (a space on default style equals a blank cell), so the question's
/// spaces never reach the bytes at all; the words arrive separated by
/// cursor-move escapes. Squashing is what makes the words readable —
/// and it is safe here: the needle is a full distinctive question.
pub(crate) fn carries(stream: &str, needle: &str) -> bool {
    let squash = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let stream = squash(&strip_ansi(stream));
    let needle = squash(needle);
    stream.contains(&needle)
}

/// The byte stream without ANSI escapes — what the terminal was told to
/// DRAW, as readable text. The live open frame of wave 1103 said
/// `carried=false` while the capture showed the question: crossterm may
/// split a run with cursor/style commands between cells, so the needle
/// must match the STRIPPED stream, never the raw bytes.
pub(crate) fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        // ESC sequence: CSI (`ESC [`, params 0x30..=0x3F, ONE final byte
        // 0x40..=0x7E) drops its whole tail — the introducer '[' is in
        // the final range but never the end, so it goes first. Any other
        // ESC-introduced sequence drops the byte right after. A
        // truncated sequence at the stream's end just ends.
        if rest.peek() == Some(&'[') {
            rest.next();
            for f in rest.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&f) {
                    break;
                }
            }
        } else {
            rest.next();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watch_sums_writes_and_drains_resets_both_windows() {
        let watch = FrameWatch::new();
        let mut w = WatchWriter::new(Vec::new(), watch.clone());
        w.write_all(b"abc").unwrap();
        w.write_all(b"def").unwrap();
        let (bytes, text) = watch.drain();
        assert_eq!(bytes, 6, "both writes counted");
        assert_eq!(text, "abcdef", "the stream head reads back");
        let (bytes, text) = watch.drain();
        assert_eq!(bytes, 0, "drain resets the count");
        assert_eq!(text, "", "drain resets the text");
    }

    #[test]
    fn a_window_bigger_than_the_cap_keeps_the_head_and_the_exact_count() {
        let watch = FrameWatch::new();
        let mut w = WatchWriter::new(Vec::new(), watch.clone());
        let head = "H".repeat(TEXT_CAP);
        let tail = "T".repeat(1000);
        w.write_all(head.as_bytes()).unwrap();
        w.write_all(tail.as_bytes()).unwrap();
        let (bytes, text) = watch.drain();
        assert_eq!(
            bytes,
            (TEXT_CAP + 1000) as u64,
            "the count is exact beyond the cap"
        );
        assert_eq!(text.len(), TEXT_CAP, "the text keeps the head only");
        assert!(text.starts_with('H'), "the head bytes survive");
        assert!(!text.contains('T'), "the capped tail does not");
    }

    #[test]
    fn a_poisoned_text_lock_does_not_kill_the_next_write() {
        // The 996/998 house pattern: a poisoned lock is recovered, not
        // propagated — the writer runs next to a panicking thread.
        let watch = FrameWatch::new();
        std::thread::spawn({
            let watch = watch.clone();
            move || {
                let _guard = watch.text.lock().unwrap();
                panic!("poison the lock");
            }
        })
        .join()
        .unwrap_err();
        let mut w = WatchWriter::new(Vec::new(), watch.clone());
        w.write_all(b"still alive").unwrap();
        let (bytes, text) = watch.drain();
        assert_eq!(bytes, 11);
        assert_eq!(text, "still alive");
    }

    #[test]
    fn a_modal_transition_rearms_the_baseline_both_ways() {
        // Opening AND closing — a lost close-paint leaves a visible
        // zombie that eats nothing; the same guard kills both hauntings.
        assert!(repaint_on_modal_transition(false, true), "opening repaints");
        assert!(repaint_on_modal_transition(true, false), "closing repaints");
        assert!(
            !repaint_on_modal_transition(true, true),
            "steady open does not"
        );
        assert!(
            !repaint_on_modal_transition(false, false),
            "steady closed does not"
        );
    }

    #[test]
    fn the_stripped_stream_carries_a_text_the_escapes_split() {
        // The wave-1103 live lesson: a question the capture SHOWS can be
        // invisible to a raw contains() because crossterm splits runs
        // with cursor/style commands — the needle reads the stripped
        // stream.
        let raw = "│cancel workflow \x1b[38;2;250;179;135m'w1103'\x1b[0m?\x1b[0m  ";
        assert!(
            !raw.contains("cancel workflow 'w1103'?"),
            "precondition: the raw stream does not carry the question"
        );
        assert_eq!(
            strip_ansi(raw),
            "│cancel workflow 'w1103'?  ",
            "the escapes drop, the drawn text stays"
        );
        assert!(carries(raw, "cancel workflow 'w1103'?"));
        // A plain stream passes through untouched.
        assert_eq!(strip_ansi("plain text"), "plain text");
        // A truncated escape at the stream's end drops without looping.
        assert_eq!(strip_ansi("ok\x1b[3"), "ok");
    }

    #[test]
    fn the_carries_match_survives_the_dropped_space_cells() {
        // The deeper live lesson (the 4883-byte open frame, carried=false
        // while the capture showed the question): the diff skips cells
        // EQUAL to the baseline — a default-styled space equals a blank —
        // so the question's spaces are absent from the bytes entirely
        // and the words arrive separated by cursor moves.
        let stream = "┌ confirm ─┐│cancel\x1b[21;32Hworkflow\x1b[21;31H'w1104'?\x1b[0m";
        assert!(
            !strip_ansi(stream).contains("cancel workflow 'w1104'?"),
            "precondition: even the stripped stream lost the spaces"
        );
        assert!(carries(stream, "cancel workflow 'w1104'?"));
        assert!(
            !carries(stream, "cancel workflow 'w1105'?"),
            "a different workflow does not carry"
        );
    }
}
