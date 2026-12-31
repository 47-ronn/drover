//! The screen view's state machine (0.12 slice 2): the agent's live
//! terminal — scrollback, copy mode, direct mode, and the input path that
//! lands every keystroke in the pane (the wrapper IS the product).

use super::*;

impl Ui {
    /// Read the selected pane's screen. Live (scroll 0) reads the visible
    /// screen only; scrolled reads reach back into scrollback so `PageUp` can
    /// actually show what happened before.
    ///
    /// INLINE BY DESIGN (the wave-748 exceptions, shrunk in 749): the
    /// boot's first paint (pre-loop) and copy mode's entry (the operator
    /// asked for a pinned snapshot — motions would otherwise run against
    /// stale text). The scroll's live-boundary crossing detached in 749 —
    /// every switch/landing/tick/scroll read rides the read worker.
    pub(crate) fn refresh_screen(&mut self) {
        let Some(p) = self.pane() else { return };
        let id = self.agent_id();
        // Copy mode reads history too: you copy from scrollback, not just
        // the visible screen. (Nothing re-reads while copying; pinned.)
        let want = if self.scroll > 0 || self.copy.is_some() {
            self.scrolled_history()
        } else {
            0
        };
        if let Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text }) = self
            .cmd_bg(
                &id,
                drover_core::remote_agents_shared::Command::PaneRead {
                    target: p.target.clone(),
                    history: want,
                },
            )
        {
            self.note_pane_text(&id, &p.target, &p.command, &text, p.dead);
            self.screen = text;
            self.history = want;
        }
    }

    /// How far up the captured text we may scroll (never past its top).
    pub(super) fn max_scroll(&self) -> u16 {
        (self.screen.lines().count() as u16).saturating_sub(self.screen_h.max(1))
    }

    /// The history ask for any scrolled/copying read: never smaller than
    /// the frame already on display. The wire's `history:0` answer carries
    /// the pane's FULL scrollback (measured live, wave 1320: `-S -`, not
    /// the visible screen the protocol comment promises), so the
    /// configured 400-line ask on a longer frame SHRANK the reachable
    /// world: one PPage collapsed `[-1863 of 1863]` to `[-37 of 387]` and
    /// the lines above the ask became unreachable from scroll and copy
    /// mode (reproduced live: the top of a 1500-line pane's scrolled
    /// frame showed line 1078 — lines 1–1077 lost). Asking at least what
    /// we already show keeps the ceiling honest in both wire worlds:
    /// today the ask rides the frame's own depth; when the host fixes
    /// #73 (`history:0` = visible only), the short live frame falls back
    /// to the configured floor.
    pub(super) fn scrolled_history(&self) -> u32 {
        self.scrollback.max(self.screen.lines().count() as u32)
    }

    /// Scroll by `delta` lines (positive = up, back in time). Leaving the
    /// live bottom re-reads with scrollback; coming back snaps to live.
    pub(crate) fn scroll_by(&mut self, delta: i32) {
        let max = i32::from(self.max_scroll());
        let target = (i32::from(self.scroll) + delta).clamp(0, max) as u16;
        self.scroll_to(target);
    }

    /// The scrub's absolute twin: park the reading place at `target`
    /// (distance from the live bottom). The thumb drag lands here — one
    /// mover for every scroll so the live-boundary ask rides the read
    /// worker exactly like `scroll_by` (the wave-749 contract).
    pub(crate) fn scroll_to(&mut self, target: u16) {
        let was = self.scroll;
        self.scroll = target;
        if self.scroll != was {
            // Crossing the live boundary changes what we must ask for —
            // and since wave 749 the ask rides the read worker: the frame
            // on display stands (honest, real data) until the fresh text
            // lands, and the PPage returns at once. This was the LAST
            // keypress that still parked on the wire (2-s bg bound on a
            // silent host).
            if (was == 0) != (self.scroll == 0) {
                let want = if self.scroll > 0 {
                    self.scrolled_history()
                } else {
                    0
                };
                let id = self.agent_id();
                if let Some(p) = self.pane() {
                    self.read_detached(
                        &id,
                        drover_core::remote_agents_shared::Command::PaneRead {
                            target: p.target.clone(),
                            history: want,
                        },
                        ReadKind::Screen {
                            target: p.target.clone(),
                            history: want,
                        },
                    );
                }
            }
        }
    }

    /// The idle tick walks the buffer while a drag is held at the pane's
    /// edge (herdr selection_autoscroll): mouse events only arrive on
    /// MOVEMENT, so a held edge must be fed by the tick. Three lines per
    /// tick — the same step the wheel uses; `scroll_by` clamps and crosses
    /// the live boundary through the read worker like any scroll.
    pub(crate) fn step_drag_autoscroll(&mut self) {
        // Copy mode owns the gesture while it is open (the press hands it
        // over, mouse_sel is None) — its edge walk moves the CURSOR, the
        // same step the wheel uses (the mode owns the screen; a
        // viewport-only nudge strands the cursor off it, the wave-778
        // law). Top edge (+1) = back in time = cursor up.
        if self.copy.is_some() {
            if let Some(d) = self.mouse_gest.drag_edge {
                crate::copy_mode::wheel(self, d > 0);
            }
            return;
        }
        if self.mouse_sel.is_none() {
            return; // no live gesture: the edge memory must not drive
        }
        if let Some(d) = self.mouse_gest.drag_edge {
            self.scroll_by(d * 3);
        }
    }

    /// Enter copy mode (P1.1): pin a snapshot, put the cursor on the last
    /// visible line, and pull scrollback so history is copyable. Screen
    /// re-reads pause while copying. No pane → nothing to copy.
    pub(super) fn enter_copy_mode(&mut self) {
        if self.pane().is_none() {
            return;
        }
        // Copy mode owns selection from here: the mouse gesture hands over
        // (its range is not this snapshot's currency).
        self.mouse_sel = None;
        self.mouse_gest = Default::default();
        self.copy = Some(CopyState::default()); // refresh_screen sees copy.is_some()
        self.refresh_screen(); // loads self.scrollback
        let lines: Vec<&str> = self.screen.lines().collect();
        let total = lines.len();
        if total == 0 {
            self.copy = None; // empty screen: nothing to select
            return;
        }
        let inner_h = self.screen_h.max(1) as usize;
        let end = total.saturating_sub(self.scroll as usize);
        let start = end.saturating_sub(inner_h);
        let row = end.saturating_sub(1).max(start).min(total - 1);
        self.copy = Some(CopyState {
            linewise: false,
            cursor: Pos { row, col: 0 },
            anchor: None,
        });
    }

    /// Enter direct mode: drover stops interpreting keys; each one is
    /// forwarded to the pane (`keys::translate`), so Tab completes, arrows
    /// recall history, ctrl+c interrupts, Esc cancels.
    pub(super) fn enter_direct(&mut self) {
        if self.pane().is_none() {
            // Wave 839: on a send-only host "ctrl+p starts one" is false
            // advice — ctrl+p refuses there (the guard speaks send-only).
            // The refusal names the host instead of pointing at a dead key.
            let name = self.agent_name();
            if self.send_only_check(&name).is_err() {
                toast(
                    self,
                    format!("{name} is send-only — pick a host that runs things"),
                    true,
                );
            } else {
                toast(
                    self,
                    "no pane to type into — ctrl+p starts one".into(),
                    true,
                );
            }
            return;
        }
        self.direct = true;
        self.direct_buf.clear();
        self.scroll = 0;
        // The fresh screen comes from the worker (wave 745): a silenced
        // host must not park the ctrl+t itself — the tick's detached poll
        // lands the pane text a frame later.
        self.poll_screen_detached();
    }

    /// Leave direct mode (flushing anything typed but not yet sent).
    pub(super) fn leave_direct(&mut self) {
        self.flush_direct();
        self.direct = false;
    }

    /// Send coalesced printable text from direct mode (one wire call).
    /// BOUNDED (BACKLOG #15): a send is fire-and-ack — a silent host costs
    /// the 2 s bg budget, then the toast says so, instead of parking the
    /// console for the 30 s user-path bound per burst.
    pub(super) fn flush_direct(&mut self) {
        if self.direct_buf.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.direct_buf);
        let Some(p) = self.pane() else {
            return;
        };
        let id = self.agent_id();
        let target = p.target.clone();
        self.send_detached(
            &id,
            SendKind::Direct,
            drover_core::remote_agents_shared::Command::PaneSend {
                target,
                text,
                enter: false,
                keys: None,
            },
        );
    }

    /// Send one tmux key name to the pane. Detached like its siblings
    /// (wave 745): direct-mode keys enqueue and return — a silent host
    /// delays the ACK's toast, never the keyboard.
    pub(super) fn send_pane_keys(&mut self, keys: String) {
        let Some(p) = self.pane() else { return };
        let id = self.agent_id();
        let target = p.target.clone();
        self.send_detached(
            &id,
            SendKind::DirectKey,
            drover_core::remote_agents_shared::Command::PaneSend {
                target,
                text: String::new(),
                enter: false,
                keys: Some(keys),
            },
        );
    }

    /// Hand one mouse gesture's bytes to the pane (direct mode): the bytes
    /// ride the SAME coalescing buffer as typed text — the pane's stdin is
    /// a byte stream, one flush may carry the whole gesture. A release or a
    /// wheel step flushes at once (a click must not wait for the tick);
    /// press and drag-motion coalesce to the 250 ms cadence instead of one
    /// wire call per pixel.
    pub(crate) fn direct_mouse(&mut self, sgr: String, flush_now: bool) {
        self.direct_buf.push_str(&sgr);
        if flush_now {
            self.flush_direct();
        }
    }

    /// Route one key in direct mode. `ctrl+t` leaves, `ctrl+q` quits before
    /// this is reached; everything else is the agent's.
    pub(super) fn direct_key(&mut self, key: &KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('t') {
            self.leave_direct();
            toast(self, "compose mode".into(), false);
            return;
        }
        match keys::translate(key) {
            keys::Send::Text(t) => self.direct_buf.push_str(&t),
            keys::Send::Key(k) => {
                // Order matters: the typed text must land before the key.
                self.flush_direct();
                self.send_pane_keys(k);
            }
            keys::Send::Nothing => {}
        }
    }

    /// Send the input line into the selected pane. Detached (wave 745):
    /// compose ⏎ enqueues and returns; the worker re-reads the screen right
    /// after the ack, so the echo keeps its send→read order and the loop
    /// never parks on either (a silent host delays the failure toast, not
    /// the console).
    pub(super) fn send_input(&mut self) {
        let name = self.agent_name();
        let id = self.agent_id();
        let text = self.input.as_str().to_string();
        let Some(p) = self.pane() else {
            // Wave 839 live find: with text in the line and NO pane, ⏎ used
            // to return silently — the footer advertises `⏎ send`, and a
            // silent no-op is the 838 class (an advertised verb that
            // swallows). The refusal speaks the situation's own words and
            // KEEPS the draft: start a pane (ctrl+p) and the same ⏎ sends
            // it. On a send-only host the pane can never exist — the
            // words are the ctrl+p guard's (ctrl+p would refuse too), so
            // the refusal never advises a key that refuses back. An EMPTY
            // line has nothing to send — the no-op stays silent.
            if !text.is_empty() {
                if self.send_only_check(&name).is_err() {
                    toast(
                        self,
                        format!("{name} is send-only — pick a host that runs things"),
                        true,
                    );
                } else {
                    toast(
                        self,
                        "no pane to type into — ctrl+p starts one".into(),
                        true,
                    );
                }
            }
            return;
        };
        self.input.clear();
        if id.is_empty() || text.is_empty() {
            return;
        }
        // The echo's history window, decided now (the same formula
        // `refresh_screen` applies): copy mode reads scrollback.
        let history = if self.scroll > 0 || self.copy.is_some() {
            self.scrolled_history()
        } else {
            0
        };
        let target = p.target.clone();
        // The sent line enters the history ring (also ends any walk — the
        // interrupted draft was abandoned the moment this line went out).
        self.hist.push(&text);
        self.send_detached(
            &id,
            SendKind::Compose {
                target: target.clone(),
                history,
            },
            drover_core::remote_agents_shared::Command::PaneSend {
                target,
                text,
                enter: true,
                keys: None,
            },
        );
    }

    /// One paste into the compose line (wave 728): the chunk is folded into
    /// ONE line (the compose input is a line widget) and lands whole — a
    /// pasted `\n` used to tear the text across separate sends. Typing
    /// while scrolled means you want to write: snap to live first, exactly
    /// like the typed-char branch of `screen_keys`.
    pub(crate) fn paste_compose(&mut self, text: &str) {
        let line = crate::text_editor::normalize_inline(text);
        if line.is_empty() {
            return;
        }
        if self.scroll > 0 {
            self.scroll_by(-i32::from(self.max_scroll()));
        }
        self.input.insert(&line);
    }

    /// One paste, direct mode (wave 728): the chunk rides as ONE PaneSend
    /// (text literal, newlines intact — the pane's shell treats them as
    /// Enter), after anything already typed. This is the same
    /// "one atomic send per delivery" discipline the E2E driver follows:
    /// a paste is a delivery, not a burst of keys.
    pub(crate) fn paste_direct(&mut self, text: &str) {
        self.flush_direct();
        let Some(p) = self.pane() else {
            return;
        };
        let id = self.agent_id();
        let target = p.target.clone();
        self.send_detached(
            &id,
            SendKind::DirectPaste,
            drover_core::remote_agents_shared::Command::PaneSend {
                target,
                text: text.to_string(),
                enter: false,
                keys: None,
            },
        );
    }
}
