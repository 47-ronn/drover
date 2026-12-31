//! Workflow persistence — `SQLite`, one row per workflow.
//!
//! Transitions are guarded and monotone (see `workflow::state_rank`): the
//! store only moves a row to the SAME or a LATER state rank, so a stale write
//! (a second approver racing a cancel, a crashed engine's retry arriving late)
//! can never resurrect an earlier state, and a corrupt state string can never
//! overwrite a live one. Every transition is one UPDATE with a `WHERE state`
//! guard, executed inside the connection's mutex — atomic per row.

use crate::envelope::Envelope;
use crate::now_ms;
use crate::workflow::{state_rank, Ending, Join, SourceRef, WfState, Workflow};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// One recorded run event (the journal behind `drover log`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Event {
    /// Timestamp (Unix ms).
    pub at: u64,
    /// Kind: armed | parked | approved | fired | redispatch | state | verify |
    /// ended | message …
    pub kind: String,
    /// The workflow or envelope id it belongs to.
    pub reference: String,
    /// Human-readable evidence (task ids, exit codes, tails, notes).
    pub detail: String,
}

/// One candidate a short id-handle could name: what kind opens with it,
/// the full id (the key the verbs take), the row's human words
/// (name / dialog / topic) — and the row's STATE when the row carries
/// one (workflows and letters do). The refusal lists candidates so the
/// operator can pick without a second command: which twin holds the
/// gate IS the deciding fact (the verbs answer the next question —
/// wave 1123, the 1116 family's words half).
#[derive(Debug, Clone, PartialEq)]
pub struct HandleHit {
    /// "workflow" | "task" | "message"
    pub kind: &'static str,
    /// The full id — what the verbs resolve to and print back.
    pub id: String,
    /// The row's human words (workflow name / dialog / topic).
    pub label: String,
    /// The row's state (workflow state / envelope state / task status) —
    /// None where the row has no readable state column. A task's status
    /// rides here too (`live/done/failed/vanished/stalled`): the refusal
    /// naming several candidates shows the live one at a glance (the
    /// 1123 honesty, the third family included — the old "tasks speak
    /// their status through the journal" left the picking blind).
    pub state: Option<String>,
}

/// Column list shared by every SELECT — positional order for `row_to_wf`.
const WF_COLS: &str = "id, name, sources, join_mode, dst_agent, prompt, verify, \
                       max_iterations, require_gate, state, iterations, fired_task, note, created_at, \
                       state_changed_at, wake_at, fired_task_status";

/// Column list shared by every envelope SELECT — positional for `row_to_env`.
const ENV_COLS: &str =
    "id, to_agent, topic, payload, from_agent, state, task_id, reply, created_at, delivered_at";

/// How many terminal envelopes (replied/failed) the store keeps. Live
/// envelopes (queued/delivered) are never pruned.
pub const ENVELOPE_CAP: usize = 200;

/// How many ENDED workflows the board keeps (the newest). Active
/// workflows are never pruned; the evidence of pruned runs survives in
/// the events journal (`drover log <id>` reads it by id).
pub const WORKFLOW_HISTORY_CAP: usize = 100;

/// How many event rows (`drover log <id>`'s evidence journal) the store
/// keeps — the NEWEST window. Rows referenced by a LIVE workflow (not
/// `ended:*`) or a live envelope (queued/delivered) survive however old:
/// a run's evidence cannot vanish under the run; after it ends, the
/// oldest evidence decays first (audit: the table grew unbounded — every
/// transition inserts, nothing ever deleted).
pub const EVENT_CAP: usize = 2000;

/// How many ENDED resume-tasks (BACKLOG #29) the store keeps — the newest
/// window. A live row is never pruned: its engine poll is the only thing
/// that speaks its end; ended rows decay oldest-first (each resume adds
/// one row, nothing else would ever delete).
pub const RESUME_TASK_CAP: usize = 200;

/// One tracked resume-task (BACKLOG #29): the console or the app continued
/// one of a host's dialogs as an autonomous task (`SessionResume`), the
/// host queued it, and the engine polls the row to its end — the F3
/// journal speaks the start (once) and the end (status + output tail).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResumeTask {
    /// Store row id (the poll's key).
    pub id: i64,
    /// The host whose agent runs the task (roster NAME — the probe's word).
    pub agent: String,
    /// The dialog label the operator resumed (the TUI's title; the app's
    /// cached dialog title — whatever the door had).
    pub dialog: String,
    /// The host's queued task id (`TaskGet`'s word).
    pub task_id: String,
    /// The engine already spoke the start line (no re-announce on boot).
    pub announced: bool,
    /// live | done | failed | vanished.
    pub status: String,
    /// Unix ms — when the resume was queued.
    pub created_at: u64,
    /// Unix ms — when the poll saw the end (None while live).
    pub ended_at: Option<u64>,
    /// The host's own word for the live task (queued / running) — spoken
    /// in the journal on CHANGE only (the wave-735 rule: the middle is
    /// news exactly when it moves).
    pub status_word: Option<String>,
    /// Unix ms — when the poll LAST saw that word move (the queue time for
    /// a never-probed row). The stall ceiling reads this: a row whose word
    /// has not moved for [`crate::engine::STALL_AFTER_MS`] ends `stalled`
    /// instead of burning a probe every tick forever (the wave-1022 live
    /// find — the peer's resume runner can hang a task for good).
    pub status_word_at: u64,
}

pub struct Store {
    db: Mutex<Connection>,
    /// Where the store lives, exactly as `--db` spelled it. The log file
    /// and every "next to the store" promise derive from HERE — one source
    /// of truth, not a re-scan of raw argv (the wave-1219 root: the argv
    /// scan only knew `--db X`, so `--db=X` sent the console's log to the
    /// data default while F4 promised the store's dir). An in-memory
    /// fallback still answers the requested path: that is the address the
    /// operator gave.
    path: PathBuf,
    /// Why the store is in MEMORY instead of the file, when it is: the
    /// open failure's own word. `None` = the file opened (or was created).
    /// The memory fallback keeps the console alive on a broken path (the
    /// 1116 law: defaults ride), but the word must travel: a CLI verb on a
    /// memory store is a PLACEBO — the row it "arms" dies with the
    /// process, so every verb refuses (the spine law at the store border),
    /// and the console's F4 says so (the 1304 pattern at the store mouth).
    memory_err: Option<String>,
    /// The LAST listing read's failure word (the 1309 law at the read
    /// mouths): `(what, word)` set when a listing read fails, cleared only
    /// by THAT mouth's own recovery. The board, journal and inbox swallow
    /// read failures into empty/stale views (the 1116 law: the session
    /// must survive) — without the word the empty board would lie "no
    /// workflows" about a store that HAS rows (the 1275 live lesson: one
    /// foreign row broke `list()` and the board lied wholesale).
    read_word: std::sync::Mutex<Option<(String, String)>>,
    /// The LAST state-write's failure word (the 1310 twin of `read_word`):
    /// `(what, word)` set when a state write fails, cleared only by THAT
    /// mouth's own recovery. The tick re-derives from the store every
    /// pass, so a failed transition self-heals on a later tick — but
    /// during the window the board shows a row the engine has already
    /// left, event-log writes are lost for good (history has no second
    /// chance), and no mouth said why. The word is that mouth.
    write_word: std::sync::Mutex<Option<(String, String)>>,
    /// The boot-reap read's own failure word (the 1309 law's fourth face):
    /// `(what, word)` set when `last_boot_reap` fails, cleared only by
    /// THAT mouth's own recovery. Its OWN slot on purpose: the generic
    /// read consequence ("rows cannot be listed") would LIE here — a
    /// failing boot reap loses no rows; it blinds the corpse-flip, so the
    /// letters delivered before the reap may wait on an executor the
    /// console already killed (the 1349/1351 promise).
    reap_word: std::sync::Mutex<Option<(String, String)>>,
}

impl Store {
    /// The console's hand on the database, poison-recovering on purpose:
    /// a panic UNDER the lock poisons the mutex, and `.unwrap()` on every
    /// later call would cascade that one panic into every operation until
    /// the console dies with it. Taking the poisoned guard back is honest —
    /// SQLite is transactional, so a half-finished write rolled back — and
    /// if the connection is truly broken the next operation fails with ITS
    /// OWN error instead of a poisoning one. Guard: `0.13` poison test.
    fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Where this store lives (the `--db` spelling, kept verbatim).
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Open (or create) the workflow store.
    pub fn load(path: PathBuf) -> Self {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // The memory word travels WITH the store (see the `memory_err`
        // field): the CLI verbs refuse on it, the console's F4 row speaks
        // it — a silent fallback armed rows into a memory that dies with
        // the process (found live: `arm` said "armed workflow …" rc 0 and
        // the next process's `list` had never heard of it).
        let mut open_err: Option<String> = None;
        let conn = match Connection::open(&path) {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("workflow store ({path:?}): {e}; using in-memory");
                open_err = Some(format!("{e}"));
                Connection::open_in_memory().expect("in-memory sqlite")
            }
        };
        // The law covers every way a store ends up without a persistent
        // file: a refused path (the word carries the open failure's own
        // cause), an explicit memory address (`:memory:`), and an empty
        // address (SQLite's temp db — gone with the connection). The
        // verbs' refusal contract is about WHERE the rows live, not about
        // how it got there.
        let memory = open_err.is_some()
            || path.as_os_str().is_empty()
            || path.as_os_str() == std::ffi::OsStr::new(":memory:");
        let memory_err = if memory {
            Some(match open_err {
                Some(cause) => {
                    format!("{path:?}: {cause} — in-memory: nothing persists this session")
                }
                None => format!("{path:?} is in-memory: nothing persists this session"),
            })
        } else {
            None
        };
        // Cross-process robustness (audit): the CLI and the console SHARE
        // this file. The busy timeout is installed BEFORE the schema is
        // created: boot-time CREATE TABLE IF NOT EXISTS is a WRITE — on a
        // fresh store it raced the console's scan/publish writes un-guarded
        // and could fail outright (the wave-830 CLI-arm transient), while
        // every later write would have waited (the wave-831 find: the
        // timeout used to come after init_schema). With it installed first,
        // a colliding writer WAITS (up to 5 s) instead of erroring
        // "database is locked". WAL lets readers proceed while a writer
        // commits. Best-effort: exotic filesystems may refuse WAL — the
        // default journal + the timeout still apply.
        if let Err(e) = init_schema(&conn) {
            tracing::warn!("workflow schema init: {e}");
        }
        let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        Self {
            db: Mutex::new(conn),
            path,
            memory_err,
            read_word: std::sync::Mutex::new(None),
            write_word: std::sync::Mutex::new(None),
            reap_word: std::sync::Mutex::new(None),
        }
    }

    /// Why the store is in memory instead of the file — the open failure's
    /// own word. `None` = the file opened. The console keeps running on
    /// memory (the 1116 law: the session must not die on a broken path),
    /// but the word rides every mouth: the CLI verbs REFUSE (a verb that
    /// mutates a memory that dies with the process is a placebo), F4 says
    /// so on the console.
    #[must_use]
    pub fn memory_reason(&self) -> Option<&str> {
        self.memory_err.as_deref()
    }

    /// The listing reads' failure word (the 1309 law): WHY the board,
    /// journal and inbox may show less than the store holds — the last
    /// failing listing read's own why. `None` = reads are healthy (or the
    /// failing mouth has not spoken yet). The word clears only when the
    /// FAILING mouth reads cleanly again — another mouth's success says
    /// nothing about the broken one (the inbox answering while the board
    /// is empty must not erase the board's why).
    pub fn read_reason(&self) -> Option<String> {
        self.read_word
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, w)| w.clone())
    }

    /// The state writes' failure word (the 1310 twin of
    /// [`Self::read_reason`]): WHY the board may show a row the engine
    /// has already left (a failed transition self-heals on a later tick,
    /// but the window is a lie until it does) and why journal history
    /// may carry gaps. Same recovery law: the failing mouth's own clean
    /// write clears it — another mouth's success says nothing.
    pub fn write_reason(&self) -> Option<String> {
        self.write_word
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, w)| w.clone())
    }

    /// The boot-reap read's failure word (the 1309 law's fourth face):
    /// WHY the corpse-flip may be blind — letters delivered before a boot
    /// reap may sit on an executor the console already killed. Same
    /// recovery law as its siblings: the failing mouth's own clean read
    /// clears it — another mouth's success says nothing.
    pub fn reap_reason(&self) -> Option<String> {
        self.reap_word
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, w)| w.clone())
    }

    /// The console's F4 mouth (the 1306 row): WHY the store is degraded
    /// right now — the memory word first (1306), the write word second
    /// (1310), the read word third (1309), the boot-reap word fourth.
    /// In practice they never
    /// coexist (a store that cannot write usually cannot read either —
    /// the write word names its mouth, F4 says enough), so ONE row
    /// speaks whichever exists; `None` = healthy, the row stays silent
    /// (the clean geometry the settings pins hold).
    #[must_use]
    pub fn store_word(&self) -> Option<String> {
        if let Some(word) = self.memory_reason() {
            return Some(word.to_string());
        }
        if let Some(word) = self.write_reason() {
            return Some(format!(
                "{word} — writes are failing: the board may show rows the engine has already left"
            ));
        }
        if let Some(word) = self.read_reason() {
            return Some(format!(
                "{word} — rows cannot be listed: the board, journal and inbox show less than the store holds"
            ));
        }
        self.reap_reason().map(|w| {
            format!(
                "{w} — the corpse-flip is blind: a letter delivered before a boot reap may wait on an executor the console already killed (x withdraws)"
            )
        })
    }

    /// Record a listing read's outcome at the read mouths (the 1309 law):
    /// a failure carries its why (char-safe, the 1292 law), a success
    /// clears the word ONLY for the mouth that spoke it.
    fn note_read<T>(&self, what: &str, r: &Result<T>) {
        self.note_mouth("read", &self.read_word, what, r);
    }

    /// Record a state write's outcome (the 1310 twin) — same law, its own
    /// slot: a failing write must not be erased by a passing read.
    fn note_write<T>(&self, what: &str, r: &Result<T>) {
        self.note_mouth("write", &self.write_word, what, r);
    }

    /// The shared edge: a failure carries its why (char-safe, the 1292
    /// law) into ITS OWN slot; a success clears the slot only for the
    /// mouth that spoke it.
    fn note_mouth<T>(
        &self,
        kind: &str,
        slot: &std::sync::Mutex<Option<(String, String)>>,
        what: &str,
        r: &Result<T>,
    ) {
        let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
        match r {
            Ok(_) => {
                if slot.as_ref().is_some_and(|(w, _)| w == what) {
                    tracing::info!("workflow store {kind} recovered: {what}");
                    *slot = None;
                }
            }
            Err(e) => {
                let word = crate::workflow::truncate(&format!("{what}: {e:#}"), 200);
                tracing::warn!("workflow store {kind} failing: {word}");
                *slot = Some((what.to_string(), word));
            }
        }
    }

    /// Insert a freshly-armed workflow. A duplicate id is a quiet no-op (the
    /// armer gets `false`) — not an error — so re-arming after a lost reply is
    /// safe. Uses `ON CONFLICT DO NOTHING` (plain INSERT would raise).
    /// Records an `armed` event.
    pub fn insert(&self, wf: &Workflow) -> Result<bool> {
        // The boundary guard: the contract's spine must exist (every arm
        // path — CLI flag, TOML file, console form — funnels here; the
        // form refuses earlier, the boundary refuses always).
        crate::workflow::validate_spine(wf)?;
        let r = (|| -> Result<bool> {
            let conn = self.db();
            let n = conn
                .execute(
                    "INSERT INTO workflows (id, name, sources, join_mode, dst_agent, prompt, verify,
                                           max_iterations, require_gate, state, iterations, fired_task, note, created_at,
                                           state_changed_at, wake_at, fired_task_status)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)
                     ON CONFLICT(id) DO NOTHING",
                    rusqlite::params![
                        wf.id,
                        wf.name,
                        serde_json::to_string(&wf.sources).context("serialize sources")?,
                        wf.join.as_str(),
                        wf.dst_agent,
                        wf.prompt,
                        wf.verify
                            .as_ref()
                            .map(serde_json::to_string)
                            .transpose()
                            .context("serialize verify")?,
                        i64::from(wf.max_iterations),
                        i64::from(wf.require_gate),
                        wf.state,
                        i64::from(wf.iterations),
                        wf.fired_task,
                        wf.note,
                        wf.created_at as i64,
                        wf.state_changed_at as i64,
                        // u64 → i64: saturate at i64::MAX (year 292M) — u64::MAX would wrap
                        // negative and read back as 0.
                        wf.wake_at.map(|t| t.min(i64::MAX as u64) as i64),
                        wf.fired_task_status,
                    ],
                )
                .context("insert workflow")?;
            self.prune_ended_workflows_locked(&conn);
            if n == 1 {
                self.record_locked(
                    &conn,
                    "armed",
                    &wf.id,
                    &format!(
                        "join {} over {} {} → dst {}",
                        wf.join.as_str(),
                        wf.sources.len(),
                        crate::workflow::plural(wf.sources.len(), "source", "sources"),
                        wf.dst_agent
                    ),
                )?;
            }
            Ok(n == 1)
        })();
        // The write mouth (the 1310 law): an arm that never landed must
        // say so — the armer's rc says it too, but the store's own word
        // is what F4 shows while the window lasts.
        self.note_write("workflows insert", &r);
        r
    }

    /// All workflows, newest first.
    pub fn list(&self) -> Result<Vec<Workflow>> {
        self.query_many(
            &format!("SELECT {WF_COLS} FROM workflows ORDER BY created_at DESC"),
            [],
        )
    }

    /// All non-terminal workflows (the engine's working set).
    pub fn list_active(&self) -> Result<Vec<Workflow>> {
        let all = self.list()?;
        Ok(all
            .into_iter()
            .filter(super::workflow::Workflow::is_active)
            .collect())
    }

    pub fn get(&self, id: &str) -> Result<Option<Workflow>> {
        let conn = self.db();
        let mut stmt = conn.prepare(&format!("SELECT {WF_COLS} FROM workflows WHERE id = ?1"))?;
        let mut rows = stmt.query_map([id], row_to_wf)?;
        match rows.next() {
            Some(w) => Ok(Some(w?)),
            None => Ok(None),
        }
    }

    /// Every workflow whose fired task is known — the journal's `T` door
    /// (wave 772) matches a fired/re-fired line's 8-char task id against
    /// these, so a fired task's transcript opens from the row itself (the
    /// board's `t` kept its door; the journal is where the work streams).
    pub fn fired_task_workflows(&self) -> Result<Vec<Workflow>> {
        self.query_many(
            &format!(
                "SELECT {WF_COLS} FROM workflows \
                 WHERE fired_task IS NOT NULL ORDER BY state_changed_at DESC"
            ),
            [],
        )
    }

    /// Find a workflow by its human name (the declared-file load key).
    /// Newest first — one name should exist once in practice.
    /// How many workflows carry this name (the ambiguity count for the
    /// name-resolving verbs — the newest is chosen, but the operator
    /// should KNOW there was a choice).
    pub fn count_by_name(&self, name: &str) -> Result<usize> {
        let conn = self.db();
        Ok(conn.query_row(
            "SELECT count(*) FROM workflows WHERE name = ?1",
            [name],
            |r| r.get::<_, i64>(0),
        )? as usize)
    }

    pub fn find_by_name(&self, name: &str) -> Result<Option<Workflow>> {
        let conn = self.db();
        let mut stmt = conn.prepare(&format!(
            "SELECT {WF_COLS} FROM workflows WHERE name = ?1 ORDER BY created_at DESC LIMIT 1"
        ))?;
        let mut rows = stmt.query_map([name], row_to_wf)?;
        match rows.next() {
            Some(w) => Ok(Some(w?)),
            None => Ok(None),
        }
    }

    /// Every workflow carrying this exact name, newest first — the whole
    /// name family, not just the newest match. The verbs' hand-leading
    /// reads it: approve's refusal/receipt names the sibling that still
    /// holds a gate, cancel's note names what the name still holds open
    /// (the 1116 family's words half — the store knows, the words say).
    pub fn by_name_all(&self, name: &str) -> Result<Vec<Workflow>> {
        self.query_many(
            &format!("SELECT {WF_COLS} FROM workflows WHERE name = ?1 ORDER BY created_at DESC"),
            [name],
        )
    }

    /// Everything whose id starts with `prefix` — workflows, tracked
    /// resume tasks, envelopes: the three references the journal keys its
    /// events by. The human surfaces speak the 8-char handle
    /// (`engine::short_id` — the journal's `task <id8>` lines since wave
    /// 767, the board and host cards since wave 814), but the CLI verbs
    /// only took the full uuid or the exact name — every handle a human
    /// surface printed was a dead key on the headless side. This is the
    /// one resolution step behind `log`/`approve`/`cancel`: it never
    /// guesses — one match resolves, several come back and the verb
    /// refuses naming them. `substr` compares literally: `%`/`_` in the
    /// operator's text never widen the match (no LIKE).
    pub fn by_handle_prefix(&self, prefix: &str) -> Result<Vec<HandleHit>> {
        let conn = self.db();
        let n = prefix.chars().count() as i64;
        let mut out = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT id, name, state FROM workflows \
                 WHERE substr(id, 1, ?2) = ?1 ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map(rusqlite::params![prefix, n], |r| {
                Ok(HandleHit {
                    kind: "workflow",
                    id: r.get(0)?,
                    label: r.get(1)?,
                    state: Some(r.get(2)?),
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        }
        {
            let mut stmt = conn.prepare(
                "SELECT task_id, dialog, status FROM resume_tasks \
                 WHERE substr(task_id, 1, ?2) = ?1 ORDER BY id DESC",
            )?;
            let rows = stmt.query_map(rusqlite::params![prefix, n], |r| {
                Ok(HandleHit {
                    kind: "task",
                    id: r.get(0)?,
                    label: r.get(1)?,
                    state: Some(r.get(2)?),
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        }
        {
            // A WORKFLOW-fired task (the journal's `→ <id8> on local`
            // fire line and its end line) — its evidence is keyed by the
            // task id, the row lives on the workflow that fired it. The
            // book (wave 826) holds EVERY iteration's task — the live
            // probe of the first verify-loop arc caught the surviving
            // dead door: `redispatch` overwrites the `fired_task`
            // column, and iteration 1's handle (printed by the F3 line
            // and the `fired iteration 1 → task <id8>` log line) answered
            // "no events recorded".
            let mut stmt = conn.prepare(
                "SELECT ft.task_id, w.name FROM fired_tasks ft \
                 JOIN workflows w ON w.id = ft.workflow_id \
                 WHERE substr(ft.task_id, 1, ?2) = ?1 \
                 ORDER BY ft.at DESC",
            )?;
            let rows = stmt.query_map(rusqlite::params![prefix, n], |r| {
                Ok(HandleHit {
                    kind: "task",
                    id: r.get(0)?,
                    label: r.get(1)?,
                    state: None,
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        }
        {
            let mut stmt = conn.prepare(
                "SELECT id, topic, state FROM envelopes \
                 WHERE substr(id, 1, ?2) = ?1 ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map(rusqlite::params![prefix, n], |r| {
                Ok(HandleHit {
                    kind: "message",
                    id: r.get(0)?,
                    label: r.get(1)?,
                    state: Some(r.get(2)?),
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        }
        {
            // A LETTER's dispatched task (the journal's `delivered →
            // task <id8>` line, wave 817): its handle is a WORKING key
            // like every task handle — the evidence rides with the owner
            // envelope (events_for bridges), and the log header names the
            // message. Letters never enter resume_tasks, so a collision
            // with the tracked-task query above cannot happen.
            let mut stmt = conn.prepare(
                "SELECT task_id, topic FROM envelopes \
                 WHERE task_id IS NOT NULL AND substr(task_id, 1, ?2) = ?1 \
                 ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map(rusqlite::params![prefix, n], |r| {
                Ok(HandleHit {
                    kind: "task",
                    id: r.get(0)?,
                    label: r.get(1)?,
                    state: None,
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    /// Ended:cancelled workflows whose `fired_task` is set — the engine's
    /// cancel pass dispatches `TaskCancel` for each (once; the journal is
    /// the dedup).
    pub fn cancelled_with_fired_task(&self) -> Result<Vec<Workflow>> {
        self.query_many(
            &format!(
                "SELECT {WF_COLS} FROM workflows \
                 WHERE state = 'ended:cancelled' AND fired_task IS NOT NULL"
            ),
            [],
        )
    }

    /// Guarded transition: move `id` from state-rank `from` to exactly `to`
    /// (a full state string). Returns the row as stored AFTER (None if the
    /// row vanished). `Ok(false)` = guard rejected (someone else moved first).
    pub fn transition(&self, id: &str, from: &str, to: &str) -> Result<bool> {
        // `from`/`to` are state STRINGS; compare by rank prefix (needs_human
        // may carry different reasons).
        let conn = self.db();
        let current: Option<String> = conn
            .query_row("SELECT state FROM workflows WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(cur) = current else { return Ok(false) };
        if state_rank(&cur) != state_rank(from) || state_rank(to) < state_rank(&cur) {
            return Ok(false);
        }
        let n = conn
            .execute(
                "UPDATE workflows SET state = ?2, state_changed_at = ?4 WHERE id = ?1 AND state = ?3",
                rusqlite::params![id, to, cur, now_ms() as i64],
            )
            .context("transition workflow")?;
        if n == 1 {
            self.record_locked(&conn, "state", id, &format!("{cur} → {to}"))?;
        }
        Ok(n == 1)
    }

    /// Record a dispatch: `approved|armed → fired`, bump `iterations`, and set
    /// `fired_task` — one guarded UPDATE, so a crash can never split the three.
    pub fn set_fired(&self, id: &str, fired_task: &str, iterations: u32) -> Result<bool> {
        let r = (|| -> Result<bool> {
            let conn = self.db();
            // The note dies with the fire: a stale `tick error: …` must not
            // ride a healthy fired row (audit: the note was never cleared).
            let n = conn
                .execute(
                    "UPDATE workflows SET state = 'fired', fired_task = ?2, iterations = ?3, state_changed_at = ?4, note = NULL, fired_task_status = NULL
                     WHERE id = ?1 AND state IN ('armed', 'approved')",
                    rusqlite::params![id, fired_task, i64::from(iterations), now_ms() as i64],
                )
                .context("set fired")?;
            if n == 1 {
                // The handle book (wave 826): the task id becomes a permanent
                // key — the journal speaks it, `drover log <id8>` must open it,
                // even after a redispatch overwrites the `fired_task` column.
                conn.execute(
                    "INSERT INTO fired_tasks (workflow_id, task_id, iteration, at) \
                     VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![id, fired_task, i64::from(iterations), now_ms() as i64],
                )
                .context("record fired task handle")?;
                self.record_locked(
                    &conn,
                    "fired",
                    id,
                    // The evidence trail speaks the handle currency (the 811
                    // class): the journal line names the task the short way —
                    // the id8 opens `drover log <id8>` (wave 815), the full
                    // uuid stays in fired_task (machine truth).
                    &format!(
                        "iteration {iterations} → task {}",
                        crate::engine::short_id(fired_task)
                    ),
                )?;
            }
            Ok(n == 1)
        })();
        self.note_write("set fired", &r);
        r
    }

    /// Re-dispatch a follow-up iteration: `fired|verifying → fired` with a new
    /// (task id and iteration count. Like `set_fired`, erases the note — a
    /// mid-flight row tells the truth about THIS flight, not the last).
    /// task id and iteration count. This is the verify-loop path (and the
    /// crash-recovery path for a `fired` row that lost its task id): the
    /// workflow is mid-flight, so only these two states may re-fire.
    pub fn redispatch(&self, id: &str, fired_task: &str, iterations: u32) -> Result<bool> {
        let r = (|| -> Result<bool> {
            let conn = self.db();
            let n = conn
                .execute(
                    "UPDATE workflows SET state = 'fired', fired_task = ?2, iterations = ?3, state_changed_at = ?4, note = NULL, fired_task_status = NULL
                     WHERE id = ?1 AND state IN ('fired', 'verifying')",
                    rusqlite::params![id, fired_task, i64::from(iterations), now_ms() as i64],
                )
                .context("redispatch workflow")?;
            if n == 1 {
                // The re-fired task joins the handle book (wave 826): iteration
                // 2's id must open the evidence as readily as iteration 1's.
                conn.execute(
                    "INSERT INTO fired_tasks (workflow_id, task_id, iteration, at) \
                     VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![id, fired_task, i64::from(iterations), now_ms() as i64],
                )
                .context("record redispatched task handle")?;
                self.record_locked(
                    &conn,
                    "redispatch",
                    id,
                    // Same handle currency as `set_fired` — the re-fire is the
                    // same verb family, the same reader.
                    &format!(
                        "iteration {iterations} → task {}",
                        crate::engine::short_id(fired_task)
                    ),
                )?;
            }
            Ok(n == 1)
        })();
        self.note_write("redispatch", &r);
        r
    }

    /// The host's word for the fired task right now (`queued` / `running`),
    /// from the `fired` poll. Guarded to `state = 'fired'` — a terminal or
    /// parked row keeps whatever it had, and no renderer reads it there.
    /// The engine writes on CHANGE only, so a parked host costs no writes.
    pub fn set_fired_task_status(&self, id: &str, word: &str) -> Result<()> {
        let r = (|| -> Result<()> {
            let conn = self.db();
            conn.execute(
                "UPDATE workflows SET fired_task_status = ?2 WHERE id = ?1 AND state = 'fired'",
                rusqlite::params![id, word],
            )
            .context("set fired task status")?;
            Ok(())
        })();
        self.note_write("fired status", &r);
        r
    }

    /// Park at the gate: `armed → needs_human:<reason>`.
    pub fn set_needs_human(&self, id: &str, reason: &str) -> Result<bool> {
        let r = (|| -> Result<bool> {
            let conn = self.db();
            let n = conn
                .execute(
                    // Park from `armed` (the join met) AND from `approved` (the
                    // sources changed shape while gated — the re-park contract,
                    // wave 161: the approval is void when the world moved).
                    "UPDATE workflows SET state = ?2, note = ?3, state_changed_at = ?4 WHERE id = ?1 AND state IN ('armed', 'approved')",
                    rusqlite::params![id, format!("needs_human:{reason}"), reason, now_ms() as i64],
                )
                .context("set needs_human")?;
            if n == 1 {
                self.record_locked(&conn, "parked", id, reason)?;
            }
            Ok(n == 1)
        })();
        self.note_write("park", &r);
        r
    }

    /// Human approved: `needs_human:* → approved` (any reason matches — the
    /// approver read the note). The parked read is the MACHINE's (the 1359
    /// law's writer half): every machine-legal spelling of the park counts
    /// — the `LIKE 'needs_human%'` head grammar told a human "is not parked
    /// at a gate" for a legal-but-padded row and left the gate stuck.
    pub fn approve(&self, id: &str) -> Result<bool> {
        let r = (|| -> Result<bool> {
            let conn = self.db();
            let cur: Option<String> = conn
                .query_row("SELECT state FROM workflows WHERE id = ?1", [id], |r| {
                    r.get(0)
                })
                .optional()
                .context("approve workflow")?;
            let parked = cur
                .as_deref()
                .is_some_and(|s| matches!(WfState::parse(s), Some(WfState::NeedsHuman { .. })));
            let n = if parked {
                // The write re-checks the exact string it read (the
                // [`Self::transition`] pattern): a concurrent move makes
                // the write miss and the receipt honest.
                conn.execute(
                    "UPDATE workflows SET state = 'approved', state_changed_at = ?2
                     WHERE id = ?1 AND state = ?3",
                    rusqlite::params![id, now_ms() as i64, cur],
                )
                .context("approve workflow")?
            } else {
                0
            };
            if n == 1 {
                self.record_locked(&conn, "approved", id, "gate released by a human")?;
            }
            Ok(n == 1)
        })();
        self.note_write("approve", &r);
        r
    }

    /// Kill a workflow from ANY live state (or replace one ending with another).
    /// Idempotent per ending: already-`cancelled` → false.
    pub fn set_ended(&self, id: &str, ending: Ending, note: Option<&str>) -> Result<bool> {
        let r = (|| -> Result<bool> {
            let conn = self.db();
            let to = format!("ended:{}", ending.as_str());
            let n = conn
                .execute(
                    "UPDATE workflows SET state = ?2, note = COALESCE(?3, note), state_changed_at = ?4
                     WHERE id = ?1 AND state <> ?2",
                    rusqlite::params![id, to, note, now_ms() as i64],
                )
                .context("set ended")?;
            if n == 1 {
                self.record_locked(
                    &conn,
                    "ended",
                    id,
                    &format!("{} — {}", ending.as_str(), note.unwrap_or("(no note)")),
                )?;
            }
            Ok(n == 1)
        })();
        self.note_write("set ended", &r);
        r
    }

    /// Cancel = end with `cancelled` (the console's `x`, the CLI's `cancel`).
    /// The operator's cancel is a verdict on a LIVE workflow — it never
    /// rewrites one that already stands (wave 884): an `x` on an
    /// `ended:blocked` row used to re-label it `cancelled`, erasing the WHY
    /// from the row while the words claimed an honest no-op. The engine's
    /// own endings keep `set_ended`'s newest-wins (their races run between
    /// engine paths); the operator's hand stops at the first verdict. The
    /// ended-guard still closes in the WHERE (the 898/964 lesson): the
    /// write re-checks the exact state string it read, so an engine
    /// ending that lands between the read and the write makes the cancel
    /// miss — never a relabel. The journal line stays byte-identical to
    /// `set_ended`'s.
    pub fn cancel(&self, id: &str) -> Result<bool> {
        let conn = self.db();
        // The already-ended read is the MACHINE's (the 1359 law's writer
        // half): EVERY machine-legal spelling of an ending is final —
        // wave 884's "an ending is never rewritten" held only for the
        // head grammar (`NOT LIKE 'ended%'` let a padded-but-legal
        // ` ended:done` take a second verdict). A row the machine cannot
        // parse holds NO verdict — the cancel repairs it to a legal one
        // instead of lying "was already ended". The write re-checks the
        // exact string it read (the [`Self::transition`] pattern): a
        // concurrent move makes the write miss and the receipt honest.
        let cur: Option<String> = conn
            .query_row("SELECT state FROM workflows WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()
            .context("cancel workflow")?;
        let Some(cur) = cur else {
            return Ok(false);
        };
        if WfState::parse(&cur).is_some_and(|s| s.is_ended()) {
            return Ok(false);
        }
        let n = conn
            .execute(
                "UPDATE workflows SET state = 'ended:cancelled',
                        note = COALESCE(?2, note), state_changed_at = ?3
                 WHERE id = ?1 AND state = ?4",
                rusqlite::params![id, "cancelled by operator", now_ms() as i64, cur],
            )
            .context("cancel workflow")?;
        if n == 1 {
            self.record_locked(&conn, "ended", id, "cancelled — cancelled by operator")?;
        }
        Ok(n == 1)
    }

    /// The operator's broom (compozy's archived-cleanup parity): delete
    /// EVERY ended row at once — the manual trigger of the same hygiene
    /// the history cap performs silently (the newest-100 prune; see
    /// [`WORKFLOW_HISTORY_CAP`], the same `ended:%` predicate). Active
    /// rows are never touched: their engine poll is the only thing
    /// watching them. Returns the number of rows deleted — the summary
    /// toast speaks the STORE's count, not the board snapshot's. The
    /// trails stop resolving in `drover log`: the name and the handle die
    /// with the row (only a remembered full id still reaches the events
    /// window) — the sweep clears the BOARD, and the ask's words say so.
    pub fn clear_ended(&self) -> Result<usize> {
        let conn = self.db();
        let n = conn
            .execute("DELETE FROM workflows WHERE state LIKE 'ended:%'", [])
            .context("clear ended workflows")?;
        Ok(n)
    }

    /// Set a workflow's status note. The verdict border (§5 spine, the
    /// 884 rule's workflow twin): an ENDED row's note is its verdict's WHY
    /// ("cancelled by operator", the verify verdict, the stall reason) —
    /// a step that ended the row mid-flight cannot rewrite it. The tick
    /// reads its working set once; a step can stand in a wire call for
    /// seconds while the operator cancels — the step's late note (a tick
    /// error, an unreachable dst) used to land ON the ended row and
    /// replace the WHY with this flight's words. A live row's note is its
    /// own (the mid-flight truth, the wave-826/898 note discipline); the
    /// write silently refuses where a verdict stands (the note column is
    /// status, not an event — nothing journals a refusal).
    pub fn set_note(&self, id: &str, note: &str) -> Result<()> {
        let r = (|| -> Result<()> {
            let conn = self.db();
            // The verdict border reads the MACHINE (the 1359 law's writer
            // half): an ending in ANY machine-legal spelling is final —
            // the `NOT LIKE 'ended%'` head grammar let a padded-but-legal
            // ` ended:done` take a step's late note and lose its WHY. A
            // row the machine cannot parse holds no verdict — a note may
            // land (the write re-checks the exact string it read).
            let cur: Option<String> = conn
                .query_row("SELECT state FROM workflows WHERE id = ?1", [id], |r| {
                    r.get(0)
                })
                .optional()
                .context("set workflow note")?;
            if cur
                .as_deref()
                .and_then(WfState::parse)
                .is_some_and(|s| s.is_ended())
            {
                return Ok(());
            }
            conn.execute(
                "UPDATE workflows SET note = ?2 WHERE id = ?1 AND state = ?3",
                rusqlite::params![id, note, cur.as_deref().unwrap_or("")],
            )
            .context("set workflow note")?;
            Ok(())
        })();
        self.note_write("set note", &r);
        r
    }

    /// The note dies WITHOUT a replacement — a recovery erasing the break
    /// word it survived (`set_fired`/`redispatch` already ride `note =
    /// NULL` in their own UPDATEs; this is the same law for recoveries
    /// that change no state, like a healed poll answering Running). NULL,
    /// never an empty string — the house law is "no note", and the board
    /// and `drover list` read the absence, not a blank. The SAME verdict
    /// border as [`Self::set_note`]: an ended row keeps its WHY.
    pub fn clear_note(&self, id: &str) -> Result<()> {
        let r = (|| -> Result<()> {
            let conn = self.db();
            let cur: Option<String> = conn
                .query_row("SELECT state FROM workflows WHERE id = ?1", [id], |r| {
                    r.get(0)
                })
                .optional()
                .context("clear workflow note")?;
            if cur
                .as_deref()
                .and_then(WfState::parse)
                .is_some_and(|s| s.is_ended())
            {
                return Ok(());
            }
            conn.execute(
                "UPDATE workflows SET note = NULL WHERE id = ?1 AND state = ?2",
                rusqlite::params![id, cur.as_deref().unwrap_or("")],
            )
            .context("clear workflow note")?;
            Ok(())
        })();
        self.note_write("clear note", &r);
        r
    }

    /// Append one recorded event (the run journal — every fire, verify,
    /// ending, delivery; `drover log` prints it). `reference` is the workflow
    /// or envelope id it belongs to.
    pub fn record(&self, kind: &str, reference: &str, detail: &str) -> Result<()> {
        let r = {
            let conn = self.db();
            self.record_locked(&conn, kind, reference, detail)
        };
        self.note_write("journal event", &r);
        r
    }

    /// `record` for a caller that already holds the connection mutex
    /// (transition methods — never deadlock: both take the one mutex).
    fn record_locked(
        &self,
        conn: &Connection,
        kind: &str,
        reference: &str,
        detail: &str,
    ) -> Result<()> {
        conn.execute(
            "INSERT INTO events (at, kind, reference, detail) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![now_ms() as i64, kind, reference, detail],
        )
        .context("record event")?;
        self.prune_events_locked(conn);
        Ok(())
    }

    /// Record an event only when it differs from the reference's NEWEST
    /// event. Identical consecutive retries — a queued envelope knocking
    /// on a dead destination every tick — would flood the events table,
    /// and the prune SPARES live references (wave 69): that flood would be
    /// unbounded. A changed reason is news; the same reason is noise.
    pub fn record_new_only(&self, kind: &str, reference: &str, detail: &str) -> Result<()> {
        let newest = self.events(reference)?.pop();
        if newest.as_ref().map(|e| e.detail.as_str()) == Some(detail) {
            return Ok(());
        }
        self.record(kind, reference, detail)
    }

    /// Recorded events for one workflow/envelope id, newest last.
    pub fn events(&self, reference: &str) -> Result<Vec<Event>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT at, kind, reference, detail FROM events WHERE reference = ?1 ORDER BY at, rowid",
        )?;
        let rows = stmt.query_map([reference], |r| {
            Ok(Event {
                at: r.get::<_, i64>(0)?.max(0) as u64,
                kind: r.get(1)?,
                reference: r.get(2)?,
                detail: r.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for e in rows {
            out.push(e?);
        }
        Ok(out)
    }

    /// The workflow whose fired task this is (the journal's `task <id8>`
    /// handle resolves through it; the log header names the owner).
    pub fn workflow_by_fired_task(&self, task_id: &str) -> Result<Option<Workflow>> {
        let conn = self.db();
        let mut stmt = conn.prepare(&format!(
            "SELECT {WF_COLS} FROM workflows WHERE fired_task = ?1 LIMIT 1"
        ))?;
        let mut rows = stmt.query_map([task_id], row_to_wf)?;
        rows.next().transpose().map_err(Into::into)
    }

    /// The owner workflow ROW of a fired task's reference — the header's
    /// state-bearing leg: the current column first, then the superseded
    /// book (the exact bridge [`Self::events_for`] rides, so the header
    /// and the trail it prints can never disagree about whose story it
    /// is). A reference that is no workflow-fired task — a letter, a
    /// resumed dialog's task — returns None: their states speak on their
    /// own faces (`inbox --full`, the live header).
    pub fn workflow_by_any_fired_task(&self, task_id: &str) -> Result<Option<Workflow>> {
        if let Some(w) = self.workflow_by_fired_task(task_id)? {
            return Ok(Some(w));
        }
        match self.fired_task_owner(task_id)? {
            Some(owner) => self.get(&owner),
            None => Ok(None),
        }
    }

    /// The owner workflow of ANY task the workflow ever fired (the
    /// handle book, wave 826): current AND superseded iterations. The
    /// evidence bridge for a journal-spoken handle the `fired_task`
    /// column no longer remembers.
    fn fired_task_owner(&self, task_id: &str) -> Result<Option<String>> {
        let conn = self.db();
        let mut stmt =
            conn.prepare("SELECT workflow_id FROM fired_tasks WHERE task_id = ?1 LIMIT 1")?;
        let mut rows = stmt.query_map([task_id], |r| r.get::<_, String>(0))?;
        rows.next().transpose().map_err(Into::into)
    }

    /// The owner's NAME, for the log header: `drover log <task-id8>` must
    /// say whose story it prints — a superseded iteration says the
    /// workflow's name like the current one does (the live probe caught
    /// the empty parentheses: `== d3cff282… () ==`).
    pub fn fired_task_owner_name(&self, task_id: &str) -> Result<Option<String>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT w.name FROM fired_tasks ft \
             JOIN workflows w ON w.id = ft.workflow_id \
             WHERE ft.task_id = ?1 LIMIT 1",
        )?;
        let mut rows = stmt.query_map([task_id], |r| r.get::<_, String>(0))?;
        rows.next().transpose().map_err(Into::into)
    }

    /// The workflow's whole fire book (the wave-826 table, 1146's reader):
    /// every iteration's (task id, iteration number), oldest first — the
    /// paper-trail the console's transcript walk rides. The CLI could
    /// always resolve any iteration by handle (`drover log <id8>`); the
    /// console's `t` landed on the CURRENT `fired_task` only, so a
    /// verify-loop's earlier iterations were invisible in the UI — their
    /// output survived only as a 500-char tail in the ended note. Unknown
    /// id → empty; a single-dispatch workflow carries one entry.
    pub fn fire_history(&self, workflow_id: &str) -> Result<Vec<(String, u32)>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT task_id, iteration FROM fired_tasks \
             WHERE workflow_id = ?1 ORDER BY at ASC, iteration ASC",
        )?;
        let rows = stmt.query_map(rusqlite::params![workflow_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u32))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// The letter a dispatched task belongs to: the delivery's
    /// `fleet.dispatch` task id rides `envelopes.task_id` only (letters
    /// are not dialog resumes and never enter `resume_tasks`), so this
    /// is the one door from a task back to its owner envelope — the
    /// evidence bridge for `drover log <task-id>` and the human slot of
    /// its header.
    pub fn envelope_by_task_id(&self, task_id: &str) -> Result<Option<crate::envelope::Envelope>> {
        let conn = self.db();
        let mut stmt = conn.prepare(&format!(
            "SELECT {ENV_COLS} FROM envelopes WHERE task_id = ?1 LIMIT 1"
        ))?;
        let mut rows = stmt.query_map([task_id], row_to_env)?;
        rows.next().transpose().map_err(Into::into)
    }

    /// The evidence behind `drover log <reference>` — and for a
    /// WORKFLOW-fired task id, the owning workflow's journal (the task's
    /// story IS the workflow's: `fired → task 20f43489 … → ended`). Found
    /// live: a fired task's rows are keyed by the WORKFLOW id, so `drover
    /// log <task-id>` answered "no events recorded" at ANY length — the
    /// README's own contract, dead until this fallback. A resume task
    /// keeps its own rows (waves 767–769) and is never touched here.
    pub fn events_for(&self, reference: &str) -> Result<Vec<Event>> {
        let mut events = self.events(reference)?;
        if events.is_empty() {
            if let Some(w) = self.workflow_by_fired_task(reference)? {
                events = self.events(&w.id)?;
            }
        }
        if events.is_empty() {
            // A SUPERSEDED fired task (wave 826, live find): the verify
            // loop re-fires, the column moves to the new id, and the old
            // iteration's handle — printed by the journal — went dead.
            // The handle book knows every iteration's owner.
            if let Some(owner) = self.fired_task_owner(reference)? {
                events = self.events(&owner)?;
            }
        }
        if events.is_empty() {
            // A LETTER's dispatched task: its arc lives under the
            // envelope's id (queued → delivered → reply/failed/withdraw),
            // never under the task id — `drover log <task-id>` said "no
            // events recorded" for a handle the journal itself prints
            // (`delivered → task <id8>`, wave 817). The evidence rides
            // with the owner, same as the fired-task bridge above.
            if let Some(e) = self.envelope_by_task_id(reference)? {
                events = self.events(&e.id)?;
            }
        }
        Ok(events)
    }

    // === Resume-task tracking (BACKLOG #29) ===============================

    /// Record a queued resume-task: the engine polls it to the end and the
    /// F3 journal speaks the start and the end (the toast alone used to be
    /// the whole story — the end of the work was invisible anywhere).
    /// Called by both resume doors (the console's drain, the app's card)
    /// at the moment the host answers `TaskQueued`.
    pub fn track_resume_task(&self, agent: &str, dialog: &str, task_id: &str) -> Result<()> {
        let conn = self.db();
        conn.execute(
            "INSERT INTO resume_tasks (agent, dialog, task_id, announced, status, created_at, status_word_at) \
             VALUES (?1, ?2, ?3, 0, 'live', ?4, ?4)",
            rusqlite::params![agent, dialog, task_id, now_ms() as i64],
        )
        .context("track resume task")?;
        self.prune_resume_tasks_locked(&conn);
        Ok(())
    }

    /// Every resume-task still awaiting its end (the engine's poll list).
    pub fn live_resume_tasks(&self) -> Result<Vec<ResumeTask>> {
        let r = (|| -> Result<Vec<ResumeTask>> {
            let conn = self.db();
            let mut stmt = conn.prepare(
                "SELECT id, agent, dialog, task_id, announced, status, created_at, ended_at, status_word, status_word_at \
                   FROM resume_tasks WHERE status = 'live' ORDER BY id",
            )?;
            let rows = stmt.query_map([], row_to_resume)?;
            let mut out = Vec::new();
            for r in rows {
                out.push(r?);
            }
            Ok(out)
        })();
        self.note_read("resume tasks", &r);
        r
    }

    /// Every resume-task row — live AND ended, newest first (a short-id
    /// collision resolves to the newest). The journal's `T` door (wave 771)
    /// matches a row's 8-char id against these: an ENDED task's transcript
    /// stays reachable from the row that speaks it, not only from the CLI.
    pub fn all_resume_tasks(&self) -> Result<Vec<ResumeTask>> {
        let r = (|| -> Result<Vec<ResumeTask>> {
            let conn = self.db();
            let mut stmt = conn.prepare(
                "SELECT id, agent, dialog, task_id, announced, status, created_at, ended_at, status_word, status_word_at \
                   FROM resume_tasks ORDER BY id DESC",
            )?;
            let rows = stmt.query_map([], row_to_resume)?;
            let mut out = Vec::new();
            for r in rows {
                out.push(r?);
            }
            Ok(out)
        })();
        self.note_read("resume tasks", &r);
        r
    }

    /// The engine spoke the start line — never again (a boot must not
    /// re-announce history).
    pub fn mark_resume_task_announced(&self, id: i64) -> Result<()> {
        self.db()
            .execute("UPDATE resume_tasks SET announced = 1 WHERE id = ?1", [id])
            .context("mark resume task announced")?;
        Ok(())
    }

    /// The tracked resume-task behind a host's task id — the CLI's `log`
    /// header reads the human words (dialog, agent) from here.
    pub fn resume_task_by_task_id(&self, task_id: &str) -> Result<Option<ResumeTask>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT id, agent, dialog, task_id, announced, status, created_at, ended_at, status_word, status_word_at \
               FROM resume_tasks WHERE task_id = ?1 ORDER BY id DESC LIMIT 1",
        )?;
        let mut rows = stmt.query_map([task_id], row_to_resume)?;
        rows.next().transpose().map_err(Into::into)
    }

    /// The host's word for the live task (queued / running) — the row
    /// remembers what was last SPOKEN (the engine speaks on change only).
    pub fn set_resume_task_status_word(&self, id: i64, word: &str) -> Result<()> {
        self.db()
            .execute(
                "UPDATE resume_tasks SET status_word = ?2, status_word_at = ?3 WHERE id = ?1",
                rusqlite::params![id, word, now_ms() as i64],
            )
            .context("set resume task status word")?;
        Ok(())
    }

    /// The spawn ledger (BACKLOG #72, our half): remember a process this
    /// console spawned, keyed (kind, boot-id) — one row per boot of THIS
    /// store. The next boot's reaper reads the rows and cleans up after
    /// consoles that died without their teardown.
    pub fn record_spawn(&self, rec: &SpawnLedger) -> Result<()> {
        self.db()
            .execute(
                "INSERT INTO spawn_ledger (kind, boot_id, pid, exe, proc_start_ticks, \
                     console_pid, console_start_ticks, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
                 ON CONFLICT(kind, boot_id) DO UPDATE SET \
                     pid = excluded.pid, exe = excluded.exe, \
                     proc_start_ticks = excluded.proc_start_ticks, \
                     console_pid = excluded.console_pid, \
                     console_start_ticks = excluded.console_start_ticks, \
                     created_at = excluded.created_at",
                rusqlite::params![
                    rec.kind,
                    rec.boot_id,
                    rec.pid,
                    rec.exe,
                    rec.proc_start_ticks as i64,
                    rec.console_pid,
                    rec.console_start_ticks as i64,
                    rec.created_at as i64,
                ],
            )
            .context("record spawn ledger")?;
        Ok(())
    }

    /// Every ledger row of a kind — the reaper's reading list.
    pub fn spawn_rows(&self, kind: &str) -> Result<Vec<SpawnLedger>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT kind, boot_id, pid, exe, proc_start_ticks, console_pid, \
                     console_start_ticks, created_at \
             FROM spawn_ledger WHERE kind = ?1 ORDER BY created_at",
        )?;
        let rows = stmt
            .query_map(rusqlite::params![kind], |r| {
                Ok(SpawnLedger {
                    kind: r.get(0)?,
                    boot_id: r.get(1)?,
                    pid: r.get::<_, i64>(2)?.max(0) as u32,
                    exe: r.get(3)?,
                    proc_start_ticks: r.get::<_, i64>(4)?.max(0) as u64,
                    console_pid: r.get::<_, i64>(5)?.max(0) as u32,
                    console_start_ticks: r.get::<_, i64>(6)?.max(0) as u64,
                    created_at: r.get::<_, i64>(7)?.max(0) as u64,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// One ledger row served its purpose (reaped, or proven stale) — gone.
    pub fn forget_spawn(&self, kind: &str, boot_id: &str) -> Result<()> {
        self.db()
            .execute(
                "DELETE FROM spawn_ledger WHERE kind = ?1 AND boot_id = ?2",
                rusqlite::params![kind, boot_id],
            )
            .context("forget spawn ledger row")?;
        Ok(())
    }

    /// The reaper's second hand: remember the moment an orphan companion
    /// died. One row (kind 'last'), upserted per reap — the engine reads
    /// it to end fired rows whose executor died with the orphan.
    pub fn record_boot_reap(&self, pid: u32, at: u64) -> Result<()> {
        self.db()
            .execute(
                "INSERT INTO boot_reaps (kind, pid, at) VALUES ('last', ?1, ?2) \
                 ON CONFLICT(kind) DO UPDATE SET pid = excluded.pid, at = excluded.at",
                rusqlite::params![pid, at as i64],
            )
            .context("record boot reap")?;
        Ok(())
    }

    /// The last boot reap (pid, when) — None if this db never reaped one.
    pub fn last_boot_reap(&self) -> Result<Option<(u32, u64)>> {
        let r = self.read_boot_reap();
        // The boot-reap read's own mouth (the 1309 law's fourth face): the
        // corpse-flip (1349/1351) is blind while this read fails — the word
        // names the mouth and the why, its own recovery clears it. The
        // caller's honest `None` stands (an unproven death never flips a
        // letter); the word is what says WHY the wait may outlive a corpse.
        self.note_mouth("read", &self.reap_word, "boot reap", &r);
        r
    }

    /// The bare read behind [`Self::last_boot_reap`]'s mouth.
    fn read_boot_reap(&self) -> Result<Option<(u32, u64)>> {
        let conn = self.db();
        let row = conn.query_row(
            "SELECT pid, at FROM boot_reaps WHERE kind = 'last'",
            [],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?.max(0) as u32,
                    r.get::<_, i64>(1)?.max(0) as u64,
                ))
            },
        );
        match row {
            Ok(v) => Ok(Some(v)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e).context("read boot reap"),
        }
    }

    /// The cached dialog title for (agent, provider, session id) — the
    /// app's resume door labels the tracked row with the dialog's TITLE
    /// (what the operator picked), not the provider's opaque session id.
    /// The cache is the scans' (`host_sessions`); a miss (the dialog not
    /// indexed yet) keeps the id — honest fallback.
    pub fn cached_session_title(
        &self,
        agent: &str,
        provider: &str,
        session_id: &str,
    ) -> Result<Option<String>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT title FROM host_sessions \
                      WHERE agent = ?1 AND provider = ?2 AND session_id = ?3",
        )?;
        let mut rows = stmt.query_map(rusqlite::params![agent, provider, session_id], |r| {
            r.get::<_, String>(0)
        })?;
        rows.next().transpose().map_err(Into::into)
    }

    /// The poll saw the end: status word (done / failed / vanished) + when.
    /// The row leaves the live list — the poll stops.
    pub fn end_resume_task(&self, id: i64, status: &str) -> Result<()> {
        self.db()
            .execute(
                "UPDATE resume_tasks SET status = ?2, ended_at = ?3 WHERE id = ?1",
                rusqlite::params![id, status, now_ms() as i64],
            )
            .context("end resume task")?;
        Ok(())
    }

    /// Cap the ended resume-tasks (the newest [`RESUME_TASK_CAP`]); a LIVE
    /// row is never pruned — its poll is the only thing that speaks its
    /// end (the events-prune rule: a running thing's evidence cannot
    /// vanish under it).
    fn prune_resume_tasks_locked(&self, conn: &Connection) {
        if let Err(e) = conn.execute(
            "DELETE FROM resume_tasks WHERE status != 'live' AND id NOT IN \
             (SELECT id FROM resume_tasks ORDER BY id DESC LIMIT ?1)",
            rusqlite::params![RESUME_TASK_CAP as i64],
        ) {
            tracing::warn!("resume tasks prune: {e}");
        }
    }

    // === Cached host dialogs ==============================================

    /// Replace one host's cached dialog list with what its agent just reported.
    /// Replace-not-append on purpose: a session the host no longer lists was
    /// archived/deleted there, and a stale row would offer a resume that fails.
    /// The cache still ACCUMULATES across drover runs — that is the point: the
    /// console shows the last known dialogs before (or instead of) a scan.
    pub fn replace_sessions(
        &self,
        agent: &str,
        list: &[remote_agents_shared::SessionMeta],
    ) -> Result<()> {
        let mut conn = self.db();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM host_sessions WHERE agent = ?1", [agent])?;
        {
            let mut ins = tx.prepare(
                "INSERT OR REPLACE INTO host_sessions
                   (agent, provider, session_id, title, updated, cwd, resumable)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for s in list {
                ins.execute(rusqlite::params![
                    agent,
                    s.provider,
                    s.id,
                    s.title,
                    s.updated as i64,
                    s.cwd,
                    i64::from(s.resumable),
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Every host's cached dialogs, newest first within a host.
    pub fn cached_sessions(
        &self,
    ) -> Result<std::collections::HashMap<String, Vec<remote_agents_shared::SessionMeta>>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT agent, provider, session_id, title, updated, cwd, resumable
               FROM host_sessions ORDER BY agent, updated DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                remote_agents_shared::SessionMeta {
                    provider: r.get(1)?,
                    id: r.get(2)?,
                    title: r.get(3)?,
                    updated: r.get::<_, i64>(4)?.max(0) as u64,
                    cwd: r.get(5)?,
                    resumable: r.get::<_, i64>(6)? != 0,
                },
            ))
        })?;
        let mut out: std::collections::HashMap<String, Vec<remote_agents_shared::SessionMeta>> =
            std::collections::HashMap::new();
        for row in rows {
            let (agent, meta) = row?;
            out.entry(agent).or_default().push(meta);
        }
        Ok(out)
    }

    // === Fleet messages (envelopes) =======================================

    /// Queue a message for delivery on the next engine tick.
    pub fn queue_envelope(
        &self,
        to_agent: &str,
        topic: &str,
        payload: &str,
        from: &str,
    ) -> Result<crate::envelope::Envelope> {
        // The boundary guard: a recipient, a routing tag and something to
        // say (every send path — CLI flag, console form — funnels here;
        // the form refuses earlier, the boundary refuses always).
        crate::envelope::validate_spine(to_agent, topic, payload)?;
        let env = crate::envelope::Envelope {
            id: uuid::Uuid::new_v4().to_string(),
            to_agent: to_agent.to_string(),
            topic: topic.to_string(),
            payload: payload.to_string(),
            from: from.to_string(),
            state: "queued".into(),
            task_id: None,
            reply: None,
            created_at: now_ms(),
            delivered_at: None,
            delivery_note: None,
        };
        {
            let conn = self.db();
            conn.execute(
                "INSERT INTO envelopes (id, to_agent, topic, payload, from_agent, state, task_id, reply, created_at, delivered_at)
                 VALUES (?1,?2,?3,?4,?5,'queued',NULL,NULL,?6,NULL)",
                rusqlite::params![
                    env.id,
                    env.to_agent,
                    env.topic,
                    env.payload,
                    env.from,
                    env.created_at as i64
                ],
            )
            .context("queue envelope")?;
            self.record_locked(
                &conn,
                "message",
                &env.id,
                &format!("queued for {} — topic '{}'", env.to_agent, env.topic),
            )?;
            self.prune_envelopes_locked(&conn);
        }
        self.note_write("envelope queue", &Ok(env.clone()));
        Ok(env)
    }

    /// Cap the ENDED workflows on the board (the newest
    /// [`WORKFLOW_HISTORY_CAP`] kept). Active states are never pruned.
    /// The evidence of pruned runs survives in the events journal —
    /// `drover log <id>` reads it (audit: the table grew unbounded and
    /// publish copied every row every tick). The journal itself is capped
    /// now (`prune_events_locked`) — the evidence window, not forever.
    fn prune_ended_workflows_locked(&self, conn: &Connection) {
        if let Err(e) = conn.execute(
            "DELETE FROM workflows WHERE state LIKE 'ended:%' AND id NOT IN \
             (SELECT id FROM workflows WHERE state LIKE 'ended:%' \
              ORDER BY created_at DESC LIMIT ?1)",
            rusqlite::params![WORKFLOW_HISTORY_CAP as i64],
        ) {
            tracing::warn!("workflow prune: {e}");
        }
    }

    /// Cap the envelopes table: terminal envelopes (replied/failed) beyond
    /// the newest [`ENVELOPE_CAP`] are deleted. QUEUED/DELIVERED rows are
    /// live state — never pruned, however old (audit: the table grew
    /// unbounded and publish copied every row on every tick).
    fn prune_envelopes_locked(&self, conn: &Connection) {
        if let Err(e) = conn.execute(
            "DELETE FROM envelopes WHERE state IN ('replied','failed') AND id NOT IN \
             (SELECT id FROM envelopes WHERE state IN ('replied','failed') \
              ORDER BY created_at DESC LIMIT ?1)",
            rusqlite::params![ENVELOPE_CAP as i64],
        ) {
            tracing::warn!("envelope prune: {e}");
        }
    }

    /// Cap the events table (the `drover log <id>` evidence journal): the
    /// newest [`EVENT_CAP`] rows are kept; rows whose reference belongs to
    /// a LIVE workflow (not `ended:*`) or a live envelope
    /// (queued/delivered) are NEVER pruned, however old — the evidence of
    /// a running thing cannot vanish under it; ended things' evidence
    /// decays oldest-first (audit: the table grew unbounded — publish
    /// never reads it, only the CLI does).
    fn prune_events_locked(&self, conn: &Connection) {
        if let Err(e) = conn.execute(
            "DELETE FROM events WHERE rowid NOT IN \
             (SELECT rowid FROM events ORDER BY at DESC, rowid DESC LIMIT ?1) \
             AND reference NOT IN (SELECT id FROM workflows WHERE state NOT LIKE 'ended:%') \
             AND reference NOT IN (SELECT id FROM envelopes WHERE state IN ('queued','delivered'))",
            rusqlite::params![EVENT_CAP as i64],
        ) {
            tracing::warn!("events prune: {e}");
        }
    }

    /// All envelopes, newest first.
    pub fn envelopes(&self) -> Result<Vec<crate::envelope::Envelope>> {
        let r = (|| -> Result<Vec<crate::envelope::Envelope>> {
            let conn = self.db();
            let mut stmt = conn.prepare(&format!(
                "SELECT {ENV_COLS} FROM envelopes ORDER BY created_at DESC, rowid DESC"
            ))?;
            let rows = stmt.query_map([], row_to_env)?;
            let mut out = Vec::new();
            for e in rows {
                out.push(e?);
            }
            drop(stmt);
            drop(conn);
            // The why of a queued letter rides its NEWEST journal event (the
            // delivery words the engine writes). Fill after the row read — the
            // events query re-takes the connection mutex (never nest it).
            self.fill_delivery_notes(&mut out);
            Ok(out)
        })();
        self.note_read("envelopes", &r);
        r
    }

    /// The why slot of the WAITING halves (the 742 read-model contract,
    /// extended by 968/970): a QUEUED letter carries its newest DELIVERY
    /// word (the judge is [`delivery_word`]); a DELIVERED letter carries
    /// its newest ANSWER word (the 968 silence — a dead host holding the
    /// answer must not render as a fresh one; the judge is
    /// [`answer_word`]), ANSI-stripped (the board-notes invariant),
    /// verbatim otherwise. LANDED states speak through their own channels
    /// (task_id / reply / the ✗ mark) and keep None — a delivered row
    /// whose newest word is a stale queued-side retry stays None too
    /// (the 742 pin). The judge is the row's CURRENT state: the read
    /// model cannot outrun the store (the 963 rule).
    fn fill_delivery_notes(&self, envs: &mut [crate::envelope::Envelope]) {
        let waiting: Vec<String> = envs
            .iter()
            .filter(|e| e.is_queued() || e.is_delivered())
            .map(|e| e.id.clone())
            .collect();
        for id in waiting {
            let Ok(events) = self.events(&id) else {
                continue;
            };
            let Some(newest) = events.last() else {
                continue;
            };
            let Some(env) = envs.iter_mut().find(|e| e.id == id) else {
                continue;
            };
            let word = if env.is_queued() {
                crate::envelope::delivery_word(&newest.detail)
            } else if env.is_delivered() {
                crate::envelope::answer_word(&newest.detail)
            } else {
                false
            };
            if word {
                env.delivery_note = Some(crate::workflow::strip_ansi(&newest.detail));
            }
        }
    }

    /// Envelopes still waiting to be delivered.
    pub fn queued_envelopes(&self) -> Result<Vec<crate::envelope::Envelope>> {
        Ok(self
            .envelopes()?
            .into_iter()
            .filter(super::envelope::Envelope::is_queued)
            .collect())
    }

    /// Is THIS envelope still `queued` right now? The delivery loop's
    /// judge: a bounded dispatch attempt stands in the wire up to
    /// PROBE_TIMEOUT, and the operator may withdraw the letter meanwhile
    /// — a stamp onto a withdrawn envelope would resurrect a delivered
    /// mark under a ✗ verdict (or end its trail with "retrying", a
    /// promise nothing keeps). An unknown id is simply not queued.
    pub fn envelope_is_queued(&self, id: &str) -> Result<bool> {
        Ok(self
            .envelopes()?
            .into_iter()
            .find(|e| e.id == id)
            .is_some_and(|e| e.is_queued()))
    }

    /// The delivered-side judge (the queued-side twin): does this letter
    /// still wait for its answer? The reply collector speaks its silence
    /// ONLY while the row is live — a probe standing in the wire while the
    /// operator withdraws (the 963 press, the 898 window) must not hang
    /// words after a verdict that already stands.
    pub fn envelope_is_delivered(&self, id: &str) -> Result<bool> {
        Ok(self
            .envelopes()?
            .into_iter()
            .find(|e| e.id == id)
            .is_some_and(|e| e.is_delivered()))
    }

    /// Envelopes delivered, answer not collected yet.
    pub fn delivered_envelopes(&self) -> Result<Vec<crate::envelope::Envelope>> {
        Ok(self
            .envelopes()?
            .into_iter()
            .filter(super::envelope::Envelope::is_delivered)
            .collect())
    }

    /// Mark delivered (the host accepted the dispatch; `task_id` is its task).
    /// The verdict border (§5 spine, the failed-side twin): only a QUEUED
    /// letter takes the stamp. The dispatch attempt can stand in the wire
    /// up to PROBE_TIMEOUT while the operator withdraws (the wave-898
    /// race) — a stamp onto a ✗ row would resurrect the delivery under a
    /// verdict that already stands. `Ok(false)` = the verdict stood,
    /// nothing stamped — the caller speaks the honest race line (it knows
    /// the task and the host for it; the method does not).
    pub fn set_envelope_delivered(&self, id: &str, task_id: &str) -> Result<bool> {
        let conn = self.db();
        let n = conn
            .execute(
                "UPDATE envelopes SET state = 'delivered', task_id = ?2, delivered_at = ?3
                 WHERE id = ?1 AND state = 'queued'",
                rusqlite::params![id, task_id, now_ms() as i64],
            )
            .context("mark envelope delivered")?;
        if n == 0 {
            return Ok(false);
        }
        // The journal speaks the task's id8 handle (the 811 currency —
        // every human surface names rows the short way; a full uuid in a
        // journal line was the envelope-delivery survivor, found live).
        self.record_locked(
            &conn,
            "message",
            id,
            &format!("delivered → task {}", crate::engine::short_id(task_id)),
        )?;
        Ok(true)
    }

    /// Record the destination AI's answer (the task finished). The verdict
    /// border (§5 spine, the failed-side twin): only a DELIVERED letter
    /// takes its answer. The probe round trip (up to PROBE_TIMEOUT) can
    /// outlive the operator's withdraw (the wave-964 race, the dispatch-
    /// side 898 twin) — a reply onto a ✗ row would erase the WHY and flip
    /// the verdict to ✓. The 884 rule: the operator's hand stops at the
    /// first verdict; the engine's newest-wins runs between engine paths,
    /// never over the operator's. The ANSWER still happened where a task
    /// existed: on a failed row the journal speaks the EVENT (no
    /// transition claimed — the 963 rule's other half), so the evidence
    /// stays readable in F3 / `drover log`. A queued row never dispatched
    /// a task (a "reply" there is caller noise, nothing to speak); a
    /// replied one already carries its answer.
    pub fn set_envelope_replied(&self, id: &str, reply: &str) -> Result<()> {
        // The reply is task output — ANSI escapes ride it (colored error
        // text). Strip AT THE BORDER so every consumer (render, yank,
        // evidence) sees the same clean text — the board-note rule
        // (engine's note paths map strip_ansi at their border too).
        let reply = crate::workflow::strip_ansi(reply);
        let conn = self.db();
        let n = conn
            .execute(
                "UPDATE envelopes SET state = 'replied', reply = ?2
                 WHERE id = ?1 AND state = 'delivered'",
                rusqlite::params![id, reply],
            )
            .context("record envelope reply")?;
        if n == 0 {
            let cur: Option<String> = conn
                .query_row("SELECT state FROM envelopes WHERE id = ?1", [id], |r| {
                    r.get(0)
                })
                .optional()?;
            if cur.as_deref() == Some("failed") {
                let _ = self.record_locked(
                    &conn,
                    "message",
                    id,
                    &format!(
                        "the task answered after its verdict — reply: {}",
                        crate::workflow::truncate(reply.trim(), 200)
                    ),
                );
            }
            anyhow::bail!("the letter is not live — only delivered can take a reply");
        }
        self.record_locked(
            &conn,
            "message",
            id,
            &format!("reply: {}", crate::workflow::truncate(reply.trim(), 200)),
        )?;
        Ok(())
    }

    /// Mark failed (the task failed, or the reply could not be collected).
    pub fn set_envelope_failed(&self, id: &str, why: &str) -> Result<()> {
        // Same border as the replied path: the failure's output text is
        // task output too and rides the reply column.
        let why = crate::workflow::strip_ansi(why);
        let r = (|| -> Result<()> {
            let conn = self.db();
            // The withdraw border (§5 spine, the 884 rule's envelope twin):
            // only a LIVE letter (queued / delivered) can be failed. A REPLIED
            // letter already has its verdict — the answer rode home — and a
            // press that read a 5-s-stale board snapshot must not rewrite it
            // (the 963 root: the inbox `x` used to overwrite delivered→failed
            // and skip the TaskCancel — the task kept running while the row
            // claimed "withdrawn — the delivery stops"). The journal speaks
            // only a write that HAPPENED: 0 rows matched = the refusal below,
            // no "failed:" line about a row we did not touch.
            let n = conn
                .execute(
                    "UPDATE envelopes SET state = 'failed', reply = COALESCE(?2, reply)
                     WHERE id = ?1 AND state IN ('queued', 'delivered')",
                    rusqlite::params![id, why],
                )
                .context("fail envelope")?;
            if n == 0 {
                anyhow::bail!("the letter is not live — only queued or delivered can be withdrawn");
            }
            self.record_locked(&conn, "message", id, &format!("failed: {why}"))?;
            Ok(())
        })();
        self.note_write("envelope fail", &r);
        r
    }

    fn query_many<P: rusqlite::Params>(&self, sql: &str, params: P) -> Result<Vec<Workflow>> {
        let r = (|| -> Result<Vec<Workflow>> {
            let conn = self.db();
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt.query_map(params, row_to_wf)?;
            let mut out = Vec::new();
            for w in rows {
                out.push(w?);
            }
            Ok(out)
        })();
        // The read mouth (the 1309 law): every workflow listing records
        // its outcome — the board/journal/inbox swallow this Err into an
        // empty view, and the word is the only place the why survives.
        self.note_read("workflows", &r);
        r
    }
}

/// The row-layer law (the 1359 machine law one layer down): a column reads
/// by its parser or the row refuses — a corrupt value never silently
/// downgrades intent. The refusal rides `rusqlite`'s invalid-column
/// grammar (the 1275 rot shape): the read mouth (1309) names the column,
/// the CLI prints the chain, and no mouth fabricates a default.
fn parse_column<T: serde::de::DeserializeOwned>(
    idx: usize,
    name: &str,
    raw: &str,
) -> rusqlite::Result<T> {
    serde_json::from_str(raw).map_err(|_| {
        rusqlite::Error::InvalidColumnType(idx, name.to_string(), rusqlite::types::Type::Text)
    })
}

fn row_to_wf(row: &rusqlite::Row) -> rusqlite::Result<Workflow> {
    let join_str: String = row.get(3)?;
    let verify_json: Option<String> = row.get(6)?;
    Ok(Workflow {
        id: row.get(0)?,
        name: row.get(1)?,
        sources: parse_column(2, "sources", &row.get::<_, String>(2)?)?,
        join: Join::parse(&join_str).ok_or_else(|| {
            rusqlite::Error::InvalidColumnType(3, "join_mode".into(), rusqlite::types::Type::Text)
        })?,
        dst_agent: row.get(4)?,
        prompt: row.get(5)?,
        // NULL = armed without the step — the honest `None`. A PRESENT but
        // unreadable value refuses: silently dropping the arbiter produced
        // `done` rows the host never verified.
        verify: match verify_json {
            None => None,
            Some(raw) => Some(parse_column(6, "verify", &raw)?),
        },
        max_iterations: (row.get::<_, i64>(7)?).max(1) as u32,
        require_gate: row.get::<_, i64>(8)? != 0,
        state: row.get(9)?,
        iterations: (row.get::<_, i64>(10)?).max(0) as u32,
        fired_task: row.get(11)?,
        note: row.get(12)?,
        created_at: row.get::<_, i64>(13)?.max(0) as u64,
        state_changed_at: row.get::<_, i64>(14)?.max(0) as u64,
        wake_at: row.get::<_, Option<i64>>(15)?.map(|t| t.max(0) as u64),
        fired_task_status: row.get(16)?,
    })
}

fn row_to_env(row: &rusqlite::Row) -> rusqlite::Result<Envelope> {
    Ok(Envelope {
        id: row.get(0)?,
        to_agent: row.get(1)?,
        topic: row.get(2)?,
        payload: row.get(3)?,
        from: row.get(4)?,
        state: row.get(5)?,
        task_id: row.get(6)?,
        reply: row.get(7)?,
        created_at: row.get::<_, i64>(8)?.max(0) as u64,
        delivered_at: row.get::<_, Option<i64>>(9)?.map(|t| t.max(0) as u64),
        // The why is joined below (fill_delivery_notes) — the row has no
        // such column, the journal is its source.
        delivery_note: None,
    })
}

/// Does `table` carry `column`? (PRAGMA `table_info` — no error-string
/// matching for migrations.)
fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
    let mut stmt = match conn.prepare(&format!("PRAGMA table_info({table})")) {
        Ok(s) => s,
        Err(_) => return false,
    };
    let rows = stmt.query_map([], |r| r.get::<_, String>(1));
    match rows {
        Ok(rows) => rows
            .filter_map(std::result::Result::ok)
            .any(|name| name == column),
        Err(_) => false,
    }
}

fn init_schema(conn: &Connection) -> Result<()> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS workflows (
            id             TEXT PRIMARY KEY,
            name           TEXT NOT NULL,
            sources        TEXT NOT NULL,
            join_mode      TEXT NOT NULL,
            dst_agent      TEXT NOT NULL,
            prompt         TEXT NOT NULL,
            verify         TEXT,
            max_iterations INTEGER NOT NULL,
            require_gate   INTEGER NOT NULL,
            state          TEXT NOT NULL,
            iterations     INTEGER NOT NULL,
            fired_task     TEXT,
            note           TEXT,
            created_at     INTEGER NOT NULL,
            fired_task_status TEXT
        )",
        [],
    )
    .context("create workflows schema")?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_workflows_state ON workflows(state, created_at)",
        [],
    )
    .context("create workflows index")?;

    // Cached dialogs per host: the console paints the LAST scan instantly at
    // startup (and while the host is slow/offline) instead of an empty card,
    // and the cache survives restarts. One row per provider session.
    conn.execute(
        "CREATE TABLE IF NOT EXISTS host_sessions (
            agent      TEXT NOT NULL,
            provider   TEXT NOT NULL,
            session_id TEXT NOT NULL,
            title      TEXT NOT NULL,
            updated    INTEGER NOT NULL,
            cwd        TEXT,
            resumable  INTEGER NOT NULL,
            PRIMARY KEY (agent, provider, session_id)
        )",
        [],
    )
    .context("create host_sessions schema")?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_host_sessions_agent ON host_sessions(agent, updated DESC)",
        [],
    )
    .context("create host_sessions index")?;

    // === v0.2 migrations ================================================
    // wake_at + state_changed_at: deadline/timestamp columns added after
    // v0.1 — the CREATE above only makes them for FRESH stores. ALTER the
    // rest, guarded by a PRAGMA check (never by error-string matching).
    if !has_column(conn, "workflows", "wake_at") {
        conn.execute("ALTER TABLE workflows ADD COLUMN wake_at INTEGER", [])
            .context("migrate workflows.wake_at")?;
    }
    if !has_column(conn, "workflows", "state_changed_at") {
        conn.execute(
            "ALTER TABLE workflows ADD COLUMN state_changed_at INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .context("migrate workflows.state_changed_at")?;
    }
    if !has_column(conn, "workflows", "fired_task_status") {
        conn.execute(
            "ALTER TABLE workflows ADD COLUMN fired_task_status TEXT",
            [],
        )
        .context("migrate workflows.fired_task_status")?;
    }

    conn.execute(
        "CREATE TABLE IF NOT EXISTS envelopes (
            id           TEXT PRIMARY KEY,
            to_agent     TEXT NOT NULL,
            topic        TEXT NOT NULL,
            payload      TEXT NOT NULL,
            from_agent   TEXT NOT NULL,
            state        TEXT NOT NULL,
            task_id      TEXT,
            reply        TEXT,
            created_at   INTEGER NOT NULL,
            delivered_at INTEGER
        )",
        [],
    )
    .context("create envelopes schema")?;

    conn.execute(
        "CREATE TABLE IF NOT EXISTS events (
            at        INTEGER NOT NULL,
            kind      TEXT NOT NULL,
            reference TEXT NOT NULL,
            detail    TEXT NOT NULL
        )",
        [],
    )
    .context("create events schema")?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_events_reference ON events(reference, at)",
        [],
    )
    .context("create events index")?;

    // Resume-task tracking (BACKLOG #29): one row per `SessionResume` the
    // console or the app queued — the engine polls it to the end so the
    // F3 journal speaks the end of the work (the toast was the whole story).
    conn.execute(
        "CREATE TABLE IF NOT EXISTS resume_tasks (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            agent       TEXT NOT NULL,
            dialog      TEXT NOT NULL,
            task_id     TEXT NOT NULL,
            announced   INTEGER NOT NULL DEFAULT 0,
            status      TEXT NOT NULL DEFAULT 'live',
            created_at  INTEGER NOT NULL,
            ended_at    INTEGER,
            status_word TEXT,
            status_word_at INTEGER
        )",
        [],
    )
    .context("create resume_tasks schema")?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_resume_tasks_live ON resume_tasks(status, id)",
        [],
    )
    .context("create resume_tasks index")?;

    // v0.3 migration (BACKLOG #29, wave 769): the host's own word for a
    // LIVE resume-task (queued / running) rides the row on change — the
    // wave-735 lesson for fired tasks, resumed dialogs live the same
    // serialization (one slow dialog queues the next invisibly). ALTER for
    // the stores the 767 binary made (the CREATE above already carries the
    // column for fresh ones).
    if !has_column(conn, "resume_tasks", "status_word") {
        conn.execute("ALTER TABLE resume_tasks ADD COLUMN status_word TEXT", [])
            .context("migrate resume_tasks.status_word")?;
    }

    // v0.3 (wave 1022): the stall ceiling's clock — when the poll LAST saw
    // the status word move. ALTER for the binaries before it; the rows
    // they left live backfill from created_at (the only age an old row
    // honestly has), so a pre-1022 row stalls on its queue age, not at 0.
    if !has_column(conn, "resume_tasks", "status_word_at") {
        conn.execute(
            "ALTER TABLE resume_tasks ADD COLUMN status_word_at INTEGER",
            [],
        )
        .context("migrate resume_tasks.status_word_at")?;
        conn.execute(
            "UPDATE resume_tasks SET status_word_at = created_at WHERE status_word_at IS NULL",
            [],
        )
        .context("backfill resume_tasks.status_word_at")?;
    }

    // Every task a workflow EVER fired (wave 826): `redispatch` overwrites
    // `workflows.fired_task`, so a superseded task's id survived nowhere —
    // yet the journal SPEAKS it twice (`fired · iter 1/2 → <id8> on local`
    // in F3, `fired iteration 1 → task <id8>` in `drover log`), and its
    // handle answered "no events recorded". The live probe of the first
    // verify-loop arc caught it. One row per dispatch, bounded by the
    // iteration budget; the evidence stays reachable for the row's life.
    conn.execute(
        "CREATE TABLE IF NOT EXISTS fired_tasks (
            workflow_id TEXT NOT NULL,
            task_id     TEXT NOT NULL,
            iteration   INTEGER NOT NULL,
            at          INTEGER NOT NULL
        )",
        [],
    )
    .context("create fired_tasks schema")?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_fired_tasks_task ON fired_tasks(task_id)",
        [],
    )
    .context("create fired_tasks index")?;
    // The one-shot backfill: stores written before this table keep their
    // CURRENT fired task working through the new door (superseded ids from
    // before the migration are gone from the disk — nothing to restore).
    let backfilled: i64 = conn
        .query_row("SELECT COUNT(*) FROM fired_tasks", [], |r| r.get(0))
        .context("count fired_tasks")?;
    if backfilled == 0 {
        conn.execute(
            "INSERT INTO fired_tasks (workflow_id, task_id, iteration, at) \
             SELECT id, fired_task, iterations, state_changed_at FROM workflows \
             WHERE fired_task IS NOT NULL",
            [],
        )
        .context("backfill fired_tasks")?;
    }

    // Spawn ledger (BACKLOG #72, our half): what THIS store's consoles
    // spawned, one row per boot. The reaper reads it on the next boot and
    // cleans up after consoles that died WITHOUT their teardown (SIGKILL,
    // abort) — the windows Drop cannot cover. A companion whose recording
    // console still lives is never touched (another console may share the
    // db); a pid whose /proc identity drifted is never touched either.
    conn.execute(
        "CREATE TABLE IF NOT EXISTS spawn_ledger (
            kind                TEXT NOT NULL,
            boot_id             TEXT NOT NULL,
            pid                 INTEGER NOT NULL,
            exe                 TEXT NOT NULL,
            proc_start_ticks    INTEGER NOT NULL,
            console_pid         INTEGER NOT NULL,
            console_start_ticks INTEGER NOT NULL,
            created_at          INTEGER NOT NULL,
            PRIMARY KEY (kind, boot_id)
        )",
        [],
    )
    .context("create spawn_ledger schema")?;

    // The reaper's second hand (BACKLOG #72 → the 1349 promise): WHEN the
    // last orphan companion was reaped. A fired workflow whose task
    // predates this moment ran under the reaped companion — its executor
    // tree died with the group kill, the task can never finish, and the
    // peer's registry may still call the corpse `running` (#74). The
    // engine reads this row and ends such rows honestly instead of
    // begging a corpse for the 6h ceiling.
    conn.execute(
        "CREATE TABLE IF NOT EXISTS boot_reaps (
            kind TEXT PRIMARY KEY,
            pid  INTEGER NOT NULL,
            at   INTEGER NOT NULL
        )",
        [],
    )
    .context("create boot_reaps schema")?;
    Ok(())
}

/// Positional mapper for the resume-task SELECT — one place, one order.
fn row_to_resume(r: &rusqlite::Row<'_>) -> rusqlite::Result<ResumeTask> {
    Ok(ResumeTask {
        id: r.get(0)?,
        agent: r.get(1)?,
        dialog: r.get(2)?,
        task_id: r.get(3)?,
        announced: r.get::<_, i64>(4)? != 0,
        status: r.get(5)?,
        created_at: r.get::<_, i64>(6)?.max(0) as u64,
        ended_at: r.get::<_, Option<i64>>(7)?.map(|v| v.max(0) as u64),
        status_word: r.get(8)?,
        status_word_at: r
            .get::<_, Option<i64>>(9)?
            .map(|v| v.max(0) as u64)
            .unwrap_or(0),
    })
}

/// Serialize a [`SourceRef`] list — exposed for the CLI's `--src a:t` parsing.
pub fn parse_sources(specs: &[String]) -> Result<Vec<SourceRef>> {
    let mut out = Vec::new();
    for spec in specs {
        let (agent, task) = spec
            .split_once(':')
            .with_context(|| format!("--src expects <agent>:<task>, got '{spec}'"))?;
        out.push(SourceRef {
            agent: agent.trim().to_string(),
            task: task.trim().to_string(),
        });
    }
    Ok(out)
}

/// One row of the spawn ledger: a process the console spawned, with the
/// /proc identity that makes a later kill SAFE (pid reuse changes
/// start_ticks; the exe link must match too), and the identity of the
/// console that owns it (a LIVE console's child is never reaped).
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnLedger {
    pub kind: String,
    pub boot_id: String,
    pub pid: u32,
    pub exe: String,
    pub proc_start_ticks: u64,
    pub console_pid: u32,
    pub console_start_ticks: u64,
    pub created_at: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::VerifyStep;

    fn tmp_store(_tag: &str) -> Store {
        // Test stores live in memory: SQLite's ":memory:" filename rides the
        // same Store::load path (schema, busy timeout, pragmas — the load
        // error-fallback has run in-memory forever), pays no disk and leaves
        // no /tmp litter. The tests whose SUBJECT is the file (re-open
        // persistence, cross-process contention) build their own dirs below.
        // Found live (wave 1220): file-backed test stores made the bulk
        // prune seeds pay an fsync per row — the core suite ran 131 s and
        // two gates per wave ate ~5 minutes of the 14-minute budget.
        Store::load(":memory:".into())
    }

    #[test]
    fn a_store_that_cannot_open_carries_its_word_and_a_file_store_none() {
        // The live find (wave 1306): an unusable path fell back to memory
        // with only a log warn — the CLI `arm` answered "armed workflow …"
        // rc 0 and the next process's `list` had never heard of it. The
        // word must travel WITH the store: the verbs refuse on it, F4
        // speaks it. Red on the old form by construction: there was no
        // word to carry.
        let broken = Store::load(PathBuf::from("/nonexistent-drover-test-dir/x.db"));
        let reason = broken
            .memory_reason()
            .expect("the refused path carries its word");
        assert!(
            reason.contains("in-memory"),
            "names the consequence: {reason}"
        );
        assert!(
            reason.contains("nothing persists"),
            "names what is lost: {reason}"
        );
        assert!(
            reason.contains("unable to open"),
            "carries the open failure's own cause: {reason}"
        );

        // A file store that opened is not memory — no word, verbs work.
        let dir = std::env::temp_dir().join(format!("drover-store-word-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let healthy = Store::load(dir.join("healthy.db"));
        assert!(
            healthy.memory_reason().is_none(),
            "a file store that opened is not memory"
        );

        // Explicit memory-by-address rides the same law: the store IS
        // memory, so the verbs' refusal contract applies to it too.
        let explicit = tmp_store("word");
        assert!(
            explicit.memory_reason().is_some(),
            "a :memory: store is memory no matter how it got there"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The read mouth (wave 1309): a listing read that FAILS carries its
    /// why, and the word stays until THAT mouth reads cleanly again —
    /// another mouth's success says nothing about the broken one (the
    /// inbox answering while the board is empty must not erase the
    /// board's why). Red on the old form by construction: there was no
    /// word at all — every consumer swallowed the Err into an empty view
    /// and the board lied "no workflows" about a store that HAS rows.
    #[test]
    fn a_failing_listing_read_carries_its_word_until_that_mouth_recovers() {
        let dir = std::env::temp_dir().join(format!("drover-read-word-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("read-word.db"));
        // A healthy store with rows: no read word (the clean geometry).
        store.insert(&wf("healthy-1309")).unwrap();
        assert!(
            store.read_reason().is_none(),
            "a healthy store says nothing about its reads"
        );
        // Poison: a Text created_at (the 1275 live shape) breaks EVERY
        // workflow listing — one foreign row poisons the whole scan.
        store
            .db()
            .execute(
                "INSERT INTO workflows (id, name, sources, join_mode, dst_agent, prompt, \
                 max_iterations, require_gate, state, iterations, created_at) \
                 VALUES ('poison-1309', 'p1309', '[]', 'all', 'local', 'p', 1, 0, 'armed', \
                 0, 'not-a-number')",
                [],
            )
            .unwrap();
        assert!(store.list().is_err(), "the poisoned row breaks the listing");
        let word = store
            .read_reason()
            .expect("the failing read carries its word");
        assert!(
            word.contains("workflows"),
            "names the mouth that failed: {word}"
        );
        assert!(
            word.contains("Invalid column type") || word.contains("not-a-number"),
            "carries the read failure's own cause: {word}"
        );
        // THE edge: a DIFFERENT mouth succeeding does not clear the word —
        // the envelopes table is fine, the workflows listing is not.
        store.envelopes().unwrap();
        assert!(
            store.read_reason().is_some(),
            "another mouth's success says nothing about the broken one"
        );
        // Recovery is the failing mouth's own: the poison is gone, the
        // same listing reads cleanly — the word clears (the world healed).
        store
            .db()
            .execute("DELETE FROM workflows WHERE id = 'poison-1309'", [])
            .unwrap();
        store.list().unwrap();
        assert!(
            store.read_reason().is_none(),
            "the failing mouth's own recovery clears its word"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The row-layer law (1359's machine law one layer down, the listing
    /// shape of the 1309 poison): a PRESENT-but-unreadable column refuses
    /// the row — the fabricated default would lie at the loudest places.
    /// Red on the old form by construction: the old `unwrap_or_default`
    /// returned Ok with the default, and the lie went to the gate/board.
    #[test]
    fn a_corrupt_sources_column_refuses_the_listing_and_names_the_column() {
        let s = tmp_store("srccorrupt-store");
        s.insert(&wf("src-rot")).unwrap();
        s.db()
            .execute(
                "UPDATE workflows SET sources = '[{\"agent\":' WHERE id = 'src-rot'",
                [],
            )
            .unwrap();
        let err = s.list().expect_err("corrupt sources refuse the listing");
        assert!(
            format!("{err:#}").contains("name: sources"),
            "the refusal names the column: {err:#}"
        );
        // Every mouth through the same row-builder refuses alike — the
        // operator hears one word, not a split truth.
        assert!(s.get("src-rot").is_err(), "get refuses like the listing");
        let word = s.read_reason().expect("the read mouth carries the word");
        assert!(
            word.contains("workflows") && word.contains("name: sources"),
            "the word names the mouth and the column: {word}"
        );
        // Recovery is the surgery's own: legal bytes back, the word clears.
        s.db()
            .execute(
                "UPDATE workflows SET sources = '[]' WHERE id = 'src-rot'",
                [],
            )
            .unwrap();
        s.list().unwrap();
        assert!(
            s.read_reason().is_none(),
            "the healed listing clears its word"
        );
    }

    /// The arbiter's lie, pinned: corrupt verify used to read as None —
    /// the workflow would end `done` past the verify loop, the trail
    /// claiming a verification the host never delivered. Now the row
    /// refuses; NULL stays the honest `None` (armed without the step).
    #[test]
    fn a_corrupt_verify_column_refuses_but_a_null_verify_is_the_honest_none() {
        let s = tmp_store("verifycorrupt-store");
        s.insert(&wf("vf-rot")).unwrap();
        s.db()
            .execute(
                "UPDATE workflows SET verify = '{\"command\"' WHERE id = 'vf-rot'",
                [],
            )
            .unwrap();
        let err = s.list().expect_err("corrupt verify refuses the listing");
        assert!(
            format!("{err:#}").contains("name: verify"),
            "the refusal names the arbiter's column: {err:#}"
        );
        // NULL is not corruption — armed without the step reads as None.
        s.db()
            .execute("UPDATE workflows SET verify = NULL WHERE id = 'vf-rot'", [])
            .unwrap();
        let wf = s.get("vf-rot").unwrap().expect("the row reads");
        assert!(
            wf.verify.is_none(),
            "NULL verify is the legal never-had, not a refusal"
        );
        // The word clears by the failing mouth's own recovery (the 1309
        // law): another mouth reading clean says nothing about the list.
        s.list().unwrap();
        assert!(s.read_reason().is_none(), "no word about a legal NULL");
    }

    /// Corrupt join used to read as All — a silent semantics swap (an
    /// `any` join suddenly demanding every source, or a mangled word
    /// meaning All). Now the row refuses and names the column.
    #[test]
    fn a_corrupt_join_word_refuses_the_listing_and_names_the_column() {
        let s = tmp_store("joincorrupt-store");
        s.insert(&wf("jn-rot")).unwrap();
        s.db()
            .execute(
                "UPDATE workflows SET join_mode = 'bogus' WHERE id = 'jn-rot'",
                [],
            )
            .unwrap();
        let err = s.list().expect_err("corrupt join refuses the listing");
        assert!(
            format!("{err:#}").contains("name: join_mode"),
            "the refusal names the join column: {err:#}"
        );
        // Recovery onto the other legal word: the machine reads it exactly.
        s.db()
            .execute(
                "UPDATE workflows SET join_mode = 'any' WHERE id = 'jn-rot'",
                [],
            )
            .unwrap();
        assert_eq!(
            s.get("jn-rot").unwrap().expect("reads").join,
            crate::workflow::Join::Any,
            "the legal words read exactly"
        );
    }

    /// The roundtrip guard: every byte the product's writers produce parses
    /// back EXACTLY — the strict row never refuses its own house's bytes.
    #[test]
    fn every_byte_the_product_writes_parses_back_exactly() {
        let s = tmp_store("roundtrip-store");
        // The full shape: sources, join, verify — the wf() helper's shape.
        s.insert(&wf("rt-full")).unwrap();
        let read = s.get("rt-full").unwrap().expect("reads");
        assert_eq!(read.sources.len(), 1, "sources roundtrip");
        assert_eq!(read.sources[0].agent, "web-1");
        assert_eq!(read.join, crate::workflow::Join::All, "join roundtrip");
        assert_eq!(
            read.verify.as_ref().expect("verify survives").command,
            "cargo test",
            "verify roundtrip"
        );
        // The empty-sources shape (a vacuous gate — legal bytes, not rot).
        let mut bare = wf("rt-bare");
        bare.sources = Vec::new();
        bare.verify = None;
        bare.name = "bare".into();
        s.insert(&bare).unwrap();
        let read = s.get("rt-bare").unwrap().expect("reads");
        assert!(read.sources.is_empty(), "empty sources are legal bytes");
        assert!(read.verify.is_none(), "no verify is legal bytes");
    }

    /// The boot-reap read's own mouth (the 1309 law's fourth face): the
    /// corpse-flip (1349/1351) is blind while the read fails — the word
    /// names the mouth AND carries its own consequence (the generic read
    /// consequence "rows cannot be listed" would lie: no rows vanish, the
    /// LETTERS wait). Red on the old form by construction: the old mouth
    /// was silent — no slot, no word, F4 said nothing about the blind flip.
    #[test]
    fn a_failing_boot_reap_read_carries_its_word_until_that_mouth_recovers() {
        // A FILE store: the in-memory fallback carries its own memory word
        // (the 1306 mouth) — this pin needs the clean geometry.
        let dir = std::env::temp_dir().join(format!("drover-reap-word-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Store::load(dir.join("reap-word.db"));
        // Healthy: the corpse-flip has its knowledge, no word anywhere.
        assert!(s.last_boot_reap().unwrap().is_none());
        assert!(s.store_word().is_none(), "a healthy store says nothing");
        // Poison: a Text `at` (the 1275 rot shape) breaks the read.
        s.db()
            .execute(
                "INSERT INTO boot_reaps (kind, pid, at) VALUES ('last', 4242, 'not-a-number')",
                [],
            )
            .unwrap();
        assert!(
            s.last_boot_reap().is_err(),
            "the poisoned read refuses honestly"
        );
        let word = s.store_word().expect("the failing mouth carries its word");
        assert!(
            word.contains("boot reap"),
            "names the mouth that failed: {word}"
        );
        assert!(
            word.contains("corpse-flip is blind"),
            "the consequence is the letters' own: {word}"
        );
        assert!(
            !word.contains("rows cannot be listed"),
            "the generic read consequence would lie here: {word}"
        );
        // THE 1309 edge: another mouth reading clean says nothing about
        // the broken one — the workflows listing does not clear this word.
        s.insert(&wf("healthy-reap")).unwrap();
        s.list().unwrap();
        assert!(
            s.store_word().is_some(),
            "another mouth's success says nothing about the broken one"
        );
        // Recovery is the failing mouth's own: the poison is gone, the
        // same read answers cleanly — the word clears (the world healed).
        s.db().execute("DELETE FROM boot_reaps", []).unwrap();
        s.last_boot_reap().unwrap();
        assert!(
            s.store_word().is_none(),
            "the failing mouth's own recovery clears its word"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The F4 row's source (the 1309 accessor): the memory word first
    /// (1306), the read word second — with the consequence that tells the
    /// operator what the empty board means. In practice they never
    /// coexist (a memory store's reads cannot fail differently), so ONE
    /// row speaks whichever exists.
    #[test]
    fn the_store_word_names_memory_first_then_reads() {
        // Memory first: the in-memory word rides verbatim.
        let mem = tmp_store("store-word");
        let word = mem.store_word().expect("a memory store has a word");
        assert!(word.contains("in-memory"), "the memory word rides: {word}");
        // A poisoned file store: the read word + the consequence.
        let dir = std::env::temp_dir().join(format!("drover-store-word-2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("store-word.db"));
        store
            .db()
            .execute(
                "INSERT INTO workflows (id, name, sources, join_mode, dst_agent, prompt, \
                 max_iterations, require_gate, state, iterations, created_at) \
                 VALUES ('poison-1309', 'p1309', '[]', 'all', 'local', 'p', 1, 0, 'armed', \
                 0, 'not-a-number')",
                [],
            )
            .unwrap();
        assert!(store.list().is_err());
        let word = store.store_word().expect("a failing read has a word");
        assert!(
            word.contains("rows cannot be listed"),
            "the consequence rides for the operator: {word}"
        );
        assert!(
            word.contains("Invalid column type"),
            "the why rides: {word}"
        );
        // Healthy: no word, the row stays silent (the clean geometry).
        let dir2 = std::env::temp_dir().join(format!("drover-store-word-3-{}", std::process::id()));
        std::fs::create_dir_all(&dir2).unwrap();
        let healthy = Store::load(dir2.join("healthy.db"));
        assert!(
            healthy.store_word().is_none(),
            "a healthy store says nothing"
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    /// The write mouth (wave 1310, the read mouth's twin): a failing
    /// STATE write carries its why, another mouth's success does not
    /// erase it, and the failing mouth's own recovery clears it. Red on
    /// the old form by construction: there was no word — the tick's
    /// re-derivation would retry the write silently while the board
    /// showed a row the engine had already left.
    #[test]
    fn a_failing_write_carries_its_word_until_that_mouth_recovers() {
        let dir = std::env::temp_dir().join(format!("drover-write-word-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("write-word.db"));
        assert!(
            store.write_reason().is_none(),
            "a healthy store says nothing about its writes"
        );
        // Poison the WRITE mouth with precision: a trigger denies every
        // UPDATE on workflows while reads (SELECT) stay honest — the same
        // shape the live E2E drives (reversible, no permission games).
        store
            .db()
            .execute(
                "CREATE TRIGGER deny_wf_update_1310 BEFORE UPDATE ON workflows BEGIN \
                 SELECT RAISE(ABORT, 'poison-1310: writes denied'); END",
                [],
            )
            .unwrap();
        // The trigger fires per-row: the write must MATCH a row to be denied.
        store.insert(&wf("target-1310")).unwrap();
        let r = store.set_note("target-1310", "note");
        assert!(r.is_err(), "the denied write fails");
        let word = store
            .write_reason()
            .expect("the failing write carries its word");
        assert!(word.contains("set note"), "names the mouth: {word}");
        assert!(word.contains("poison-1310"), "carries the cause: {word}");
        // THE edge: a passing READ says nothing about the broken write
        // mouth — the word stays.
        store.list().unwrap();
        assert!(
            store.write_reason().is_some(),
            "a read's success does not clear the write word"
        );
        // Recovery is the failing mouth's own: the trigger is gone, the
        // same write lands — the word clears.
        store
            .db()
            .execute("DROP TRIGGER deny_wf_update_1310", [])
            .unwrap();
        store.set_note("target-1310", "note").unwrap();
        assert!(
            store.write_reason().is_none(),
            "the failing mouth's own recovery clears its word"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_poisoned_lock_does_not_kill_the_next_operation() {
        // 0.13: a panic UNDER the lock poisons the mutex. Every call used
        // to `.unwrap()` it — one panic anywhere cascaded into every later
        // operation until the console died with it. The guard comes back
        // from the poison (SQLite is transactional — a half-finished write
        // rolled back), so the next operation RUNS: it succeeds when the
        // connection is alive and fails with its own honest error when it
        // is not. Either way the console keeps talking.
        let s = tmp_store("poison");
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    let _held = s.db.lock().unwrap();
                    panic!("poison on purpose");
                });
            });
        }));
        assert!(
            poisoned.is_err(),
            "the panic must happen while holding the lock"
        );
        // ^ the mutex is poisoned now. The SAME operations the console
        // makes every tick go through and see consistent data.
        let mut w = wf("poison-survivor");
        w.state = "armed".into();
        assert!(s.insert(&w).unwrap(), "insert works on a poisoned mutex");
        let back = s.get("poison-survivor").unwrap().expect("inserted row");
        assert_eq!(back.state, "armed");
        assert_eq!(s.list().unwrap().len(), 1, "nothing lost");
    }

    #[test]
    fn the_busy_timeout_guards_the_schema_boot_too() {
        // Wave 831: the CLI and the console share one db file, and a fresh
        // store's CREATE TABLE IF NOT EXISTS is a WRITE — with the busy
        // timeout installed only AFTER init_schema, a boot colliding with
        // the console's writes failed outright and left a table-less store
        // behind (the wave-830 CLI-arm transient's class). The timeout now
        // guards the schema boot: a concurrent writer is waited out, not
        // raced.
        let dir = std::env::temp_dir().join(format!(
            "drover-bootrace-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("w.db");
        // A foreign connection holds the write lock for a moment — the
        // console's boot-time scan/publish write, seen from the CLI.
        let holder = Connection::open(&path).unwrap();
        let (locked_tx, locked_rx) = std::sync::mpsc::channel();
        let releaser = std::thread::spawn(move || {
            holder
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS probe(x); \
                     BEGIN IMMEDIATE; \
                     INSERT INTO probe VALUES (1);",
                )
                .unwrap();
            locked_tx.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(300));
            holder.execute_batch("COMMIT").unwrap();
        });
        locked_rx.recv().unwrap(); // the write lock is held NOW
        let store = Store::load(path);
        // The schema boot waited its turn: the tables exist, the store works.
        assert!(
            store.list().is_ok(),
            "the schema boot survived a concurrent writer"
        );
        releaser.join().unwrap();
    }

    #[test]
    fn a_restart_reopens_the_same_workflows() {
        // The README's persistence paragraph: "restart drover and running
        // workflows continue, parked ones stay parked" — TWO Store
        // instances on one path: the second IS the restart.
        let dir = std::env::temp_dir().join(format!(
            "drover-reopen-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("w.db");
        {
            let s = Store::load(path.clone());
            let mut running = wf("running-1");
            running.state = "fired:waiting for the host".into();
            running.fired_task = Some("t-9".into());
            s.insert(&running).unwrap();
            let mut parked = wf("parked-1");
            parked.name = "parked".into();
            parked.require_gate = true;
            s.insert(&parked).unwrap();
            s.set_needs_human("parked-1", "join met: approve to dispatch")
                .unwrap();
        } // the "process" exits
        {
            // The restart: a FRESH Store on the same path.
            let s = Store::load(path.clone());
            let running = s.get("running-1").unwrap().expect("running survives");
            assert_eq!(running.state, "fired:waiting for the host");
            let parked = s.get("parked-1").unwrap().expect("parked survives");
            assert!(
                parked.state.starts_with("needs_human"),
                "parked stays parked"
            );
            assert_eq!(s.list().unwrap().len(), 2, "nothing lost");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn insert_refuses_an_empty_spine() {
        // The boundary guard (wave 143→144): every arm path funnels here.
        // A nameless/dst-less/prompt-less workflow is a zombie the operator
        // can only cancel — it never reaches the store.
        let store = tmp_store("spine");
        let mut w = wf("spine-ok");
        assert!(store.insert(&w).is_ok(), "a full contract inserts");
        // Round-robin: blank one spine field at a time — each refusal
        // names the field, nothing reaches the table.
        w.name = "   ".into();
        assert!(store
            .insert(&w)
            .unwrap_err()
            .to_string()
            .contains("name is empty"));
        w.name = "test".into();
        w.dst_agent = "   ".into();
        assert!(store
            .insert(&w)
            .unwrap_err()
            .to_string()
            .contains("dst is empty"));
        w.dst_agent = "web-2".into();
        w.prompt = "   ".into();
        assert!(store
            .insert(&w)
            .unwrap_err()
            .to_string()
            .contains("prompt is empty"));
        // The restored contract inserts again (nothing stuck).
        let w2 = wf("spine-ok-2");
        assert!(store.insert(&w2).is_ok());
    }

    #[test]
    fn insert_refuses_a_control_byte_name_or_dst_and_a_control_prompt_rides() {
        // One CLEAN line, not just one line (1290): since the needs-you
        // tags (1287) a name rides to every console's board in the room —
        // an ESC in a rendered span is bytes to the peer's terminal, the
        // §5 ANSI class at a new border. The PROMPT stays free: content,
        // rendered stripped everywhere.
        let store = tmp_store("spine-controls");
        let mut w = wf("spine-controls");
        w.name = "\u{1b}[31mred".into();
        let err = store.insert(&w).unwrap_err().to_string();
        assert!(err.contains("name must be one clean line"), "{err}");
        w.name = "tab\tname".into();
        let err = store.insert(&w).unwrap_err().to_string();
        assert!(err.contains("one clean line"), "{err}");
        w.name = "ok".into();
        w.dst_agent = "lo\u{9b}cal".into();
        let err = store.insert(&w).unwrap_err().to_string();
        assert!(err.contains("dst must be one clean line"), "{err}");
        // The single-byte C1 CSI form and DEL are the same class.
        w.dst_agent = "local".into();
        w.name = "del\u{7f}x".into();
        let err = store.insert(&w).unwrap_err().to_string();
        assert!(err.contains("one clean line"), "{err}");
        w.name = "ok".into();
        w.prompt = "run \u{1b}[31mcolored\u{1b}[0m checks".into();
        assert!(
            store.insert(&w).is_ok(),
            "the prompt is content — its render paths strip, the border does not gate it"
        );
    }

    #[test]
    fn insert_refuses_a_multiline_name_or_dst_and_a_multiline_prompt_rides() {
        // The 715–720 display class at the border: name/dst ride single-line
        // surfaces (board row span, list column, toasts) — a pasted
        // multi-line name is a spine defect. The PROMPT is operator text,
        // multi-line legal (the contract's detail carries it as rows, 721).
        let store = tmp_store("spine-lines");
        let mut w = wf("spine-lines");
        w.name = "two\nlines".into();
        let err = store.insert(&w).unwrap_err().to_string();
        assert!(err.contains("name must be one line"), "{err}");
        w.name = "ok".into();
        w.dst_agent = "local\nvm".into();
        let err = store.insert(&w).unwrap_err().to_string();
        assert!(err.contains("dst must be one line"), "{err}");
        w.dst_agent = "local".into();
        w.prompt = "first\nsecond".into();
        assert!(
            store.insert(&w).is_ok(),
            "a multi-line prompt is a contract, not a defect"
        );
    }

    #[test]
    fn queue_refuses_a_multiline_topic_and_a_multiline_letter_rides() {
        // The 723 sibling: the topic rides the dispatched prompt's header
        // and the inbox rows (single-line surfaces) — a pasted multi-line
        // topic would break the header's line and let the rest masquerade
        // as the body. The PAYLOAD stays the letter: multi-line legal.
        let store = tmp_store("mail-lines");
        let err = store
            .queue_envelope("local", "review\nurgent", "hi", "me")
            .unwrap_err()
            .to_string();
        assert!(err.contains("topic must be one line"), "{err}");
        assert!(
            store.envelopes().unwrap().is_empty(),
            "nothing reached the store"
        );
        assert!(
            store
                .queue_envelope("local", "review\r\nurgent", "hi", "me")
                .is_err(),
            "\\r too"
        );
        store
            .queue_envelope("local", "", "first\nsecond", "me")
            .unwrap();
        assert_eq!(
            store.envelopes().unwrap().len(),
            1,
            "an empty topic + a multi-line letter ride (the routing tag is optional)"
        );
    }

    fn wf(id: &str) -> Workflow {
        Workflow {
            id: id.into(),
            name: "test".into(),
            sources: vec![SourceRef {
                agent: "web-1".into(),
                task: "t1".into(),
            }],
            join: Join::All,
            dst_agent: "web-2".into(),
            prompt: "go".into(),
            verify: Some(VerifyStep {
                agent: "web-2".into(),
                command: "cargo test".into(),
            }),
            max_iterations: 2,
            require_gate: true,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: crate::now_ms(),
            state_changed_at: crate::now_ms(),
            wake_at: None,
            fired_task_status: None,
        }
    }

    /// Two letters queued back-to-back share a millisecond on a fast
    /// machine; "newest first" must still put the LATER one first — the tie
    /// falls to the row's own insertion order. (The release-profile flake of
    /// 2026-12-31: the console's inbox opened the OLDER letter under the
    /// cursor and `x` withdrew it — "withdrawn" where the test read "already
    /// answered".) With distinct stamps the order is the same; this pins
    /// the tie.
    #[test]
    fn envelopes_tied_on_the_stamp_put_the_later_letter_first() {
        let store = tmp_store("env-tie");
        let first = store.queue_envelope("local", "one", "p", "me").unwrap();
        let second = store.queue_envelope("local", "two", "p", "me").unwrap();
        let rows = store.envelopes().unwrap();
        let ids: Vec<&str> = rows.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(ids[0], second.id, "the later letter is the newest");
        assert_eq!(ids[1], first.id);
    }

    #[test]
    fn the_status_word_only_rides_fired_rows_and_dies_with_the_next_dispatch() {
        // The guard is the point: a word belongs to a LIVE flight. A parked
        // or armed row refuses it, a re-dispatch (a new flight) clears the
        // last flight's word — never show stale dispatch facts.
        let s = tmp_store("firedword-store");
        s.insert(&wf("w1")).unwrap();

        s.set_fired_task_status("w1", "queued").unwrap();
        assert_eq!(
            s.get("w1").unwrap().unwrap().fired_task_status,
            None,
            "an armed row is not a flight — the word is refused"
        );

        s.set_fired("w1", "t-1", 1).unwrap();
        s.set_fired_task_status("w1", "running").unwrap();
        assert_eq!(
            s.get("w1").unwrap().unwrap().fired_task_status.as_deref(),
            Some("running"),
            "a fired row carries the host's word"
        );

        s.redispatch("w1", "t-2", 2).unwrap();
        assert_eq!(
            s.get("w1").unwrap().unwrap().fired_task_status,
            None,
            "a new flight starts unprobed — the old word dies with the old task"
        );
    }

    /// The upgrade path: a db created by the PRE-migration schema (no
    /// `wake_at` / `state_changed_at` — the v0.1 shape) must load, accept new
    /// workflows, and carry the migrated columns. This is exactly what the
    /// owner's production store hits on every upgrade.
    /// Audit: the envelopes table grew unbounded. The prune caps TERMINAL
    /// envelopes at `ENVELOPE_CAP` (the newest kept) and never touches
    /// queued/delivered rows — live state survives however old.
    /// Audit #2: the workflows table grew unbounded (every arm forever).
    /// The prune caps ENDED rows at `WORKFLOW_HISTORY_CAP` (the newest kept)
    /// and never touches active states. The evidence of pruned runs
    /// survives in the events journal.
    #[test]
    fn workflow_prune_caps_ended_and_spares_active() {
        let s = tmp_store("wfprune");
        // 110 ended workflows…
        for i in 0..110 {
            let mut w = wf(&format!("old-{i}"));
            w.state = "ended:done".into();
            w.created_at = i as u64;
            assert!(s.insert(&w).unwrap());
        }
        // …plus 2 actives (a gate park and a fired loop).
        let mut g = wf("gated-1");
        g.state = "needs_human:gate".into();
        g.created_at = 500;
        assert!(s.insert(&g).unwrap());
        let mut f = wf("fired-1");
        f.state = "fired".into();
        f.created_at = 501;
        assert!(s.insert(&f).unwrap());
        // One more arm triggers the prune.
        let trigger = wf("trigger");
        assert!(s.insert(&trigger).unwrap());
        let all = s.list().unwrap();
        let ended = all.iter().filter(|w| w.state.starts_with("ended:")).count();
        let active = all
            .iter()
            .filter(|w| !w.state.starts_with("ended:"))
            .count();
        assert_eq!(ended, super::WORKFLOW_HISTORY_CAP, "ended capped at 100");
        assert_eq!(active, 3, "actives never pruned (gated + fired + trigger)");
        // The kept ended rows are the NEWEST (old-0..old-9 dropped).
        assert!(s.get("old-109").unwrap().is_some(), "newest kept");
        assert!(s.get("old-0").unwrap().is_none(), "the oldest dropped");
        // The evidence of a pruned run survives in the events journal.
        let events = s.events("old-0").unwrap();
        assert!(
            events.iter().any(|e| e.kind == "armed"),
            "drover log <id> still works after the prune"
        );
    }

    /// The operator's broom (`c`, compozy's archived-cleanup parity): one
    /// call deletes EVERY ended row (the prune's own predicate) and
    /// reports the STORE's count; active rows are never touched, and the
    /// evidence stays in the events journal (`drover log <id>` still
    /// answers after a sweep). The second sweep is an honest zero.
    #[test]
    fn the_broom_sweeps_every_ended_row_and_spares_the_live_ones() {
        let s = tmp_store("broom");
        for (i, state) in ["ended:done", "ended:cancelled", "ended:failed"]
            .iter()
            .enumerate()
        {
            let mut w = wf(&format!("ended-{i}"));
            w.state = (*state).into();
            w.created_at = i as u64;
            assert!(s.insert(&w).unwrap());
        }
        let mut g = wf("gated-1");
        g.state = "needs_human:gate".into();
        assert!(s.insert(&g).unwrap());
        let mut f = wf("fired-1");
        f.state = "fired".into();
        assert!(s.insert(&f).unwrap());
        assert_eq!(s.clear_ended().unwrap(), 3, "the count is the store's own");
        let left = s.list().unwrap();
        assert_eq!(left.len(), 2, "only the live rows survive");
        assert!(left.iter().all(|w| !w.state.starts_with("ended:")));
        assert!(s.get("ended-0").unwrap().is_none(), "the board is swept");
        assert!(s.get("gated-1").unwrap().is_some(), "the park survives");
        // The events survive in the journal (reachable by the FULL id via
        // the store; the name and the handle die with the row — the ask's
        // words say exactly that).
        assert!(
            s.events("ended-1")
                .unwrap()
                .iter()
                .any(|e| e.kind == "armed"),
            "the events outlive the row"
        );
        assert_eq!(
            s.clear_ended().unwrap(),
            0,
            "the second sweep is an honest zero"
        );
    }

    /// A fired row tells the truth about THIS flight: `set_fired` (and
    /// `redispatch`) erase the note — a stale `tick error: …` must not
    /// ride a healthy fired row (audit: the note was never cleared).
    #[test]
    fn firing_clears_a_stale_tick_error_note() {
        let s = tmp_store("fire-note");
        let mut w = wf("note-wf");
        w.state = "armed".into();
        assert!(s.insert(&w).unwrap());
        s.set_note("note-wf", "tick error: ghost: No matching agents found")
            .unwrap();
        assert!(s.get("note-wf").unwrap().unwrap().note.is_some());
        assert!(s.set_fired("note-wf", "task-1", 1).unwrap());
        assert!(
            s.get("note-wf").unwrap().unwrap().note.is_none(),
            "the fire erased the stale error"
        );
        // The verify-loop transition has the same contract.
        s.set_note("note-wf", "tick error: relay dropped").unwrap();
        assert!(s.redispatch("note-wf", "task-2", 2).unwrap());
        assert!(
            s.get("note-wf").unwrap().unwrap().note.is_none(),
            "the redispatch erased the stale error too"
        );
    }

    /// Retry events dedupe: identical consecutive retries record ONCE (a
    /// queued envelope knocking on a dead dst every tick would otherwise
    /// flood the events table — the prune spares live references, so the
    /// flood would be unbounded); a changed reason is news and records.
    #[test]
    fn retry_events_dedupe_identical_consecutive() {
        let s = tmp_store("retry-dedupe");
        let env = s.queue_envelope("local", "proof", "body", "me").unwrap();
        assert_eq!(s.events(&env.id).unwrap().len(), 1, "queued recorded");
        for _ in 0..3 {
            s.record_new_only("message", &env.id, "delivery retry: no match")
                .unwrap();
        }
        assert_eq!(
            s.events(&env.id).unwrap().len(),
            2,
            "three identical knocks = ONE retry row"
        );
        // A changed reason is news.
        s.record_new_only("message", &env.id, "delivery retry: host offline")
            .unwrap();
        assert_eq!(
            s.events(&env.id).unwrap().len(),
            3,
            "the new reason records"
        );
        // And back to the old reason — a change again.
        s.record_new_only("message", &env.id, "delivery retry: no match")
            .unwrap();
        assert_eq!(s.events(&env.id).unwrap().len(), 4);
        // A different envelope is unaffected.
        let env2 = s.queue_envelope("local", "t2", "b2", "me").unwrap();
        assert_eq!(s.events(&env2.id).unwrap().len(), 1);
    }

    /// The delivery loop's judge (wave 898): a bounded dispatch attempt
    /// stands in the wire up to PROBE_TIMEOUT, and the operator may
    /// withdraw the letter meanwhile — the outcome stamps must judge the
    /// envelope's CURRENT state, so the predicate has to flip the moment
    /// the withdraw lands.
    #[test]
    fn envelope_is_queued_judges_the_current_state() {
        let s = tmp_store("envqueued");
        let env = s.queue_envelope("local", "race", "body", "me").unwrap();
        assert!(
            s.envelope_is_queued(&env.id).unwrap(),
            "a fresh letter is queued"
        );
        s.set_envelope_failed(&env.id, "withdrawn by operator")
            .unwrap();
        assert!(
            !s.envelope_is_queued(&env.id).unwrap(),
            "the withdraw flips the judge"
        );
        assert!(
            !s.envelope_is_queued("no-such-envelope").unwrap(),
            "an unknown id is simply not queued"
        );
    }

    /// The delivered-side judge (the wave-968 twin): the reply collector's
    /// silence speaks only while the letter waits for its answer.
    #[test]
    fn envelope_is_delivered_judges_the_current_state() {
        let s = tmp_store("envdelivered");
        let env = s.queue_envelope("local", "race", "body", "me").unwrap();
        let task = "3a2f11cc-0000-4000-8000-000000000009";
        assert!(
            !s.envelope_is_delivered(&env.id).unwrap(),
            "a fresh letter is not yet delivered"
        );
        s.set_envelope_delivered(&env.id, task).unwrap();
        assert!(
            s.envelope_is_delivered(&env.id).unwrap(),
            "the stamp flips the judge on"
        );
        s.set_envelope_failed(&env.id, "withdrawn by operator")
            .unwrap();
        assert!(
            !s.envelope_is_delivered(&env.id).unwrap(),
            "the withdraw flips the judge"
        );
        assert!(
            !s.envelope_is_delivered("no-such-envelope").unwrap(),
            "an unknown id is simply not delivered"
        );
    }

    /// The withdraw border (§5 spine, the 963 wave): only a LIVE letter
    /// (queued / delivered) can be failed. A REPLIED letter keeps its
    /// verdict — the answer rode home — and a second withdraw of a spent
    /// row is refused, with NO "failed:" journal line about a write that
    /// did not happen.
    #[test]
    fn the_withdraw_border_refuses_a_terminal_letter() {
        let s = tmp_store("envborder963");
        let env = s.queue_envelope("local", "border", "body", "me").unwrap();
        s.set_envelope_failed(&env.id, "withdrawn by operator")
            .unwrap();
        // The spent row: a second withdraw refuses (the verdict stands).
        assert!(
            s.set_envelope_failed(&env.id, "withdrawn by operator")
                .is_err(),
            "a failed letter is not live — the rewrite refuses"
        );
        // An answered letter: the border protects the ✓ (the old code
        // overwrote replied→failed from a stale board snapshot and the
        // journal lied about a write it did make — both are gone).
        let answered = s.queue_envelope("local", "border2", "body", "me").unwrap();
        s.set_envelope_delivered(&answered.id, "task-b2").unwrap();
        s.set_envelope_replied(&answered.id, "the answer").unwrap();
        assert!(
            s.set_envelope_failed(&answered.id, "withdrawn by operator")
                .is_err(),
            "a replied letter is not live — the ✓ survives"
        );
        let row = s
            .envelopes()
            .unwrap()
            .into_iter()
            .find(|e| e.id == answered.id)
            .unwrap();
        assert_eq!(row.state, "replied");
        assert_eq!(row.reply.as_deref(), Some("the answer"));
        // An unknown id refuses too (0 rows matched = no journal lie).
        assert!(
            s.set_envelope_failed("no-such-envelope", "x").is_err(),
            "a missing row refuses at the border"
        );
        // The refusals wrote NO journal lines: the spent row's trail has
        // exactly one `failed:` line (the first, real withdraw).
        let failed_lines = s
            .events(&env.id)
            .unwrap()
            .iter()
            .filter(|l| l.detail.starts_with("failed:"))
            .count();
        assert_eq!(failed_lines, 1, "one verdict, one journal line");
    }

    /// The reply/delivered borders (§5 spine, the 964 wave — the failed-
    /// side twin): only a DELIVERED letter takes its answer and only a
    /// QUEUED one takes the stamp. The probe round trip can outlive the
    /// operator's withdraw (the dispatch-side 898 twin) — a late Done must
    /// not flip the ✗ to ✓; the answer's FACT speaks in the journal as an
    /// event (no transition claimed — the 963 rule's other half).
    #[test]
    fn the_reply_border_refuses_a_letter_that_already_stands() {
        let s = tmp_store("envborder964");
        let env = s
            .queue_envelope("local", "border964", "body", "me")
            .unwrap();
        s.set_envelope_delivered(&env.id, "task-964").unwrap();
        s.set_envelope_failed(&env.id, "withdrawn by operator")
            .unwrap();
        // The answer arrives after the verdict: refused — the ✗ and its
        // WHY survive, the fact line carries the reply text as evidence.
        assert!(
            s.set_envelope_replied(&env.id, "the late answer").is_err(),
            "a withdrawn letter does not take a reply"
        );
        let row = s
            .envelopes()
            .unwrap()
            .into_iter()
            .find(|e| e.id == env.id)
            .unwrap();
        assert_eq!(row.state, "failed", "the withdraw verdict stands");
        assert_eq!(
            row.reply.as_deref(),
            Some("withdrawn by operator"),
            "the WHY survives the late answer"
        );
        let details: Vec<String> = s
            .events(&env.id)
            .unwrap()
            .into_iter()
            .map(|ev| ev.detail)
            .collect();
        assert!(
            details
                .iter()
                .any(|d| d.contains("the task answered after its verdict")
                    && d.contains("the late answer")),
            "the answer's fact speaks as an event, got {details:?}"
        );
        assert!(
            !details.iter().any(|d| d.starts_with("reply:")),
            "no transition line about a row we did not touch, got {details:?}"
        );

        // A QUEUED letter never dispatched a task: a "reply" there is
        // caller noise — refused with NO fact line (there is no fact).
        let queued = s
            .queue_envelope("local", "border964q", "body", "me")
            .unwrap();
        assert!(
            s.set_envelope_replied(&queued.id, "premature").is_err(),
            "a queued letter has no task to answer"
        );
        let qrow = s
            .envelopes()
            .unwrap()
            .into_iter()
            .find(|e| e.id == queued.id)
            .unwrap();
        assert_eq!(qrow.state, "queued", "the queued row is untouched");
        assert!(
            !s.events(&queued.id)
                .unwrap()
                .iter()
                .any(|ev| ev.detail.contains("the task answered")),
            "no fact line where no task existed"
        );

        // The delivered stamp rides its own border: a FAILED letter takes
        // no stamp, and a DELIVERED one no second — the delivery never
        // resurrects or rewrites under a verdict that stands.
        assert!(
            !s.set_envelope_delivered(&env.id, "task-964b").unwrap(),
            "a failed letter takes no delivered stamp"
        );
        let again = s
            .envelopes()
            .unwrap()
            .into_iter()
            .find(|e| e.id == env.id)
            .unwrap();
        assert_eq!(again.state, "failed");
        assert_eq!(
            again.task_id.as_deref(),
            Some("task-964"),
            "the original delivery's task id survives"
        );
        // The live arc stays open: queued → delivered → replied writes as
        // always; the second stamp on a delivered letter is refused.
        let live = s
            .queue_envelope("local", "border964l", "body", "me")
            .unwrap();
        assert!(
            s.set_envelope_delivered(&live.id, "task-l").unwrap(),
            "the happy arc stamps a queued letter"
        );
        assert!(
            !s.set_envelope_delivered(&live.id, "task-l2").unwrap(),
            "a delivered letter takes no second stamp"
        );
        assert!(s.set_envelope_replied(&live.id, "done").is_ok());
        let lrow = s
            .envelopes()
            .unwrap()
            .into_iter()
            .find(|e| e.id == live.id)
            .unwrap();
        assert_eq!(lrow.state, "replied");
        assert_eq!(lrow.reply.as_deref(), Some("done"));
    }

    /// The why of a stuck letter rides the read model (wave 742 live find:
    /// a letter queued on a host that refuses autonomous dispatch showed
    /// only "waiting for delivery" — the refusal lived in `drover log`).
    /// The NEWEST delivery word becomes `delivery_note`, ANSI-stripped;
    /// the plain queue line is not a why; delivery clears it.
    #[test]
    fn queued_envelopes_carry_their_newest_delivery_word() {
        let s = tmp_store("envnote");
        let env = s.queue_envelope("local", "proof", "body", "me").unwrap();
        // Freshly queued: the newest event is the plain queue line — no
        // why yet, no note.
        let got = s.envelopes().unwrap();
        assert!(got[0].delivery_note.is_none(), "no why before a knock");
        // The host knocks back: the newest delivery word IS the note,
        // verbatim (ANSI stripped).
        s.record_new_only(
            "message",
            &env.id,
            "delivery retry: \x1b[91m057b6cd4: autonomous mode is not enabled on this host",
        )
        .unwrap();
        let got = s.envelopes().unwrap();
        assert_eq!(
            got[0].delivery_note.as_deref(),
            Some("delivery retry: 057b6cd4: autonomous mode is not enabled on this host"),
            "the why rides the envelope, ANSI gone"
        );
        // A changed reason is the news — the note follows the newest word.
        s.record_new_only(
            "message",
            &env.id,
            "delivery timed out — the host is slow; retrying",
        )
        .unwrap();
        let got = s.envelopes().unwrap();
        assert_eq!(
            got[0].delivery_note.as_deref(),
            Some("delivery timed out — the host is slow; retrying"),
        );
        // Delivered: the why is spent (task_id/reply speak now).
        s.set_envelope_delivered(&env.id, "t-9").unwrap();
        let got = s.envelopes().unwrap();
        assert!(
            got[0].delivery_note.is_none(),
            "a delivered letter keeps no stale why"
        );
    }

    /// The delivered carrier's why (the wave-968/970 surface): a delivered
    /// letter whose host holds the answer carries the silence word the same
    /// way a stuck queued letter carries its delivery word — and the fresh
    /// / landed / stale worlds keep None (the 742 contract intact).
    #[test]
    fn a_delivered_letter_carries_its_answer_word() {
        let s = tmp_store("envanswer");
        let env = s.queue_envelope("local", "wait", "body", "me").unwrap();
        s.set_envelope_delivered(&env.id, "t-9").unwrap();
        // Fresh delivered: the newest word is the delivery mark — no why.
        let got = s.envelopes().unwrap();
        assert!(
            got[0].delivery_note.is_none(),
            "a fresh delivered row is clean"
        );
        // The host goes quiet: the newest answer word IS the note,
        // ANSI-stripped, verbatim otherwise.
        s.record_new_only(
            "message",
            &env.id,
            "the answer did not come from local: \x1b[91mprobe timed out\x1b[0m — still waiting",
        )
        .unwrap();
        let got = s.envelopes().unwrap();
        assert_eq!(
            got[0].delivery_note.as_deref(),
            Some("the answer did not come from local: probe timed out — still waiting"),
            "the silence rides the delivered row, ANSI gone"
        );
        // The answer lands: the reply speaks, the note is spent.
        s.set_envelope_replied(&env.id, "looked again").unwrap();
        let got = s.envelopes().unwrap();
        assert!(
            got[0].delivery_note.is_none(),
            "a replied letter speaks through its reply"
        );
        // A stale queued-side retry as the newest word of a delivered row
        // is NOT a why (the 742 pin's delivered leg, kept honest).
        let env2 = s.queue_envelope("local", "stale", "body", "me").unwrap();
        s.record_new_only("message", &env2.id, "delivery retry: host refuses")
            .unwrap();
        s.set_envelope_delivered(&env2.id, "t-10").unwrap();
        let got = s.envelopes().unwrap();
        let stale = got.iter().find(|e| e.id == env2.id).unwrap();
        assert!(
            stale.delivery_note.is_none(),
            "a delivered row keeps no stale queued why"
        );
    }

    /// Audit: the events table grew unbounded — every transition inserts,
    /// nothing ever deleted, and the rows outlive even their pruned
    /// workflows. The prune caps the table at the newest [`EVENT_CAP`]
    /// rows; a LIVE reference (active workflow, queued/delivered envelope)
    /// is never pruned however old — even OUTSIDE the window — and once a
    /// thing ends, its evidence decays oldest-first. `drover log <id>`
    /// keeps working throughout.
    #[test]
    fn envelope_text_strips_ansi_at_the_border() {
        // The reply/failure columns carry task output, and task output
        // rides ANSI (colored error text). Both setters strip at the
        // border — the yank door copies what the render shows, not the
        // raw stream (the board-note rule; found live, wave 856).
        let s = tmp_store("envansi");
        let env = s
            .queue_envelope("local", "w856", "say the word", "me")
            .unwrap();
        // The border (964): an answer takes a DELIVERED letter — the seed
        // walks the real arc.
        s.set_envelope_delivered(&env.id, "task-ansi").unwrap();
        s.set_envelope_replied(
            &env.id,
            "\x1b[0m\n> build\x1b[91m\x1b[1mError: \x1b[0mquota",
        )
        .unwrap();
        let stored = s.envelopes().unwrap().remove(0);
        let reply = stored.reply.as_deref().unwrap();
        assert!(!reply.contains('\x1b'), "no ESC in stored reply: {reply:?}");
        assert!(reply.contains("Error: quota"), "words kept: {reply:?}");
        // The failed branch rides the same column with the same rule.
        let env2 = s
            .queue_envelope("local", "w856b", "say it again", "me")
            .unwrap();
        s.set_envelope_failed(&env2.id, "\x1b[1;31mboom\x1b[0m")
            .unwrap();
        let stored2 = s
            .envelopes()
            .unwrap()
            .into_iter()
            .find(|e| e.id == env2.id)
            .unwrap();
        let why = stored2.reply.as_deref().unwrap();
        assert!(!why.contains('\x1b'), "no ESC in stored why: {why:?}");
        assert_eq!(why, "boom");
    }

    #[test]
    fn events_prune_caps_rows_and_spares_live_references() {
        let s = tmp_store("evprune");
        // A live gated workflow — its evidence is OLD and must survive.
        let mut g = wf("live-wf");
        g.state = "needs_human:gate".into();
        assert!(s.insert(&g).unwrap());
        // Months of history, seeded directly: EVENT_CAP + 100 rows on an
        // ended run, then 3 OLD rows on the live one. The seed rides ONE
        // transaction — a commit per row pays an fsync each on a file-backed
        // store (the wave-1220 gate: 104 s for this test alone); bulk is
        // one commit, not thousands.
        {
            let mut conn = s.db();
            let tx = conn.transaction().unwrap();
            for i in 0..(super::EVENT_CAP as i64 + 100) {
                tx.execute(
                    "INSERT INTO events (at, kind, reference, detail)
                     VALUES (?1, 'note', 'old-run', 'history')",
                    [i],
                )
                .unwrap();
            }
            for i in 0..3 {
                tx.execute(
                    "INSERT INTO events (at, kind, reference, detail)
                     VALUES (?1, 'note', 'live-wf', 'gate evidence')",
                    [super::EVENT_CAP as i64 + 200 + i],
                )
                .unwrap();
            }
            tx.commit().unwrap();
        }
        // One real envelope transition fires the prune (record_locked is
        // the single choke point of every event insert).
        let env = s.queue_envelope("local", "proof", "body", "me").unwrap();
        let count = |sql: &str| -> usize {
            s.db.lock()
                .unwrap()
                .query_row(sql, [], |r| r.get::<_, i64>(0))
                .unwrap() as usize
        };
        // The window is full: the envelope's row + the live 3 + the newest
        // seeded history = EVENT_CAP.
        assert_eq!(
            count("SELECT count(*) FROM events"),
            super::EVENT_CAP,
            "the table is capped"
        );
        // The live workflow's OLD evidence survived (`drover log <id>`) —
        // 3 seeded rows + the `armed` row its insert recorded.
        assert_eq!(
            s.events("live-wf").unwrap().len(),
            4,
            "live evidence spared"
        );
        // The seeded ended-run history decayed oldest-first: the window
        // holds the envelope's row, the armed row, the live 3, then the
        // newest seeded history.
        assert_eq!(
            count("SELECT count(*) FROM events WHERE reference = 'old-run'"),
            super::EVENT_CAP - 5,
            "the oldest history decayed"
        );
        // The queued envelope's evidence reads back via the CLI path.
        assert!(
            s.events(&env.id)
                .unwrap()
                .iter()
                .any(|e| e.kind == "message"),
            "drover log <id> works for the live envelope"
        );
        // Now the envelope FAILS (terminal — no longer spared) and 2000
        // NEWER rows land: its evidence falls outside the window and dies.
        s.set_envelope_failed(&env.id, "boom").unwrap();
        {
            // The same wave-1220 rule as the first seed: bulk is ONE
            // transaction, not one fsync per row.
            let mut conn = s.db();
            let tx = conn.transaction().unwrap();
            for i in 0..super::EVENT_CAP {
                tx.execute(
                    "INSERT INTO events (at, kind, reference, detail)
                     VALUES (?1, 'note', 'fresh-run', 'history')",
                    [9_000_000_000_000i64 + i as i64],
                )
                .unwrap();
            }
            tx.commit().unwrap();
        }
        // A transition on a SECOND envelope fires the prune again.
        let env2 = s.queue_envelope("local", "proof2", "body2", "me").unwrap();
        assert!(
            s.events(&env.id).unwrap().is_empty(),
            "the failed envelope's evidence decayed once terminal"
        );
        assert_eq!(
            s.events("live-wf").unwrap().len(),
            4,
            "live evidence still spared"
        );
        // env2 is live but OUTSIDE the window — spared is spared.
        assert_eq!(
            s.events(&env2.id).unwrap().len(),
            1,
            "a live row outside the window survives"
        );
        assert_eq!(
            count("SELECT count(*) FROM events WHERE reference = 'old-run'"),
            0,
            "the ended history fully decayed"
        );
        // The cap plus the spared live rows outside it (env2's queued row,
        // the armed row, the live 3).
        assert_eq!(
            count("SELECT count(*) FROM events"),
            super::EVENT_CAP + 5,
            "cap + the spared live rows"
        );
    }

    /// Audit: the CLI and the console SHARE one db file. A writer colliding
    /// with the console's publish writes must WAIT (`busy_timeout`) instead
    /// of erroring "database is locked" — and WAL lets a read proceed while
    /// a write commits.
    #[test]
    fn contended_writer_waits_and_wal_allows_reads() {
        let dir = std::env::temp_dir().join(format!("drover-busy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("shared.db");
        let a = Store::load(path.clone());
        let b = Store::load(path);
        assert!(a.insert(&wf("first")).unwrap());
        // Hold A's write lock for ~1 s (well under the 5 s busy timeout).
        {
            let conn = a.db();
            conn.execute("BEGIN IMMEDIATE", []).unwrap();
            conn.execute(
                "INSERT INTO events (at, kind, reference, detail) VALUES (1,'hold','x','holding')",
                [],
            )
            .unwrap();
            let holder = std::thread::spawn(move || {
                // B writes FROM ANOTHER STORE while A holds the file lock…
                std::thread::sleep(std::time::Duration::from_secs(1));
            });
            // …and this main-thread store (a THIRD connection) READS during
            // the write — WAL allows it (the old rollback journal would
            // also allow reads, but a second WRITER would error instantly
            // without the busy timeout).
            assert!(b.list().is_ok(), "read during a write: WAL");
            holder.join().unwrap();
            conn.execute("COMMIT", []).unwrap();
        }
        // The colliding writer (B) succeeds — it waited, not errored.
        assert!(b.insert(&wf("second")).unwrap());
        assert!(b.get("second").unwrap().is_some());
    }

    #[test]
    fn envelope_prune_caps_terminal_and_spares_live() {
        let s = tmp_store("prune");
        // 220 terminal envelopes…
        for i in 0..220 {
            let e = s
                .queue_envelope("local", &format!("t{i}"), "p", "drover-kkk")
                .unwrap();
            if i % 2 == 0 {
                // The border (964): the answer takes a DELIVERED letter.
                s.set_envelope_delivered(&e.id, &format!("task-{i}"))
                    .unwrap();
                s.set_envelope_replied(&e.id, "done").unwrap();
            } else {
                s.set_envelope_failed(&e.id, "boom").unwrap();
            }
        }
        // …plus 2 live ones (delivered — the engine is collecting).
        let live1 = s
            .queue_envelope("local", "live1", "p", "drover-kkk")
            .unwrap();
        let _ = s
            .queue_envelope("local", "live2", "p", "drover-kkk")
            .unwrap();
        s.set_envelope_delivered(&live1.id, "task-1").unwrap();
        // One more send triggers the prune (its envelope is queued = live).
        let _ = s
            .queue_envelope("local", "trigger", "p", "drover-kkk")
            .unwrap();
        let all = s.envelopes().unwrap();
        let terminal = all
            .iter()
            .filter(|e| e.state == "replied" || e.state == "failed")
            .count();
        let live = all
            .iter()
            .filter(|e| e.state == "queued" || e.state == "delivered")
            .count();
        assert_eq!(terminal, super::ENVELOPE_CAP, "terminal capped at 200");
        assert_eq!(live, 3, "live envelopes never pruned (2 + the trigger)");
        assert_eq!(all.len(), super::ENVELOPE_CAP + 3);
        // The kept terminal ones are the NEWEST.
        let oldest_kept = all
            .iter()
            .filter(|e| e.state != "queued" && e.state != "delivered")
            .map(|e| e.created_at)
            .min()
            .unwrap();
        assert!(
            oldest_kept >= 100,
            "the oldest terminal was dropped, not the newest"
        );
    }

    #[test]
    fn old_schema_db_migrates_and_keeps_working() {
        let dir = std::env::temp_dir().join(format!("drover-oldschema-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.db");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute(
                "CREATE TABLE workflows (
                    id             TEXT PRIMARY KEY,
                    name           TEXT NOT NULL,
                    sources        TEXT NOT NULL,
                    join_mode      TEXT NOT NULL,
                    dst_agent      TEXT NOT NULL,
                    prompt         TEXT NOT NULL,
                    verify         TEXT,
                    max_iterations INTEGER NOT NULL,
                    require_gate   INTEGER NOT NULL,
                    state          TEXT NOT NULL,
                    iterations     INTEGER NOT NULL,
                    fired_task     TEXT,
                    note           TEXT,
                    created_at     INTEGER NOT NULL
                )",
                [],
            )
            .unwrap();
            // One workflow from the old world: armed, waiting.
            conn.execute(
                "INSERT INTO workflows (id, name, sources, join_mode, dst_agent, prompt, \
                 verify, max_iterations, require_gate, state, iterations, fired_task, note, \
                 created_at) VALUES ('old-1', 'legacy', '[]', 'all', 'local', 'p', NULL, 1, 0, \
                 'armed', 0, NULL, NULL, 1)",
                [],
            )
            .unwrap();
        }
        // The CURRENT store opens it: migrations run, history survives.
        let s = Store::load(path);
        assert!(
            has_column(&s.db(), "workflows", "wake_at"),
            "the migration added wake_at"
        );
        let legacy = s.get("old-1").unwrap().unwrap();
        assert_eq!(legacy.name, "legacy");
        assert_eq!(legacy.state, "armed");
        // A NEW workflow arms fine on the migrated table — with a wake
        // deadline, proving the migrated column round-trips.
        let mut fresh = wf("fresh-1");
        fresh.wake_at = Some(42);
        assert!(s.insert(&fresh).unwrap());
        // …and transitions — the migrated state_changed_at stamps them.
        assert!(s.set_fired("fresh-1", "ft-1", 1).unwrap());
        let got = s.get("fresh-1").unwrap().unwrap();
        assert_eq!(got.wake_at, Some(42), "the migrated column round-trips");
        assert!(
            got.state_changed_at >= 1,
            "the migrated timestamp column works"
        );
    }

    #[test]
    fn insert_list_roundtrip_preserves_everything() {
        let s = tmp_store("roundtrip");
        let original = wf("w1");
        assert!(s.insert(&original).unwrap());
        assert!(
            !s.insert(&wf("w1")).unwrap(),
            "second insert of same id must fail"
        );
        let got = s.get("w1").unwrap().unwrap();
        assert_eq!(got, original);
        assert_eq!(s.list_active().unwrap().len(), 1);
    }

    #[test]
    fn transitions_are_guarded_and_monotone() {
        let s = tmp_store("guarded");
        s.insert(&wf("w1")).unwrap();

        // fire from armed records task + iteration atomically
        assert!(s.set_fired("w1", "ft-1", 1).unwrap());
        let got = s.get("w1").unwrap().unwrap();
        assert_eq!(got.state, "fired");
        assert_eq!(got.fired_task.as_deref(), Some("ft-1"));
        assert_eq!(got.iterations, 1);

        // a stale set_needs_human (rank 2 < fired 4) must NOT resurrect
        assert!(!s.set_needs_human("w1", "late").unwrap());
        assert_eq!(s.get("w1").unwrap().unwrap().state, "fired");

        // transition with wrong `from` rejected
        assert!(!s.transition("w1", "armed", "verifying").unwrap());
        assert!(s.transition("w1", "fired", "verifying").unwrap());
    }

    #[test]
    fn a_corrupt_transition_target_cannot_overwrite_a_live_state() {
        // The wave-1359 find (red on the head-only rank by construction):
        // `ended:bogus` scored rank 6 — a known head over an unparseable
        // ending — so the guard ACCEPTED the write and the row became
        // unreadable to every reader (state_of None) forever. The whole
        // target string must parse, not just its head.
        let s = tmp_store("corrupt-target");
        s.insert(&wf("w1")).unwrap();
        assert!(s.set_fired("w1", "ft-1", 1).unwrap());
        assert!(!s.transition("w1", "fired", "ended:bogus").unwrap());
        assert_eq!(s.get("w1").unwrap().unwrap().state, "fired");
        // A real ending still lands (the newest-wins law untouched).
        assert!(s.transition("w1", "fired", "ended:failed").unwrap());
        assert_eq!(s.get("w1").unwrap().unwrap().state, "ended:failed");
    }

    #[test]
    fn gate_park_approve_cancel() {
        let s = tmp_store("gate");
        s.insert(&wf("w1")).unwrap();
        assert!(s.set_needs_human("w1", "join met (1/1)").unwrap());
        assert!(s.get("w1").unwrap().unwrap().is_needs_human());

        // double-approve: second is a no-op (already approved)
        assert!(s.approve("w1").unwrap());
        assert!(!s.approve("w1").unwrap());

        // approve only works from needs_human
        s.insert(&wf("w2")).unwrap();
        assert!(!s.approve("w2").unwrap(), "approve on armed must not fire");

        // cancel from any live state; idempotent
        assert!(s.cancel("w2").unwrap());
        assert!(!s.cancel("w2").unwrap());
    }

    /// The operator's cancel never rewrites a standing verdict (wave 884):
    /// an `x` on an `ended:blocked` row refused — the row keeps its ending
    /// AND its WHY; a live row still cancels normally.
    #[test]
    fn cancel_never_rewrites_a_standing_verdict() {
        let s = tmp_store("verdict");
        let mut row = wf("w1");
        row.state = "fired".into();
        s.insert(&row).unwrap();
        s.set_ended(
            "w1",
            Ending::Blocked,
            Some("source local#abc failed: cancelled by user"),
        )
        .unwrap();
        assert!(
            !s.cancel("w1").unwrap(),
            "the operator's cancel refuses an ended row"
        );
        let got = s.get("w1").unwrap().unwrap();
        assert_eq!(got.state, "ended:blocked", "the verdict stands");
        assert_eq!(
            got.note.as_deref(),
            Some("source local#abc failed: cancelled by user"),
            "the WHY survives the operator's hand"
        );
        // And a live workflow still cancels (the stop keeps working).
        s.insert(&wf("w2")).unwrap();
        assert!(s.cancel("w2").unwrap());
        // Both rows ended (one by the engine, one by the operator) —
        // the working set is empty, the history keeps both.
        assert_eq!(s.list_active().unwrap().len(), 0);
        assert_eq!(s.list().unwrap().len(), 2);
    }

    /// The verdict guards read the MACHINE, not a head grammar (the 1359
    /// law's writer half — waves 884/826 on every legal spelling): a
    /// machine-legal-but-padded ending is FINAL (cancel refuses, the
    /// WHY survives a late step note), a machine-legal padded park still
    /// RELEASES (approve — the gate is not stuck), and a row the machine
    /// cannot parse holds NO verdict — the cancel repairs it to a legal
    /// one instead of lying "was already ended".
    #[test]
    fn the_verdict_guards_read_the_machine_not_a_head_grammar() {
        let s = tmp_store("machguards");
        // A padded-but-machine-legal ending is final (the old LIKE head
        // grammar rewrote it and took its WHY).
        let mut done = wf("padded-done");
        done.state = " ended:done".into();
        done.note = Some("follow-up done: ok".into());
        s.insert(&done).unwrap();
        assert!(
            !s.cancel("padded-done").unwrap(),
            "the legal padded verdict refuses the operator's cancel"
        );
        s.set_note("padded-done", "tick error: dst went away")
            .unwrap();
        let got = s.get("padded-done").unwrap().unwrap();
        assert_eq!(got.state, " ended:done", "the verdict was never rewritten");
        assert_eq!(
            got.note.as_deref(),
            Some("follow-up done: ok"),
            "the WHY survives the late step note"
        );
        // A machine-legal padded park still releases (the old LIKE told
        // the human "is not parked at a gate" and left the gate stuck).
        let mut parked = wf("padded-parked");
        parked.state = " needs_human:gate".into();
        s.insert(&parked).unwrap();
        assert!(
            s.approve("padded-parked").unwrap(),
            "the legal padded park releases"
        );
        assert_eq!(s.get("padded-parked").unwrap().unwrap().state, "approved");
        // A row the machine cannot parse holds no verdict: the cancel
        // repairs it to a legal one (the old LIKE lied "was already
        // ended" about the familiar head over the unparseable end).
        let mut corrupt = wf("corrupt");
        corrupt.state = "ended:bogus".into();
        s.insert(&corrupt).unwrap();
        assert!(
            s.cancel("corrupt").unwrap(),
            "an unreadable row takes the legal verdict"
        );
        assert_eq!(s.get("corrupt").unwrap().unwrap().state, "ended:cancelled");
    }

    /// The note border (§5 spine, the 965 wave — the cancel WHY's twin):
    /// an ENDED row's note is its verdict's WHY. The tick reads its
    /// working set once; a step can stand in a wire call for seconds while
    /// the operator cancels — the step's late note (a tick error, an
    /// unreachable dst) used to land ON the ended row and replace the WHY
    /// with this flight's words. A live row still takes its note.
    #[test]
    fn a_late_note_never_rewrites_a_standing_verdict() {
        let s = tmp_store("noteguard");
        let mut row = wf("w1");
        row.state = "fired".into();
        s.insert(&row).unwrap();
        assert!(s.cancel("w1").unwrap(), "the live row cancels");
        // The step's late note (the wire call outlived the verdict):
        // refused — the WHY stands.
        s.set_note("w1", "tick error: dst went away").unwrap();
        let got = s.get("w1").unwrap().unwrap();
        assert_eq!(got.state, "ended:cancelled");
        assert_eq!(
            got.note.as_deref(),
            Some("cancelled by operator"),
            "the WHY survives the late step note"
        );
        // An engine's own ending (done) is a verdict too — the note
        // refuses there just the same.
        let mut done = wf("w2");
        done.state = "ended:done".into();
        done.note = Some("follow-up done: ok".into());
        s.insert(&done).unwrap();
        s.set_note("w2", "tick error: dst went away").unwrap();
        let got = s.get("w2").unwrap().unwrap();
        assert_eq!(
            got.note.as_deref(),
            Some("follow-up done: ok"),
            "an engine verdict's WHY survives as well"
        );
        // A LIVE row still takes its note (the mid-flight truth).
        s.insert(&wf("w3")).unwrap();
        s.set_note("w3", "waiting: 0/1 sources").unwrap();
        assert_eq!(
            s.get("w3").unwrap().unwrap().note.as_deref(),
            Some("waiting: 0/1 sources")
        );
        // The cancel's journal line stays byte-identical to `set_ended`'s
        // (the atomic UPDATE journals the same words).
        let cancelled = s
            .events("w1")
            .unwrap()
            .into_iter()
            .find(|e| e.kind == "ended")
            .expect("the cancel journals");
        assert_eq!(cancelled.detail, "cancelled — cancelled by operator");
    }

    #[test]
    fn endings_replace_endings_but_never_live() {
        let s = tmp_store("endings");
        s.insert(&wf("w1")).unwrap();
        assert!(s
            .set_ended("w1", Ending::Failed, Some("runner crashed"))
            .unwrap());
        // one ending may replace another (both final, newest wins)
        assert!(s.set_ended("w1", Ending::Cancelled, None).unwrap());
        // …but the note set alongside Failed survives (COALESCE keeps it)
        let got = s.get("w1").unwrap().unwrap();
        assert_eq!(got.state, "ended:cancelled");
        assert_eq!(got.note.as_deref(), Some("runner crashed"));
    }

    #[test]
    fn corrupt_state_row_is_reported_not_crashed() {
        let s = tmp_store("corrupt");
        s.insert(&wf("w1")).unwrap();
        {
            let conn = s.db();
            conn.execute("UPDATE workflows SET state = '???' WHERE id = 'w1'", [])
                .unwrap();
        }
        // engine working set filters by parsed state — corrupt rows drop out
        assert!(s.list_active().unwrap().is_empty());
        // a cancel still lands (ending ranks above corrupt)
        assert!(s.cancel("w1").unwrap());
    }

    #[test]
    fn src_spec_parses_and_rejects() {
        let specs = vec!["web-1:t1".to_string(), " web-2 : t2 ".to_string()];
        let srcs = parse_sources(&specs).unwrap();
        assert_eq!(
            srcs[0],
            SourceRef {
                agent: "web-1".into(),
                task: "t1".into()
            }
        );
        assert_eq!(
            srcs[1],
            SourceRef {
                agent: "web-2".into(),
                task: "t2".into()
            }
        );
        assert!(parse_sources(&["no-colon".to_string()]).is_err());
    }

    // === resume-task tracking (BACKLOG #29) ================================

    #[test]
    fn resume_task_tracked_live_then_ended_leaves_the_poll_list() {
        let s = tmp_store("resumetrack");
        s.track_resume_task("local", "Echo w766", "task-abcd1234-…")
            .unwrap();
        let live = s.live_resume_tasks().unwrap();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].agent, "local");
        assert_eq!(live[0].dialog, "Echo w766");
        assert_eq!(live[0].task_id, "task-abcd1234-…");
        assert!(!live[0].announced, "the engine announces, not the door");
        assert_eq!(live[0].status, "live");
        assert!(live[0].ended_at.is_none());
        // The CLI's `log` header reads the human words by the task id.
        let found = s.resume_task_by_task_id("task-abcd1234-…").unwrap();
        assert_eq!(found.unwrap().dialog, "Echo w766");
        assert!(
            s.resume_task_by_task_id("task-none").unwrap().is_none(),
            "an untracked id answers None, not an error"
        );
        // The host's middle word rides the row (spoken on change only).
        s.set_resume_task_status_word(live[0].id, "queued").unwrap();
        assert_eq!(
            s.live_resume_tasks().unwrap()[0].status_word.as_deref(),
            Some("queued")
        );
        // The engine announces once, then the poll sees the end — the row
        // leaves the live list (a finished resume never burns a wire call).
        s.mark_resume_task_announced(live[0].id).unwrap();
        s.end_resume_task(live[0].id, "done").unwrap();
        assert!(s.live_resume_tasks().unwrap().is_empty());
    }

    #[test]
    fn cached_session_title_answers_the_scans_cache_and_a_miss_stays_none() {
        let s = tmp_store("sesstitle");
        s.replace_sessions(
            "local",
            &[remote_agents_shared::SessionMeta {
                provider: "opencode".into(),
                id: "ses_a".into(),
                title: "w767-alive check".into(),
                updated: 1,
                cwd: None,
                resumable: true,
            }],
        )
        .unwrap();
        assert_eq!(
            s.cached_session_title("local", "opencode", "ses_a")
                .unwrap(),
            Some("w767-alive check".into())
        );
        assert_eq!(
            s.cached_session_title("kkk", "opencode", "ses_a").unwrap(),
            None,
            "another host's cache does not answer"
        );
        assert_eq!(
            s.cached_session_title("local", "opencode", "ses_none")
                .unwrap(),
            None,
            "a miss is None — the door's honest fallback"
        );
    }

    #[test]
    fn resume_task_prune_caps_ended_rows_and_never_drops_a_live_one() {
        let s = tmp_store("resumeprune");
        // A live row FIRST, then an ended one — the live row is the OLDEST
        // id and still must survive the cap (its poll is the only thing
        // that speaks its end).
        s.track_resume_task("local", "the live one", "task-live")
            .unwrap();
        let live_id = s.live_resume_tasks().unwrap()[0].id;
        // Months of ended history, seeded directly: cap + 100 rows — ONE
        // transaction (the wave-1220 rule: bulk is one commit, not one
        // fsync per row).
        {
            let mut conn = s.db();
            let tx = conn.transaction().unwrap();
            for i in 0..(super::RESUME_TASK_CAP as i64 + 100) {
                tx.execute(
                    "INSERT INTO resume_tasks (agent, dialog, task_id, announced, status, created_at, ended_at)
                     VALUES ('local', 'old', ?1, 1, 'done', 1, 2)",
                    [format!("task-old-{i}")],
                )
                .unwrap();
            }
            tx.commit().unwrap();
        }
        // One real insert fires the prune (track_resume_task is the single
        // choke point of every resume-task insert).
        s.track_resume_task("kkk", "the newest", "task-new")
            .unwrap();
        let count = |sql: &str| -> usize {
            s.db.lock()
                .unwrap()
                .query_row(sql, [], |r| r.get::<_, i64>(0))
                .unwrap() as usize
        };
        assert_eq!(
            count("SELECT count(*) FROM resume_tasks"),
            super::RESUME_TASK_CAP + 1, // the newest ended window + the live row
            "ended rows are capped, the live row is spared"
        );
        assert!(
            s.live_resume_tasks()
                .unwrap()
                .iter()
                .any(|r| r.id == live_id),
            "a live row is never pruned, however old"
        );
        assert!(
            count("SELECT count(*) FROM resume_tasks WHERE status != 'live'")
                <= super::RESUME_TASK_CAP,
            "the ended window holds the cap"
        );
    }

    #[test]
    fn the_id8_handle_finds_workflow_task_and_message() {
        // The pin of the wave: every handle a human surface prints — the
        // board card's `w815 — aedd2bf8`, the journal's `task <id8>`, a
        // letter's id — is a WORKING key on `by_handle_prefix`, via the
        // same `engine::short_id` the surfaces speak.
        let s = tmp_store("handle-kinds");
        let mut w = wf("aedd2bf8-027c-4f1c-8604-cb2363cea5e5");
        w.name = "w815".into();
        s.insert(&w).unwrap();
        s.track_resume_task(
            "local",
            "Fleet-chat",
            "6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7",
        )
        .unwrap();
        let env = s.queue_envelope("local", "review", "look", "me").unwrap();

        let hits = s.by_handle_prefix(&crate::engine::short_id(&w.id)).unwrap();
        assert_eq!(
            hits,
            vec![super::HandleHit {
                kind: "workflow",
                id: w.id.clone(),
                label: "w815".into(),
                state: Some(w.state.clone())
            }],
            "the card's handle names the workflow"
        );
        let hits = s
            .by_handle_prefix(&crate::engine::short_id(
                "6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7",
            ))
            .unwrap();
        assert_eq!(
            hits,
            vec![super::HandleHit {
                kind: "task",
                id: "6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7".into(),
                label: "Fleet-chat".into(),
                state: Some("live".into())
            }],
            "the journal's task handle names the tracked task — status riding \
             (the 1123 honesty reached the third family: the refusal naming \
             several candidates shows the live one at a glance)"
        );
        let hits = s
            .by_handle_prefix(&crate::engine::short_id(&env.id))
            .unwrap();
        assert_eq!(hits.len(), 1, "the letter's handle names the envelope");
        assert_eq!(hits[0].kind, "message");
        assert_eq!(hits[0].label, "review");
        assert!(
            s.by_handle_prefix("zzzzzzzz").unwrap().is_empty(),
            "no match is empty — the verb's exact words apply"
        );
    }

    #[test]
    fn a_shared_prefix_comes_back_whole_and_newest_first() {
        // The store never guesses: several rows sharing a prefix ALL come
        // back (newest first) so the verb can refuse naming them.
        let s = tmp_store("handle-ambiguous");
        for (id, name, created) in [
            ("aaaaaaaa-1111-0000-0000-000000000001", "w-a", 1),
            ("aaaaaaaa-2222-0000-0000-000000000002", "w-b", 2),
        ] {
            let mut w = wf(id);
            w.name = name.into();
            w.created_at = created;
            s.insert(&w).unwrap();
        }
        let hits = s.by_handle_prefix("aaaaaaaa").unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].label, "w-b", "newest first");
        assert_eq!(hits[1].label, "w-a");
    }

    #[test]
    fn the_handle_prefix_compares_literally() {
        // substr, not LIKE: the operator's `%`/`_` never widen the match
        // into a silent multi-hit.
        let s = tmp_store("handle-literal");
        let mut w = wf("w-lit");
        w.id = "aedd2bf8-027c-4f1c-8604-cb2363cea5e5".into();
        s.insert(&w).unwrap();
        assert!(s.by_handle_prefix("ae%").unwrap().is_empty());
        assert!(s.by_handle_prefix("aed_2b").unwrap().is_empty());
        assert_eq!(s.by_handle_prefix("aedd2bf8").unwrap().len(), 1);
    }

    #[test]
    fn a_task_hit_carries_its_status_so_the_refusal_names_the_live_one() {
        // The third family joins the 1123 honesty: two tasks sharing a
        // prefix come back with THEIR OWN statuses — the refusal's row
        // answers "which one is still running" without a second command
        // (the old shape carried None and pointed at the journal, which
        // scrolls away; the picking happens at the refusal). Newest
        // first, each state its own.
        let s = tmp_store("handle-task-status");
        s.track_resume_task(
            "local",
            "Echo alive",
            "aaaaaaaa-1111-0000-0000-000000000001",
        )
        .unwrap();
        s.track_resume_task(
            "local",
            "Echo stalled",
            "aaaaaaaa-2222-0000-0000-000000000002",
        )
        .unwrap();
        let rows = s.all_resume_tasks().unwrap();
        let stalled = rows
            .iter()
            .find(|r| r.dialog == "Echo stalled")
            .expect("the second row");
        s.end_resume_task(stalled.id, "stalled").unwrap();
        let hits = s.by_handle_prefix("aaaaaaaa").unwrap();
        assert_eq!(hits.len(), 2, "both come — the verb refuses naming them");
        assert_eq!(
            hits[0].state.as_deref(),
            Some("stalled"),
            "the newest (ended) first, its own status"
        );
        assert_eq!(
            hits[1].state.as_deref(),
            Some("live"),
            "the older one still live — visible at a glance"
        );
    }

    #[test]
    fn the_delivered_line_speaks_the_task_s_id8() {
        // The delivery journal line is a human surface (`drover log
        // <message>` prints it verbatim): its task rides the id8 handle
        // like every other journal word — a full uuid there was the 811
        // class's envelope survivor (found live, wave 817).
        let s = tmp_store("delivered-id8");
        let env = s.queue_envelope("local", "review", "look", "me").unwrap();
        let task = "10809ef7-ad81-413e-b011-03536a7191a6";
        s.set_envelope_delivered(&env.id, task).unwrap();
        let events = s.events_for(&env.id).unwrap();
        let detail = events
            .iter()
            .map(|e| e.detail.clone())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            detail.contains(&format!(
                "delivered → task {}",
                crate::engine::short_id(task)
            )),
            "the line speaks the handle: {detail}"
        );
        assert!(
            !detail.contains(task),
            "no full uuid in the journal line: {detail}"
        );
    }

    #[test]
    fn the_fired_and_redispatch_lines_speak_the_task_s_id8() {
        // The workflow's own evidence trail is the same human surface
        // (`drover log <wf>` prints the fired line verbatim): its task
        // rides the id8 handle — the F3 journal already speaks the short
        // way (fire_line), the stored line was the 811 class's workflow
        // survivor (found live, wave 823). The re-fire is the same verb.
        let s = tmp_store("fired-id8");
        let mut w = wf("fire-id8");
        w.state = "armed".into();
        s.insert(&w).unwrap();
        let task = "8941ccf2-20d8-47ba-88d3-3cdee39d8020";
        assert!(s.set_fired(&w.id, task, 1).unwrap());
        assert!(s.redispatch(&w.id, task, 2).unwrap());
        let events = s.events_for(&w.id).unwrap();
        let fired = events
            .iter()
            .find(|e| e.kind == "fired")
            .expect("the fired line")
            .detail
            .clone();
        let redispatch = events
            .iter()
            .find(|e| e.kind == "redispatch")
            .expect("the redispatch line")
            .detail
            .clone();
        let short = crate::engine::short_id(task);
        assert!(
            fired == format!("iteration 1 → task {short}"),
            "the fired line speaks the handle: {fired}"
        );
        assert!(
            redispatch == format!("iteration 2 → task {short}"),
            "the redispatch line speaks the handle: {redispatch}"
        );
        assert!(
            !fired.contains(task) && !redispatch.contains(task),
            "no full uuid in the journal lines"
        );
    }

    #[test]
    fn fire_history_rides_the_whole_book_oldest_first() {
        // The 826 book holds EVERY iteration's handle; the reader must
        // hand back the workflow's paper-trail in firing order — the
        // transcript walk's data. The CLI could always resolve a
        // superseded iteration by handle; the console's `t` landed on the
        // current column only (the 1145 live find), so this reader is the
        // UI's door to the earlier iterations.
        let s = tmp_store("fire-history");
        let mut w = wf("loop-history");
        w.state = "armed".into();
        s.insert(&w).unwrap();
        let t1 = "11111111-20d8-47ba-88d3-3cdee39d8020";
        let t2 = "22222222-20d8-47ba-88d3-3cdee39d8020";
        let t3 = "33333333-20d8-47ba-88d3-3cdee39d8020";
        assert!(s.set_fired(&w.id, t1, 1).unwrap());
        assert!(s.redispatch(&w.id, t2, 2).unwrap());
        assert!(s.redispatch(&w.id, t3, 3).unwrap());
        let hist = s.fire_history(&w.id).unwrap();
        assert_eq!(
            hist,
            vec![
                (t1.to_string(), 1),
                (t2.to_string(), 2),
                (t3.to_string(), 3)
            ],
            "every iteration, oldest first"
        );
        // A single-dispatch workflow carries one entry; an unknown
        // workflow carries none — both honest.
        let mut single = wf("single-shot");
        single.state = "armed".into();
        s.insert(&single).unwrap();
        assert!(s.set_fired(&single.id, t1, 1).unwrap());
        assert_eq!(s.fire_history(&single.id).unwrap().len(), 1);
        assert!(s.fire_history("no-such-workflow").unwrap().is_empty());
    }

    #[test]
    fn the_letter_task_s_handle_opens_its_owner_s_evidence() {
        // The delivery line prints `delivered → task <id8>` (wave 817) —
        // that handle must OPEN doors, not just read nicely: a letter's
        // dispatched task never enters resume_tasks or workflows, so its
        // evidence bridge is the owner envelope (queued → delivered →
        // reply/failed/withdraw, one journal).
        let s = tmp_store("letter-task");
        let env = s.queue_envelope("local", "review", "look", "me").unwrap();
        let task = "10809ef7-ad81-413e-b011-03536a7191a6";
        s.set_envelope_delivered(&env.id, task).unwrap();
        s.set_envelope_failed(&env.id, "withdrawn by operator")
            .unwrap();

        // The handle resolves: kind "task", the topic as the human words.
        let hits = s.by_handle_prefix(&crate::engine::short_id(task)).unwrap();
        assert_eq!(
            hits,
            vec![super::HandleHit {
                kind: "task",
                id: task.into(),
                label: "review".into(),
                state: None
            }],
            "the delivery line's handle is a working key"
        );
        // The evidence bridge: the task's log is the envelope's arc.
        let events = s.events_for(task).unwrap();
        assert!(
            events.len() >= 2,
            "the whole arc rides with the owner: {:?}",
            events.iter().map(|e| e.detail.as_str()).collect::<Vec<_>>()
        );
        assert!(
            events.iter().any(|e| e.detail.contains(&format!(
                "delivered → task {}",
                crate::engine::short_id(task)
            ))),
            "the delivery line is in the evidence"
        );
        assert!(
            events.iter().any(|e| e.detail.contains("withdrawn")),
            "the withdraw lands in the same evidence"
        );
        // The owner lookup for the log header.
        let owner = s.envelope_by_task_id(task).unwrap().expect("owner found");
        assert_eq!(owner.id, env.id);
        assert!(
            s.envelope_by_task_id("00000000-0000-0000-0000-000000000000")
                .unwrap()
                .is_none(),
            "no task — no owner"
        );
        // The full task id takes the same road (exact-word resolution).
        assert_eq!(
            s.events_for(task).unwrap().len(),
            s.events_for(&env.id).unwrap().len()
        );
    }

    #[test]
    fn the_journal_s_task_handle_opens_the_log() {
        // The dead door found live: F3 says `task 6ed42fbf ended failed —
        // gist` and README says `drover log <task-id>` — but log only took
        // the FULL id, so the handle the journal handed out opened
        // nothing ("no events recorded for 6ed42fbf"). The resolution
        // chain: handle → full id → events. The first fix resolved RESUME
        // tasks only; the live probe caught the surviving door: a
        // WORKFLOW-fired task lives on `workflows.fired_task`, not in
        // resume_tasks. Both resolve now.
        let s = tmp_store("handle-log");
        let mut w = wf("c18aeafb-ef85-4073-942c-2bf9c9ae3f1c");
        w.name = "w816".into();
        s.insert(&w).unwrap();
        // Through the real fire (the handle book fills at set_fired since
        // wave 826 — a fixture writing the column directly would be a path
        // no workflow ever takes).
        s.set_fired(&w.id, "20f43489-1110-4115-a4b0-fb499568942b", 1)
            .unwrap();
        s.record(
            "ended",
            "20f43489-1110-4115-a4b0-fb499568942b",
            "failed — runner exited with code 1",
        )
        .unwrap();
        s.track_resume_task(
            "local",
            "Fleet-chat",
            "6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7",
        )
        .unwrap();
        // The fired task's handle: resolves THROUGH the workflow that
        // fired it, the workflow's name rides as the label.
        let fire8 = crate::engine::short_id("20f43489-1110-4115-a4b0-fb499568942b");
        let hits = s.by_handle_prefix(&fire8).unwrap();
        assert_eq!(hits.len(), 1, "the fire line's handle resolves");
        assert_eq!(hits[0].kind, "task");
        assert_eq!(hits[0].label, "w816", "the owning workflow names it");
        // The evidence rides the OWNER's journal (events are keyed by the
        // workflow id) — events_for bridges the task id to it, and the
        // workflow name labels the log header through workflow_by_fired_task.
        let events = s.events_for(&hits[0].id).unwrap();
        assert!(!events.is_empty(), "the handle opens the evidence");
        assert!(events.iter().any(|e| e.detail.contains("runner exited")));
        assert_eq!(
            s.workflow_by_fired_task(&hits[0].id)
                .unwrap()
                .expect("owner")
                .name,
            "w816"
        );
        // The resumed dialog's handle: the same currency, its own row.
        let task8 = crate::engine::short_id("6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7");
        let hits = s.by_handle_prefix(&task8).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].label, "Fleet-chat");
    }

    #[test]
    fn a_superseded_fired_task_keeps_its_handle_door_open() {
        // The live find (wave 826, the first verify-loop arc driven end to
        // end): the journal speaks BOTH iterations — `fired · iter 1/2 →
        // 78137452 on local` and `re-fired · iter 2/2 → c06c5e49 on local`
        // — but `redispatch` overwrote the fired_task column, and
        // iteration 1's handle answered "no events recorded" while
        // iteration 2's opened. The book keeps every key working.
        let s = tmp_store("superseded-fire");
        let mut w = wf("aaaaaaaa-b050-4b0a-8b05-0e06ce94b050");
        w.name = "w826-loop".into();
        s.insert(&w).unwrap();
        let first = "78137452-d8ca-4d63-9ba4-4a1f2e56c7aa";
        let second = "c06c5e49-6b0d-4c02-9f10-8e3a7d94b521";
        s.set_fired(&w.id, first, 1).unwrap();
        s.redispatch(&w.id, second, 2).unwrap();

        // The SUPERSEDED task's id8: exactly one hit, the owner's name.
        // The old code (column-only) returned zero — the discriminator.
        let hits = s.by_handle_prefix(&crate::engine::short_id(first)).unwrap();
        assert_eq!(
            hits,
            vec![super::HandleHit {
                kind: "task",
                id: first.into(),
                label: "w826-loop".into(),
                state: None
            }],
            "iteration 1's handle survives the redispatch"
        );
        // The CURRENT task's id8: exactly one hit too — the book replaced
        // the column query, so the current task is not double-listed (a
        // naive keep-both reads "several rows share the prefix" and
        // refuses a unique handle).
        let hits = s
            .by_handle_prefix(&crate::engine::short_id(second))
            .unwrap();
        assert_eq!(
            hits,
            vec![super::HandleHit {
                kind: "task",
                id: second.into(),
                label: "w826-loop".into(),
                state: None
            }],
            "the re-fired handle resolves once"
        );
        // Both handles open the owner's evidence.
        for task in [first, second] {
            let events = s.events_for(task).unwrap();
            assert!(
                events.iter().any(|e| e.detail.contains(&format!(
                    "iteration {} → task",
                    if task == first { 1 } else { 2 }
                ))),
                "the handle opens the owner journal: {events:?}"
            );
        }
        // The log header names the owner for BOTH handles — the live
        // probe caught `== d3cff282… () ==` (empty parentheses) on the
        // superseded one.
        for task in [first, second] {
            assert_eq!(
                s.fired_task_owner_name(task).unwrap().as_deref(),
                Some("w826-loop"),
                "the header names the owner: {task}"
            );
        }
    }

    #[test]
    fn the_header_bridge_returns_the_owner_row_for_every_fired_handle() {
        // The header's state-bearing leg (wave 1161): the trail a task
        // handle opens is the OWNER's — the row the header reads must
        // come from the same bridge, or the header stays bare while the
        // events below it tell the run's state (the 1127 lie, alive on
        // the journal/card currency). Current column AND superseded book
        // return the owner ROW (state and holder ride it); a letter's
        // dispatched task and a resumed dialog's task are nobody's
        // workflow — None, the bare header is their own face's word.
        let s = tmp_store("header-bridge");
        let mut w = wf("bbbbbbbb-c050-4b0a-8b05-0e06ce94b050");
        w.name = "w1161-bridge".into();
        s.insert(&w).unwrap();
        let current = "11111111-aa50-4c63-9ba4-4a1f2e56c7aa";
        let superseded = "22222222-bb50-4d02-9f10-8e3a7d94b521";
        assert!(s.set_fired(&w.id, superseded, 1).unwrap(), "the fire lands");
        assert!(
            s.redispatch(&w.id, current, 2).unwrap(),
            "the re-fire lands (armed → fired by set_fired first)"
        );
        // The run ends; the handle book keeps both keys.
        s.set_ended(&w.id, crate::workflow::Ending::Done, None)
            .unwrap();

        for task in [current, superseded] {
            let owner = s
                .workflow_by_any_fired_task(task)
                .unwrap()
                .expect("the fired handle carries its owner's row");
            assert_eq!(owner.id, w.id, "the owner: {task}");
            assert_eq!(owner.name, "w1161-bridge");
            assert_eq!(
                owner.state, "ended:done",
                "the header reads the run's state from this row"
            );
        }
        // The nobody's-workflow references stay None — the bare header is
        // their own face's word (their states speak on their own faces).
        assert!(
            s.workflow_by_any_fired_task("00000000-0000-0000-0000-000000000000")
                .unwrap()
                .is_none(),
            "a stranger matches nothing"
        );
        let resumed = "33333333-cc50-4e02-9f10-8e3a7d94b521";
        s.track_resume_task("local", "Fleet-chat", resumed).unwrap();
        assert!(
            s.workflow_by_any_fired_task(resumed).unwrap().is_none(),
            "a resumed dialog's task is no workflow-fired task"
        );
    }

    #[test]
    fn the_backfill_hands_old_stores_the_current_handle() {
        // A store written before the book: its CURRENT fired task must
        // keep opening after the upgrade (the superseded ids from before
        // the migration are gone from the disk — nothing to restore).
        let dir = std::env::temp_dir().join(format!(
            "drover-store-backfill-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let path = dir.join("w.db");
        {
            let s = Store::load(path.clone());
            let mut w = wf("bbbbbbbb-c050-4b0a-8b05-0e06ce94b050");
            w.name = "pre-book".into();
            s.insert(&w).unwrap();
            // The pre-book truth: the column set by an old binary, no
            // book row (the fresh schema's backfill found an empty
            // workflows table at first load).
            let conn = s.db();
            conn.execute(
                "UPDATE workflows SET fired_task = 'd06c5e49-6b0d-4c02-9f10-8e3a7d94b522' WHERE id = ?1",
                rusqlite::params![w.id],
            )
            .unwrap();
            conn.execute("DELETE FROM fired_tasks", []).unwrap();
        }
        let s = Store::load(path);
        let hits = s
            .by_handle_prefix(&crate::engine::short_id(
                "d06c5e49-6b0d-4c02-9f10-8e3a7d94b522",
            ))
            .unwrap();
        assert_eq!(hits.len(), 1, "the upgrade keeps the handle working");
        assert_eq!(hits[0].label, "pre-book");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
