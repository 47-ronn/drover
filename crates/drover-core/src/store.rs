//! Workflow persistence — SQLite, one row per workflow.
//!
//! Transitions are guarded and monotone (see [`workflow::state_rank`]): the
//! store only moves a row to the SAME or a LATER state rank, so a stale write
//! (a second approver racing a cancel, a crashed engine's retry arriving late)
//! can never resurrect an earlier state, and a corrupt state string can never
//! overwrite a live one. Every transition is one UPDATE with a `WHERE state`
//! guard, executed inside the connection's mutex — atomic per row.

use crate::now_ms;
use crate::workflow::{state_rank, Ending, Join, SourceRef, VerifyStep, Workflow};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension};
use std::path::PathBuf;
use std::sync::Mutex;

/// Column list shared by every SELECT — positional order for `row_to_wf`.
const WF_COLS: &str = "id, name, sources, join_mode, dst_agent, prompt, verify, \
                       max_iterations, require_gate, state, iterations, fired_task, note, created_at, \
                       state_changed_at";

pub struct Store {
    db: Mutex<Connection>,
}

impl Store {
    /// Open (or create) the workflow store.
    pub fn load(path: PathBuf) -> Self {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = match Connection::open(&path) {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("workflow store ({path:?}): {e}; using in-memory");
                Connection::open_in_memory().expect("in-memory sqlite")
            }
        };
        if let Err(e) = init_schema(&conn) {
            tracing::warn!("workflow schema init: {e}");
        }
        Self {
            db: Mutex::new(conn),
        }
    }

    /// Insert a freshly-armed workflow. A duplicate id is a quiet no-op (the
    /// armer gets `false`) — not an error — so re-arming after a lost reply is
    /// safe. Uses `ON CONFLICT DO NOTHING` (plain INSERT would raise).
    pub fn insert(&self, wf: &Workflow) -> Result<bool> {
        let conn = self.db.lock().unwrap();
        let n = conn
            .execute(
                "INSERT INTO workflows (id, name, sources, join_mode, dst_agent, prompt, verify,
                                       max_iterations, require_gate, state, iterations, fired_task, note, created_at,
                                       state_changed_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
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
                    wf.max_iterations as i64,
                    wf.require_gate as i64,
                    wf.state,
                    wf.iterations as i64,
                    wf.fired_task,
                    wf.note,
                    wf.created_at as i64,
                    wf.state_changed_at as i64,
                ],
            )
            .context("insert workflow")?;
        Ok(n == 1)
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
        Ok(all.into_iter().filter(|w| w.is_active()).collect())
    }

    pub fn get(&self, id: &str) -> Result<Option<Workflow>> {
        let conn = self.db.lock().unwrap();
        let mut stmt = conn.prepare(&format!("SELECT {WF_COLS} FROM workflows WHERE id = ?1"))?;
        let mut rows = stmt.query_map([id], row_to_wf)?;
        match rows.next() {
            Some(w) => Ok(Some(w?)),
            None => Ok(None),
        }
    }

    /// Guarded transition: move `id` from state-rank `from` to exactly `to`
    /// (a full state string). Returns the row as stored AFTER (None if the
    /// row vanished). `Ok(false)` = guard rejected (someone else moved first).
    pub fn transition(&self, id: &str, from: &str, to: &str) -> Result<bool> {
        // `from`/`to` are state STRINGS; compare by rank prefix (needs_human
        // may carry different reasons).
        let conn = self.db.lock().unwrap();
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
                rusqlite::params![id, to, cur, now_ms()],
            )
            .context("transition workflow")?;
        Ok(n == 1)
    }

    /// Record a dispatch: `approved|armed → fired`, bump `iterations`, and set
    /// `fired_task` — one guarded UPDATE, so a crash can never split the three.
    pub fn set_fired(&self, id: &str, fired_task: &str, iterations: u32) -> Result<bool> {
        let conn = self.db.lock().unwrap();
        let n = conn
            .execute(
                "UPDATE workflows SET state = 'fired', fired_task = ?2, iterations = ?3, state_changed_at = ?4
                 WHERE id = ?1 AND state IN ('armed', 'approved')",
                rusqlite::params![id, fired_task, iterations as i64, now_ms()],
            )
            .context("set fired")?;
        Ok(n == 1)
    }

    /// Re-dispatch a follow-up iteration: `fired|verifying → fired` with a new
    /// task id and iteration count. This is the verify-loop path (and the
    /// crash-recovery path for a `fired` row that lost its task id): the
    /// workflow is mid-flight, so only these two states may re-fire.
    pub fn redispatch(&self, id: &str, fired_task: &str, iterations: u32) -> Result<bool> {
        let conn = self.db.lock().unwrap();
        let n = conn
            .execute(
                "UPDATE workflows SET state = 'fired', fired_task = ?2, iterations = ?3, state_changed_at = ?4
                 WHERE id = ?1 AND state IN ('fired', 'verifying')",
                rusqlite::params![id, fired_task, iterations as i64, now_ms()],
            )
            .context("redispatch workflow")?;
        Ok(n == 1)
    }

    /// Park at the gate: `armed → needs_human:<reason>`.
    pub fn set_needs_human(&self, id: &str, reason: &str) -> Result<bool> {
        let conn = self.db.lock().unwrap();
        let n = conn
            .execute(
                "UPDATE workflows SET state = ?2, note = ?3, state_changed_at = ?4 WHERE id = ?1 AND state = 'armed'",
                rusqlite::params![id, format!("needs_human:{reason}"), reason, now_ms()],
            )
            .context("set needs_human")?;
        Ok(n == 1)
    }

    /// Human approved: `needs_human:* → approved` (any reason matches — the
    /// approver read the note).
    pub fn approve(&self, id: &str) -> Result<bool> {
        let conn = self.db.lock().unwrap();
        let n = conn
            .execute(
                "UPDATE workflows SET state = 'approved', state_changed_at = ?2
                 WHERE id = ?1 AND state LIKE 'needs_human%'",
                rusqlite::params![id, now_ms()],
            )
            .context("approve workflow")?;
        Ok(n == 1)
    }

    /// Kill a workflow from ANY live state (or replace one ending with another).
    /// Idempotent per ending: already-`cancelled` → false.
    pub fn set_ended(&self, id: &str, ending: Ending, note: Option<&str>) -> Result<bool> {
        let conn = self.db.lock().unwrap();
        let to = format!("ended:{}", ending.as_str());
        let n = conn
            .execute(
                "UPDATE workflows SET state = ?2, note = COALESCE(?3, note), state_changed_at = ?4
                 WHERE id = ?1 AND state <> ?2",
                rusqlite::params![id, to, note, now_ms()],
            )
            .context("set ended")?;
        Ok(n == 1)
    }

    /// Cancel = end with `cancelled` (the console's `x`, the CLI's `cancel`).
    pub fn cancel(&self, id: &str) -> Result<bool> {
        self.set_ended(id, Ending::Cancelled, Some("cancelled by operator"))
    }

    pub fn set_note(&self, id: &str, note: &str) -> Result<()> {
        let conn = self.db.lock().unwrap();
        conn.execute(
            "UPDATE workflows SET note = ?2 WHERE id = ?1",
            rusqlite::params![id, note],
        )
        .context("set workflow note")?;
        Ok(())
    }

    fn query_many<P: rusqlite::Params>(&self, sql: &str, params: P) -> Result<Vec<Workflow>> {
        let conn = self.db.lock().unwrap();
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map(params, row_to_wf)?;
        let mut out = Vec::new();
        for w in rows {
            out.push(w?);
        }
        Ok(out)
    }
}

fn row_to_wf(row: &rusqlite::Row) -> rusqlite::Result<Workflow> {
    let sources_json: String = row.get(2)?;
    let join_str: String = row.get(3)?;
    let verify_json: Option<String> = row.get(6)?;
    Ok(Workflow {
        id: row.get(0)?,
        name: row.get(1)?,
        sources: serde_json::from_str(&sources_json).unwrap_or_default(),
        join: Join::parse(&join_str).unwrap_or(Join::All),
        dst_agent: row.get(4)?,
        prompt: row.get(5)?,
        verify: verify_json.and_then(|s| serde_json::from_str::<VerifyStep>(&s).ok()),
        max_iterations: (row.get::<_, i64>(7)?).max(1) as u32,
        require_gate: row.get::<_, i64>(8)? != 0,
        state: row.get(9)?,
        iterations: (row.get::<_, i64>(10)?).max(0) as u32,
        fired_task: row.get(11)?,
        note: row.get(12)?,
        created_at: row.get::<_, i64>(13)?.max(0) as u64,
        state_changed_at: row.get::<_, i64>(14)?.max(0) as u64,
    })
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
            state_changed_at INTEGER NOT NULL DEFAULT 0
        )",
        [],
    )
    .context("create workflows schema")?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_workflows_state ON workflows(state, created_at)",
        [],
    )
    .context("create workflows index")?;
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_store(tag: &str) -> Store {
        let dir = std::env::temp_dir().join(format!(
            "drover-store-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        Store::load(dir.join("w.db"))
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
        }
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
        assert_eq!(s.list_active().unwrap().len(), 1);
        // ended rows stay listed (history) but leave the working set
        assert_eq!(s.list().unwrap().len(), 2);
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
            let conn = s.db.lock().unwrap();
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
}
