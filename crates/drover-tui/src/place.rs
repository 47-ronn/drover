//! The console keeps the place across restarts — herdr's session
//! restore, the drover light edition (wave 1153). A restart of the
//! console (reboot, crash, a closed pane) used to land on the roster's
//! first row with an empty compose line: the operator re-found the pane
//! they were watching and re-typed what they were about to send. The
//! place file (`<config-dir>/place.json`) holds the last standing place
//! — the aimed agent (id + name words), its pane pin, the view, the
//! board row, the sent-line ring and the unsent draft — and the console
//! lands back on it when the roster delivers the agent.
//!
//! The file layer is PURE: a small JSON document, read on boot, written
//! through [`PlaceKeep`] only when the live place moved off the saved
//! one (the flush runs on a slow tick cadence and unconditionally at
//! every quit path). Atomic write (tmp + rename): a crash mid-write
//! leaves the previous place, never a corrupt half-document. Pins in
//! `place_tests.rs` / `ui/place_tests.rs`.

use std::path::{Path, PathBuf};

/// The place document's name, inside the config dir (the same dir
/// `config.toml` lives in — 0700, the operator's own).
pub(crate) const PLACE_FILE: &str = "place.json";

/// Where the console stood. Every field is honest defaulting: a missing
/// or corrupt file restores nothing (today's boot), a present file with
/// an empty `agent` restores the memory that has no aim (the history,
/// the draft) and skips the aim.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Place {
    /// The view word (`screen` | `workflows` | `hosts`) — [`crate::ui::View::title`].
    pub view: String,
    /// The aimed agent's peer id — the wave-912 address truth; the name
    /// rides for the gone-toast's words only.
    pub agent_id: String,
    pub agent_name: String,
    /// The aimed pane's target pin (lands when the strip arrives, the
    /// same re-seat the live pin rides).
    pub pane: Option<String>,
    /// The board cursor's workflow id (the wave-915 re-aim address).
    pub wf_id: String,
    /// The unsent compose line — the draft dies with the process today.
    pub draft: String,
    /// The sent-line ring, oldest first (capped on restore).
    pub lines: Vec<String>,
}

impl Place {
    /// The document bytes. Built by hand over `serde_json::json!` — six
    /// fields, no serde derive in this crate.
    pub(crate) fn to_json(&self) -> String {
        serde_json::json!({
            "view": self.view,
            "agent": self.agent_id,
            "agent_name": self.agent_name,
            "pane": self.pane,
            "wf": self.wf_id,
            "draft": self.draft,
            "lines": self.lines,
        })
        .to_string()
    }

    /// Parse a document. `None` on any corruption — a half-written or
    /// hand-mangled file restores nothing instead of restoring lies.
    pub(crate) fn from_json(s: &str) -> Option<Place> {
        let v: serde_json::Value = serde_json::from_str(s).ok()?;
        let s_of = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        Some(Place {
            view: s_of("view"),
            agent_id: s_of("agent"),
            agent_name: s_of("agent_name"),
            pane: v
                .get("pane")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string()),
            wf_id: s_of("wf"),
            draft: s_of("draft"),
            lines: v
                .get("lines")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|l| l.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    /// Read the place file from a config dir. Missing file → `None` (a
    /// first run); unreadable/corrupt → `None` (restore nothing, never
    /// guess).
    pub(crate) fn load(dir: &Path) -> Option<Place> {
        let s = std::fs::read_to_string(dir.join(PLACE_FILE)).ok()?;
        Self::from_json(&s)
    }

    /// Write the place file: tmp + rename, so an interrupted write leaves
    /// the previous document intact.
    pub(crate) fn save(&self, dir: &Path) -> std::io::Result<()> {
        let tmp = dir.join(format!("{PLACE_FILE}.tmp"));
        std::fs::write(&tmp, self.to_json())?;
        std::fs::rename(&tmp, dir.join(PLACE_FILE))
    }
}

/// The console's place writer: holds the dir and the last saved place,
/// and writes only when the live place moved off it. The flush sites —
/// the slow tick (every few seconds, cadence-bound) and every quit path
/// (unconditional capture, the compare still guards the write) — keep
/// the file honest within one tick of any move.
pub(crate) struct PlaceKeep {
    dir: PathBuf,
    last: Option<Place>,
}

impl PlaceKeep {
    /// `loaded` is what the boot read from the file: it seeds `last` so a
    /// boot that changes nothing writes nothing, and it is the restore
    /// payload (`restored`).
    pub(crate) fn new(dir: PathBuf, loaded: Option<Place>) -> Self {
        Self { dir, last: loaded }
    }

    /// The boot's restore payload — `None` when there is no file (first
    /// run) or it refused to parse.
    pub(crate) fn restored(&self) -> Option<&Place> {
        self.last.as_ref()
    }

    /// Capture the live place and write it only when it moved off the
    /// last saved one. A refused write keeps `last` — the next flush
    /// retries (a transiently read-only dir self-heals; the miss speaks
    /// at debug level, not every couple of seconds in the operator's
    /// log).
    pub(crate) fn flush(&mut self, ui: &crate::ui::Ui) {
        let p = ui.capture_place();
        if self.last.as_ref() == Some(&p) {
            return;
        }
        match p.save(&self.dir) {
            Ok(()) => self.last = Some(p),
            Err(e) => tracing::debug!("drover console: the place file refused a write: {e}"),
        }
    }
}
