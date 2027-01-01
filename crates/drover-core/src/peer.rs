//! The relay peer — drover's own connection to the room.
//!
//! Speaks the `remote-agents-shared` wire protocol (protobuf frames over a
//! WebSocket, command payloads E2E-encrypted with the room cipher — the relay
//! stays blind). This is a *thin* client compared to `remote-agent`'s loop:
//! drover never executes peer commands and never opens UDP data channels; it
//! authenticates, keeps the roster, sends commands, and awaits their results.
//!
//! ```text
//! dial ──▶ ws /ws/room/<room> (Authorization: Bearer <token>)
//!      ──▶ Auth{room, token, agent_info}   ─▶ AuthOk{session_id}
//!      ──▶ ListAgents                       ─▶ AgentList / AgentJoined / AgentLeft
//! command(agent, Command) ──▶ Command{request_id, target, payload}
//!                          ◀── CommandResult{request_id, agent_id, result}
//! ```

use crate::config::Config;
use anyhow::{bail, Context, Result};
use futures::{SinkExt, StreamExt};
use remote_agents_shared::{
    AgentEvent, AgentInfo, ClientMessage, Command, CommandResult, ServerMessage, Target,
};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, RwLock};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

/// Send a command, await its result — this long.
const CMD_TIMEOUT: Duration = Duration::from_secs(60);
/// Probe a source task — this long (a dead host must not stall a whole tick).
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// Keepalive.
const PING_INTERVAL: Duration = Duration::from_secs(30);

/// The roster re-hears the room on the ping's cadence (wave 1456): boot's
/// single ListAgents is ONE hearing. A twin that joins later never reaches
/// this console (#85: same-id siblings are excluded from each other's
/// broadcasts — the victim's join is invisible), and a peer that dies
/// silently never announces its exit (the relay broadcasts no connections
/// decrement — 1455's hearing economics): both stayed invisible FOREVER on
/// boot-only hearing. A fresh AgentList carries the relay's live dedup
/// count — the victim's own row learns `identity ×N`, a stale marker
/// clears, ghost peers leave the roster.
const ROSTER_REHEAR_MS: u64 = PING_INTERVAL.as_millis() as u64;

fn roster_rehear_due(last_rehear_ms: u64, now_ms: u64) -> bool {
    // A stamp from the future (clock skew between ticks) is overdue RIGHT
    // NOW — skew must never silence the roster, only delay it to the beat.
    last_rehear_ms > now_ms || now_ms.saturating_sub(last_rehear_ms) >= ROSTER_REHEAR_MS
}
/// The silence watch (wave 1436, BACKLOG #57's offline half): a link
/// that answers NO frame for this long — not even a pong to three
/// keepalive pings — is dead for orchestration, however ESTAB the TCP
/// looks. The 1435 wedge rode exactly that shape: pings flowed, bytes
/// acked, and the room stayed silent for hours while the law
/// («обрыв линка = мгновенный fail-offline») had no wire fact to speak
/// from. Pong-silence is the fact; three unanswered pings is the line.
const FRAME_SILENCE: Duration = Duration::from_secs(90);
/// The dial bound (wave 1437, the 104/105 family — the last unbounded
/// wire call): `connect_async` has no timeout of its own, and the 1436
/// blackhole hunt measured the fail word riding an IMPLICIT cap (the
/// remote's own RST, "Handshake not finished" at ~10 s) — a quieter
/// remote (accept, then never answer) would hang the dial forever, and
/// a hanging dial is a boot that never breathes. 25 s: a healthy relay
/// answers the handshake in milliseconds, and the worst legal arc (one
/// dial per attempt) sits well under the tick watch's breath line — the
/// OFFLINE word speaks first, the watch never words mid-dial.
const DIAL_TIMEOUT: Duration = Duration::from_secs(25);

/// The word-lane watch (wave 1454, BACKLOG #85's live pain, reproduced in
/// this very wave's stand): the room can stop ANSWERING our words while
/// still answering FRAMES. A twin console with the same default identity
/// re-registers the id over ours (the relay's own warning: «duplicates …
/// can hijack routing»); the room feed freezes, the replies stop arriving
/// or come back as the relay's own pending-cap refusals, and keepalive
/// pings keep `alive` true for hours — the console looks alive while every
/// wire word dies, the strip freezes on its last honest frame, and nothing
/// speaks. The frames' silence law (FRAME_SILENCE) cannot see this shape —
/// frames flow. The WORDS' own silence is the fact: `WORD_FAIL_STREAK`
/// consecutive word-lane failures (see [`is_word_lane_err`]), never
/// interrupted by a success and newest within the window, mean the room
/// stopped hearing us. The only cure the console owns is a redial — a
/// fresh connect re-registers the identity and the routing follows it.
const WORD_FAIL_STREAK: u32 = 3;
const WORD_FAIL_WINDOW_MS: u64 = 600_000;

/// Does this command error mean the room's WORD path failed (rather than a
/// host's honest refusal of a task — that one is an answer, and an answer
/// proves the room hears us)? Pure (unit-tested).
#[must_use]
pub fn is_word_lane_err(text: &str) -> bool {
    text.contains("no reply from")            // the reply never came (CMD_TIMEOUT)
        || text.contains("relay writer is gone") // the socket refused our frame
        || text.contains("send to ")          // the send itself failed
        || text.contains("too many pending requests") // the relay's pending-cap refusal
}

/// The word-lane verdict (the pure half): enough consecutive word-lane
/// failures and the newest one inside the window — the room stopped
/// hearing us. Pure (unit-tested).
#[must_use]
pub fn word_lane_dead(streak: u32, last_fail_ms: u64, now_ms: u64) -> bool {
    streak >= WORD_FAIL_STREAK && now_ms.saturating_sub(last_fail_ms) <= WORD_FAIL_WINDOW_MS
}

type Reply = std::result::Result<CommandResult, String>;
type Pending = Arc<RwLock<HashMap<String, oneshot::Sender<Reply>>>>;

/// How many journal events the peer keeps AND the board surfaces (P2 #9
/// добор): publish used to take only 40 of these 200 — events 41..200 were
/// alive in the peer but invisible to the F3 journal. One constant, both
/// sides, no drift.
pub const JOURNAL_WINDOW: usize = 200;

/// A live connection to the relay: writer handle + reader-fed shared state.
/// Cloneable — the engine hands copies to spawned per-agent scan tasks; all
/// clones share the one socket, pending map, and roster.
#[derive(Clone)]
pub struct Peer {
    tx: mpsc::Sender<Vec<u8>>,
    pending: Pending,
    roster: Arc<RwLock<Vec<AgentInfo>>>,
    events: Arc<RwLock<VecDeque<crate::board::JournalLine>>>,
    alive: Arc<AtomicBool>,
    // The word-lane watch's counters (wave 1454): consecutive word-lane
    // failures and when the newest one happened. Any successful command —
    // and any host's honest ANSWER that is not a word-lane failure — resets
    // the streak: an answered word proves the room hears us.
    word_fails: Arc<AtomicU32>,
    word_fail_at: Arc<AtomicU64>,
    session_id: String,
    cipher: remote_agents_shared::Cipher,
    info: AgentInfo,
}

impl Peer {
    /// Dial + authenticate. Returns the peer and a join handle for the
    /// reader/ping tasks (they end when the socket does; `alive` flips false).
    /// A `DialErr::Auth` from a legacy relay is retried once with `?token=`.
    pub async fn connect(cfg: &Config) -> Result<Peer> {
        let ws_base = format!(
            "{}/ws/room/{}",
            cfg.relay_url.trim_end_matches('/'),
            cfg.room
        );
        tracing::info!("drover: connecting to {ws_base}");
        let info = cfg.agent_info();
        let auth = ClientMessage::Auth {
            room: cfg.room.clone(),
            token: cfg.token.clone(),
            agent_info: Some(Box::new(info.clone())),
        };
        let auth_bytes = auth
            .to_proto_bytes()
            .map_err(|e| anyhow::anyhow!("encode auth frame: {e:?}"))?;

        let (stream, session_id) = match dial_auth(&ws_base, auth_bytes.clone(), &cfg.token).await {
            Ok(pair) => pair,
            Err(DialErr::Auth(reason)) => {
                tracing::warn!(
                    "relay rejected header auth ({reason}); retrying legacy ?token= URL"
                );
                let legacy = format!("{ws_base}?token={}", cfg.token);
                match dial_auth(&legacy, auth_bytes, &cfg.token).await {
                    Ok(pair) => pair,
                    Err(DialErr::Auth(reason)) => bail!("relay auth failed: {reason}"),
                    Err(DialErr::Other(e)) => return Err(e.context("connect relay")),
                }
            }
            Err(DialErr::Other(e)) => return Err(e.context("connect relay")),
        };
        tracing::info!(
            "drover: joined room '{}' as {} (session {})",
            cfg.room,
            info.id,
            short(&session_id)
        );

        let (writer, mut reader) = stream.split();
        let (tx, mut rx) = mpsc::channel::<Vec<u8>>(64);
        let pending: Pending = Arc::new(RwLock::new(HashMap::new()));
        let roster = Arc::new(RwLock::new(Vec::new()));
        let events = Arc::new(RwLock::new(VecDeque::new()));
        let alive = Arc::new(AtomicBool::new(true));
        let word_fails = Arc::new(AtomicU32::new(0));
        let word_fail_at = Arc::new(AtomicU64::new(crate::now_ms()));
        // The silence watch's clock: the reader bumps it on EVERY frame,
        // the pinger judges it after every keepalive (the pong IS the
        // wire's honest liveness — a peer that answers nothing is a
        // blackhole however healthy the TCP looks).
        let last_frame = Arc::new(std::sync::atomic::AtomicU64::new(crate::now_ms()));
        let cipher = cfg.cipher();
        push_event(
            &events,
            None,
            format!("connected · session {}", short(&session_id)),
        )
        .await;

        // Writer: raw frames from the channel to the socket.
        {
            let alive = alive.clone();
            let pending = pending.clone();
            tokio::spawn(async move {
                let mut writer = writer;
                while let Some(bytes) = rx.recv().await {
                    if writer.send(Message::Binary(bytes)).await.is_err() {
                        break;
                    }
                }
                // Channel closed or socket gone: fail every waiter.
                alive.store(false, Ordering::Relaxed);
                fail_all(&pending, "connection closed").await;
                let _ = writer.close().await;
            });
        }

        // Reader: frames → pending / roster / journal. Owns a cipher clone for
        // decrypting results (the room derivation is fixed for the process).
        {
            let alive = alive.clone();
            let pending = pending.clone();
            let roster = roster.clone();
            let events = events.clone();
            let cipher = cipher.clone();
            let last_frame = last_frame.clone();
            tokio::spawn(async move {
                while let Some(frame) = reader.next().await {
                    let Ok(Message::Binary(bytes)) = frame else {
                        continue;
                    };
                    // Any answering frame is a heartbeat: pongs, roster
                    // broadcasts, results — the silence watch only
                    // judges TOTAL silence (the 1435 blackhole).
                    last_frame.store(crate::now_ms(), Ordering::Relaxed);
                    let Ok(msg) = ServerMessage::from_proto_bytes(&bytes) else {
                        tracing::debug!("drover: undecodable frame ({} bytes)", bytes.len());
                        continue;
                    };
                    handle_frame(msg, &cipher, &pending, &roster, &events).await;
                }
                alive.store(false, Ordering::Relaxed);
                fail_all(&pending, "connection lost").await;
            });
        }

        // Ping keepalive: a send failure means the writer/socket is gone.
        {
            let tx = tx.clone();
            let alive = alive.clone();
            let last_frame = last_frame.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(PING_INTERVAL);
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                let mut last_rehear = crate::now_ms();
                loop {
                    tick.tick().await;
                    if !alive.load(Ordering::Relaxed) {
                        return;
                    }
                    let Ok(bytes) = ClientMessage::Ping.to_proto_bytes() else {
                        return;
                    };
                    if tx.send(bytes).await.is_err() {
                        alive.store(false, Ordering::Relaxed);
                        return;
                    }
                    // The roster's re-hearing (wave 1456): every ping, the
                    // console asks the room who is here — a twin that joined
                    // after boot (#85) and a peer that died silently (1455)
                    // both arrive with the next honest list.
                    if roster_rehear_due(last_rehear, crate::now_ms()) {
                        let Ok(list) = ClientMessage::ListAgents.to_proto_bytes() else {
                            return;
                        };
                        if tx.send(list).await.is_err() {
                            alive.store(false, Ordering::Relaxed);
                            return;
                        }
                        last_rehear = crate::now_ms();
                    }
                    // The silence watch: the pinger judges after every
                    // keepalive. A link that answered NO frame for three
                    // pings is a blackhole — declare it dead so the
                    // engine's own `alive` check breaks the loop and the
                    // honest offline word speaks (the 1435 law: a silent
                    // link must never masquerade as a connected room).
                    if frame_silence_dead(crate::now_ms(), last_frame.load(Ordering::Relaxed)) {
                        tracing::warn!(
                            "drover: relay answered no frame for {}s — declaring the link lost",
                            FRAME_SILENCE.as_secs()
                        );
                        alive.store(false, Ordering::Relaxed);
                        return;
                    }
                }
            });
        }

        let p = Peer {
            tx,
            pending,
            roster,
            events,
            alive,
            word_fails,
            word_fail_at,
            session_id,
            cipher,
            info,
        };
        // Prime the roster (the reader fills it asynchronously).
        let _ = p.send(ClientMessage::ListAgents).await;
        Ok(p)
    }

    /// Still connected? The socket tasks ending, a failed writer send,
    /// or the silence watch's verdict (three unanswered pings) all flip
    /// this — an honest `false` is what lets the engine break its loop
    /// and speak the offline word instead of masquerading forever.
    #[must_use]
    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    /// Room roster snapshot.
    pub async fn roster(&self) -> Vec<AgentInfo> {
        self.roster.read().await.clone()
    }

    /// Our identity as announced.
    #[must_use]
    pub fn info(&self) -> &AgentInfo {
        &self.info
    }

    /// Relay-assigned session id (short form for logs).
    #[must_use]
    pub fn session(&self) -> &str {
        &self.session_id
    }

    /// Recent journal lines (connection lifecycle, roster changes, task
    /// transitions), newest first — what the console's F3 journal shows.
    pub async fn events(&self, max: usize) -> Vec<crate::board::JournalLine> {
        let ev = self.events.read().await;
        ev.iter().take(max).cloned().collect()
    }

    /// Post an orchestrator event into the journal (the engine notes scans,
    /// reconnects …). `agent = None` for relay/connection events.
    pub async fn note(&self, agent: Option<String>, line: String) {
        push_event(&self.events, agent, line).await;
    }

    /// Announce this console's live-board tags to the room: the relay
    /// updates OUR roster entry and re-broadcasts it as AgentJoined to
    /// every peer (the announcer itself is excluded). Fire-and-forget —
    /// UpdateAgent has no reply; a send failure means the link is down
    /// and the caller retries on its next change. This is how NEEDS YOU
    /// parked on console A becomes visible on console B with zero board
    /// sync and zero protocol changes (wave 1287): the roster is the
    /// room's native self-description channel.
    pub async fn announce(&self, tags: Vec<String>) -> Result<()> {
        let mut info = self.info.clone();
        info.tags = tags;
        self.send(ClientMessage::UpdateAgent {
            agent_info: Box::new(info),
        })
        .await
    }

    /// Send a raw (proto-encoded) frame.
    async fn send(&self, msg: ClientMessage) -> Result<()> {
        let bytes = msg
            .to_proto_bytes()
            .map_err(|e| anyhow::anyhow!("encode frame: {e:?}"))?;
        self.tx.send(bytes).await.context("relay writer is gone")
    }

    /// Dispatch one command to one agent and await its (decrypted) result.
    /// `agent` may be an agent ID or an agent NAME (resolved via the roster —
    /// humans type names; the board shows both, `local` is a name).
    pub async fn command(&self, agent: &str, cmd: Command) -> Result<CommandResult> {
        if !self.alive() {
            bail!("not connected");
        }
        // Name → id: the roster is authoritative, and a name that answers to
        // several hosts is not an address — it fails here, honestly, instead
        // of silently riding the first match.
        let target = resolve_target(&self.roster().await, agent).map_err(anyhow::Error::msg)?;
        let agent = target.as_str();
        let request_id = uuid::Uuid::new_v4().to_string();
        let payload = cmd
            .encrypt(&self.cipher)
            .map_err(|e| anyhow::anyhow!("encrypt command: {e:?}"))?;
        let (tx_reply, rx_reply) = oneshot::channel::<Reply>();
        self.pending
            .write()
            .await
            .insert(request_id.clone(), tx_reply);

        let sent = self
            .send(ClientMessage::Command {
                request_id: request_id.clone(),
                target: Target::Agent {
                    id: agent.to_string(),
                },
                payload,
            })
            .await;
        if sent.is_err() {
            self.pending.write().await.remove(&request_id);
            self.note_word_fail();
            bail!("send to {agent} failed");
        }

        let reply = timeout(CMD_TIMEOUT, rx_reply).await;
        self.pending.write().await.remove(&request_id);
        match reply {
            Err(_) => {
                self.note_word_fail();
                bail!("no reply from {agent} within {CMD_TIMEOUT:?}")
            }
            Ok(Err(_lost)) => {
                self.note_word_fail();
                bail!("connection dropped while awaiting {agent}")
            }
            Ok(Ok(Err(e))) => {
                // The host (or the relay in its name) SENT an answer: a
                // word-lane failure means the room's word path failed; any
                // other refusal is an answer, and an answer proves the room
                // hears us — the streak resets either way, only the class
                // differs.
                let text = format!("{agent}: {e}");
                if is_word_lane_err(&text) {
                    self.note_word_fail();
                } else {
                    self.note_word_ok();
                }
                bail!("{text}")
            }
            Ok(Ok(Ok(result))) => {
                self.note_word_ok();
                Ok(result)
            }
        }
    }

    /// A word came back answered (a result, or a host's honest refusal that
    /// is not a word-lane failure): the room hears us — the streak resets.
    fn note_word_ok(&self) {
        self.word_fails.store(0, Ordering::Relaxed);
    }

    /// A word went unanswered (or the word path refused it): the streak
    /// climbs, the newest-failure stamp moves. `pub(crate)` because the
    /// lane router speaks the SAME fact from the door: an overflowed lane
    /// means this agent's words are stuck — requests that never reach a
    /// wire call must still count, or the watch stays blind to the exact
    /// wedge it exists for (the #85 lane sat full for 15+ minutes).
    pub(crate) fn note_word_fail(&self) {
        self.word_fails.fetch_add(1, Ordering::Relaxed);
        self.word_fail_at.store(crate::now_ms(), Ordering::Relaxed);
    }

    /// The word-lane watch's live verdict: enough consecutive unanswered
    /// words, newest inside the window, while the link still looks alive —
    /// the room stopped hearing us (the engine redials, wave 1454).
    #[must_use]
    pub fn word_lane_dead_now(&self) -> bool {
        word_lane_dead(
            self.word_fails.load(Ordering::Relaxed),
            self.word_fail_at.load(Ordering::Relaxed),
            crate::now_ms(),
        )
    }
}

/// The silence watch's verdict (the pure half): did the link go quiet
/// past the line? `now_ms - last_frame_ms >= FRAME_SILENCE` — three
/// keepalive pings went out and not one answering frame came back.
#[must_use]
fn frame_silence_dead(now_ms: u64, last_frame_ms: u64) -> bool {
    now_ms.saturating_sub(last_frame_ms) >= FRAME_SILENCE.as_millis() as u64
}

/// One name→address answer from the roster. Humans type names; the wire
/// speaks ids. An exact id passes through (the relay names a miss either
/// way); a UNIQUE name resolves to its host; a name that answers to
/// SEVERAL hosts is not an address — `Err` with honest words, never a
/// silent first-match ride (two consoles on one machine each spawn a
/// companion named `local`: `--dst local` must refuse, not pick).
/// Consumers that only need the send-only verdict (`delivery_refusal`,
/// `rescan_gate`) treat `Err` as "not proven — the wire judges".
pub fn resolve_target(roster: &[AgentInfo], agent: &str) -> Result<String, String> {
    if roster.iter().any(|a| a.id == agent) {
        return Ok(agent.to_string()); // already an id
    }
    let hits: Vec<&AgentInfo> = roster.iter().filter(|a| a.name == agent).collect();
    match hits.len() {
        0 => Ok(agent.to_string()), // let the relay say "no matching"
        1 => Ok(hits[0].id.clone()),
        _ => Err(format!(
            "'{agent}' names {} hosts — the name is ambiguous, pass the full agent id",
            hits.len()
        )),
    }
}

/// Route one decrypted frame: command results resolve their waiter, roster
/// changes update the shared roster, peer events land in the journal.
async fn handle_frame(
    msg: ServerMessage,
    cipher: &remote_agents_shared::Cipher,
    pending: &Pending,
    roster: &Arc<RwLock<Vec<AgentInfo>>>,
    events: &Arc<RwLock<VecDeque<crate::board::JournalLine>>>,
) {
    match msg {
        ServerMessage::CommandResult {
            request_id, result, ..
        } => {
            let reply: Reply =
                CommandResult::decrypt(&result, cipher).map_err(|e| format!("decrypt: {e}"));
            resolve(pending, &request_id, reply).await;
        }
        ServerMessage::CommandError {
            request_id, error, ..
        } => {
            // A refusal is news: the scan/peek loops retry silently, so the
            // only place an operator can learn WHY a host never finishes
            // scanning is here. The agent's own words, at debug — never a
            // secret (the wire carries this string unencrypted by design).
            tracing::debug!("drover: command {request_id} refused by the agent: {error}");
            resolve(pending, &request_id, Err(error)).await;
        }
        ServerMessage::AgentList { mut agents } => {
            // The room's word is FOREIGN truth (the §5 law on the roster,
            // wave 1291; the whole self-description in 1293): clean, don't
            // refuse — a peer's free strings render as spans somewhere
            // (the name on rows and foreign sections, hostname/os/arch/
            // version on the agent card both frontends read), so every one
            // of them passes the cleaner at this one border. The id is the
            // matching identity everywhere (lookups key by id), so it
            // passes untouched — its DISPLAY handles clean themselves at
            // the mouths (`row_name`, the card's id8).
            for a in &mut agents {
                normalize_identity(&mut *a);
            }
            *roster.write().await = agents;
        }
        ServerMessage::AgentJoined { mut agent } => {
            // The same intake law (wave 1291) on the join frame — clean
            // BEFORE the journal push and the roster insert, so every
            // downstream mouth (the joined/left rows, the sidebar, the
            // tree, the foreign needs-you section) reads the clean word.
            normalize_identity(&mut agent);
            // Orchestrator fleets tell the operator "who is here": a host you
            // can drive, or another peer (send-only) that just watches. But
            // the relay re-announces a peer's WHOLE info on every UpdateAgent
            // (roster self-description, wave 1287) — and an info refresh of
            // an id we already carry is not news: rowing "peer joined" for it
            // spammed F3 on every announce and lied about the event. A NEW id
            // joins loudly; a refresh updates the entry in place, silently
            // (a real rejoin after a leave still rows — the leave emptied the
            // slot first).
            let known = roster.read().await.iter().any(|a| a.id == agent.id);
            if known {
                let mut r = roster.write().await;
                if let Some(slot) = r.iter_mut().find(|a| a.id == agent.id) {
                    *slot = *agent;
                }
            } else {
                let what = if agent.accepts_commands {
                    "host joined"
                } else {
                    "peer joined"
                };
                push_event(events, Some(agent.name.clone()), what.into()).await;
                let mut r = roster.write().await;
                match r.iter_mut().find(|a| a.id == agent.id) {
                    // A racing frame inserted it while we were speaking —
                    // refresh, never duplicate.
                    Some(slot) => *slot = *agent,
                    None => r.push(*agent),
                }
            }
        }
        ServerMessage::AgentLeft { agent_id } => {
            // Journal rows read by humans: resolve the id to the host NAME
            // the operator sees in the roster (same rule as the task-event
            // arm below) — read it while the roster still knows the leaver,
            // then drop them from the roster. The honest fallback (the
            // roster already forgot the peer) rides the SHORT handle, the
            // same currency as `task <id8>` rows — a full uuid is not for
            // eyes (wave 814, finishing the 811 class).
            let name = roster
                .read()
                .await
                .iter()
                .find(|a| a.id == agent_id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| short(&crate::workflow::clean_line(&agent_id)));
            push_event(events, Some(name), "left".into()).await;
            roster.write().await.retain(|a| a.id != agent_id);
        }
        ServerMessage::Event { agent_id, event } => {
            let AgentEvent::TaskCompleted { task_id, status } = event;
            // Journal rows read by humans: resolve the id to the host NAME
            // the operator sees in the roster, not a uuid. The fallback
            // rides the SHORT handle — the same currency as the leaver row
            // (the 811/814 law, completed here in 1292: the task-event arm
            // was its last raw gap) — and passes the cleaner, since a
            // short slice of a hostile id is bytes to a span all the same.
            let name = roster
                .read()
                .await
                .iter()
                .find(|a| a.id == agent_id)
                .map(|a| a.name.clone())
                // Clean BEFORE the cut (the codec's order): a cut through a
                // split escape sequence would leave its remainder — strip
                // the bytes whole, then take the short handle.
                .unwrap_or_else(|| short(&crate::workflow::clean_line(&agent_id)));
            push_event(
                events,
                Some(name),
                format!("task {} → {status:?}", short(&task_id)),
            )
            .await;
        }
        ServerMessage::Pong => {}
        other => {
            tracing::debug!("drover: frame: {other:?}");
        }
    }
}

/// Resolve a pending waiter (if it still waits) with the given reply.
async fn resolve(pending: &Pending, request_id: &str, reply: Reply) {
    if let Some(tx) = pending.write().await.remove(request_id) {
        let _ = tx.send(reply);
    }
}

/// Fail every waiter (socket died).
async fn fail_all(pending: &Pending, why: &str) {
    let mut p = pending.write().await;
    for (_, tx) in p.drain() {
        let _ = tx.send(Err(why.to_string()));
    }
}

pub(crate) async fn push_event(
    events: &Arc<RwLock<VecDeque<crate::board::JournalLine>>>,
    agent: Option<String>,
    line: String,
) {
    let mut ev = events.write().await;
    // One tick can step several same-named workflows into the same
    // millisecond — each real event gets a free identity (board::distinct_t),
    // or the merge would speak one row where several happened.
    let t = crate::board::distinct_t(ev.iter(), agent.as_deref(), &line, crate::now_ms());
    ev.push_front(crate::board::JournalLine { t, agent, line });
    ev.truncate(JOURNAL_WINDOW);
}

/// Dial and authenticate; returns the stream + session id. The
/// handshake leg is bounded by [`DIAL_TIMEOUT`] — the auth await below
/// keeps its own shorter deadline.
async fn dial_auth(
    url: &str,
    auth_bytes: Vec<u8>,
    token: &str,
) -> std::result::Result<(WebSocketStream<MaybeTlsStream<TcpStream>>, String), DialErr> {
    let request = ws_request(url, token).map_err(DialErr::Other)?;
    let handshake = tokio_tungstenite::connect_async(request);
    let (ws, _) = timeout(DIAL_TIMEOUT, handshake)
        .await
        .map_err(|_| {
            DialErr::Other(anyhow::anyhow!(
                "relay dial timed out after {DIAL_TIMEOUT:?}"
            ))
        })?
        .map_err(|e| DialErr::Other(anyhow::anyhow!("{e}")))?;
    let (mut write, mut read) = ws.split();
    write
        .send(Message::Binary(auth_bytes))
        .await
        .map_err(|e| DialErr::Other(anyhow::anyhow!("{e}")))?;

    // Await AuthOk/AuthFailed with a deadline.
    let verdict = timeout(Duration::from_secs(10), async {
        loop {
            match read.next().await {
                Some(Ok(Message::Binary(bytes))) => {
                    match ServerMessage::from_proto_bytes(&bytes) {
                        Ok(ServerMessage::AuthOk { session_id }) => return Ok(session_id),
                        Ok(ServerMessage::AuthFailed { reason }) => {
                            return Err(DialErr::Auth(format!("Auth failed: {reason}")))
                        }
                        _ => continue, // ignore pre-auth frames (e.g. roster noise)
                    }
                }
                Some(Ok(_)) => continue,
                Some(Err(e)) => return Err(DialErr::Other(anyhow::anyhow!("{e}"))),
                None => return Err(DialErr::Other(anyhow::anyhow!("relay closed before auth"))),
            }
        }
    })
    .await
    .map_err(|_| DialErr::Other(anyhow::anyhow!("auth timeout")))?;

    let stream = write
        .reunite(read)
        .map_err(|e| DialErr::Other(anyhow::anyhow!("{e}")))?;
    Ok((stream, verdict?))
}

/// Build the WS upgrade request with the token in the Authorization header
/// (out of the URL → out of proxy logs). Mirrors remote-agent's private helper.
fn ws_request(url: &str, token: &str) -> Result<tokio_tungstenite::tungstenite::http::Request<()>> {
    let mut req = url.into_client_request().context("invalid relay URL")?;
    if !token.is_empty() {
        req.headers_mut().insert(
            "authorization",
            format!("Bearer {token}")
                .parse()
                .context("room token contains characters invalid in a header")?,
        );
    }
    Ok(req)
}

fn short(s: &str) -> String {
    s.chars().take(8).collect()
}

/// The roster's whole self-description lands clean (wave 1293, the law
/// over the whole card): every free string a peer announces renders as a
/// span somewhere — the name on rows and foreign sections (1291), the
/// hostname/os/arch/version on the agent card that both frontends read —
/// so all of them pass [`crate::workflow::clean_line`] at this one wire
/// border and every downstream mouth is safe. The id stays raw: it is
/// the matching identity; its display handles clean themselves at their
/// mouths ([`crate::workflow::row_name`], the card's id8). A drover peer
/// can't announce a dirty one of these anymore (the boot refuses the
/// identity), so for honest rooms this costs nothing — it is the hostile
/// or legacy peer the border exists for.
fn normalize_identity(a: &mut AgentInfo) {
    a.name = crate::workflow::clean_line(&a.name);
    a.hostname = crate::workflow::clean_line(&a.hostname);
    a.os = crate::workflow::clean_line(&a.os);
    a.arch = crate::workflow::clean_line(&a.arch);
    a.version = crate::workflow::clean_line(&a.version);
}

/// Dial failures that distinguish "wrong token" from "transport trouble".
enum DialErr {
    Auth(String),
    Other(anyhow::Error),
}

#[cfg(test)]
mod tests {
    use super::{handle_frame, push_event};
    use crate::board::JournalLine;
    use remote_agents_shared::{AgentEvent, TaskStatus};
    use std::collections::{HashMap, VecDeque};
    use std::sync::Arc;
    use tokio::sync::RwLock;

    fn agent(id: &str, name: &str) -> super::AgentInfo {
        super::AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.1.52".into(),
            autonomous: true,
            accepts_commands: true,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        }
    }

    type Roster = Arc<RwLock<Vec<super::AgentInfo>>>;
    type Events = Arc<RwLock<VecDeque<JournalLine>>>;

    fn frame_ctx() -> (Roster, Events) {
        (
            Arc::new(RwLock::new(Vec::new())),
            Arc::new(RwLock::new(VecDeque::new())),
        )
    }

    async fn rows(events: &Events) -> Vec<(Option<String>, String)> {
        events
            .read()
            .await
            .iter()
            .map(|e| (e.agent.clone(), e.line.clone()))
            .collect()
    }

    // === addressing: the roster answers, never a silent first-match ======

    /// Two hosts answering to one name make the name unusable: `--dst local`
    /// with two consoles' companions must REFUSE with honest words, never
    /// ride the first match (the old `find(name == agent)` picked the first
    /// roster row and sent the work to whoever joined earlier). An exact id
    /// and a unique name keep their old paths, an unknown keeps the relay's
    /// honest miss.
    #[test]
    fn a_duplicated_name_is_not_an_address_never_the_first_match() {
        let roster = vec![
            agent("uuid-a", "drover"),
            agent("uuid-local-1", "local"),
            agent("uuid-local-2", "local"),
            agent("uuid-kkk", "kkk"),
        ];
        // An exact id passes through untouched.
        assert_eq!(
            super::resolve_target(&roster, "uuid-local-2").unwrap(),
            "uuid-local-2"
        );
        // A unique name resolves to its own host.
        assert_eq!(super::resolve_target(&roster, "kkk").unwrap(), "uuid-kkk");
        // An unknown passes through (the relay names the miss).
        assert_eq!(super::resolve_target(&roster, "ghost").unwrap(), "ghost");
        // A duplicated name is not an address: the words name the count and
        // the fix — never a uuid of "whichever joined first".
        let e = super::resolve_target(&roster, "local").unwrap_err();
        assert!(
            e.contains("local") && e.contains("2 hosts") && e.contains("ambiguous"),
            "names the ambiguity: {e}"
        );
        assert!(!e.contains("uuid"), "no silent first-match id rides: {e}");
    }

    // === the journal's identity: real events never share a dedup key ======

    /// One engine tick steps EVERY armed workflow: two same-named gates park
    /// with the same `(agent, line)` inside one millisecond, and the journal's
    /// dedup key is `(t, agent, line)` — the old code stamped both with the
    /// same `now_ms()`, so the merge spoke ONE park where the store held two
    /// (live find of the 1175 pass: the header said `!! 2 needs you`, F3 said
    /// one). Each real event gets a free identity; the re-delivered window
    /// still dedupes, because the stepped stamp is baked into the object.
    #[tokio::test]
    async fn two_real_events_in_one_millisecond_are_two_rows() {
        let (_roster, events) = frame_ctx();
        let line =
            "workflow amb1175 parked at gate: no sources — the join is vacuously met: approve to dispatch";
        // Tight loop: all pushes land inside one clock millisecond (the
        // engine-tick shape), so the old same-stamp code collapsed them.
        for _ in 0..8 {
            push_event(&events, None, line.to_string()).await;
        }
        let win = events.read().await.clone();
        let win_v: Vec<JournalLine> = win.iter().cloned().collect();
        let merged = crate::board::merge_journal(&[], &win_v, 400);
        assert_eq!(
            merged.len(),
            8,
            "eight real parks are eight rows: {:?}",
            win.iter().map(|e| e.t).collect::<Vec<_>>()
        );
        // Newest first, and NO two rows share an identity: the second park
        // sorts after the first — the real order.
        let ts: Vec<u64> = win.iter().map(|e| e.t).collect();
        for pair in ts.windows(2) {
            assert!(pair[0] > pair[1], "strictly newer: {ts:?}");
        }
    }

    /// The journal speaks names (wave 811): the LEFT row resolves the
    /// leaver's id to the roster NAME — the operator reads and filters F3
    /// by host name, not by a raw uuid. Old code pushed the uuid verbatim.
    #[tokio::test]
    async fn left_row_names_the_host_not_the_uuid() {
        let (roster, events) = frame_ctx();
        *roster.write().await = vec![agent("uuid-kkk", "kkk")];
        let cipher = remote_agents_shared::Cipher::for_transport("tok", None);
        let pending = Arc::new(RwLock::new(HashMap::new()));
        handle_frame(
            super::ServerMessage::AgentLeft {
                agent_id: "uuid-kkk".into(),
            },
            &cipher,
            &pending,
            &roster,
            &events,
        )
        .await;
        let got = rows(&events).await;
        assert_eq!(got, vec![(Some("kkk".into()), "left".into())]);
        // The leave itself still works: the peer is gone from the roster.
        assert!(roster.read().await.is_empty());
    }

    /// The roster already forgot the peer (a list refresh raced the leave):
    /// the row stays honest — the SHORT handle, not a made-up name (the id8
    /// currency of `task <id8>` rows; a full uuid is not for eyes, wave
    /// 814). Same fallback rule as the task-event arm; the rest of the
    /// roster is untouched.
    #[tokio::test]
    async fn left_of_unknown_peer_is_honest_about_the_id() {
        let (roster, events) = frame_ctx();
        *roster.write().await = vec![agent("uuid-here", "here")];
        let cipher = remote_agents_shared::Cipher::for_transport("tok", None);
        let pending = Arc::new(RwLock::new(HashMap::new()));
        handle_frame(
            super::ServerMessage::AgentLeft {
                agent_id: "49b85d74-abcd-ef01-2345-6789abcdef01".into(),
            },
            &cipher,
            &pending,
            &roster,
            &events,
        )
        .await;
        let got = rows(&events).await;
        assert_eq!(got, vec![(Some("49b85d74".into()), "left".into())]);
        assert_eq!(roster.read().await.len(), 1);
    }

    /// Family guard, end to end through the REAL frame handler: join →
    /// task event → left — every human row carries the roster NAME. If any
    /// arm regresses to raw uuids, this catches the whole class.
    #[tokio::test]
    async fn roster_event_family_speaks_names_not_uuids() {
        let (roster, events) = frame_ctx();
        let cipher = remote_agents_shared::Cipher::for_transport("tok", None);
        let pending = Arc::new(RwLock::new(HashMap::new()));
        handle_frame(
            super::ServerMessage::AgentJoined {
                agent: Box::new(agent("uuid-kkk", "kkk")),
            },
            &cipher,
            &pending,
            &roster,
            &events,
        )
        .await;
        handle_frame(
            super::ServerMessage::Event {
                agent_id: "uuid-kkk".into(),
                event: AgentEvent::TaskCompleted {
                    task_id: "abcdef12-rest".into(),
                    status: TaskStatus::Done,
                },
            },
            &cipher,
            &pending,
            &roster,
            &events,
        )
        .await;
        handle_frame(
            super::ServerMessage::AgentLeft {
                agent_id: "uuid-kkk".into(),
            },
            &cipher,
            &pending,
            &roster,
            &events,
        )
        .await;
        let got = rows(&events).await;
        // Newest first (push_front): left, task, join.
        assert_eq!(
            got,
            vec![
                (Some("kkk".into()), "left".into()),
                (Some("kkk".into()), "task abcdef12 → Done".into()),
                (Some("kkk".into()), "host joined".into()),
            ]
        );
        // No row anywhere carries the raw uuid.
        assert!(
            got.iter()
                .all(|(agent, _)| agent.as_deref() != Some("uuid-kkk")),
            "a raw uuid leaked into the journal: {got:?}"
        );
        assert!(roster.read().await.is_empty());
    }

    #[test]
    fn ws_request_puts_token_in_header_not_url() {
        let req = super::ws_request("wss://relay.example/ws/room/dev", "tok-123").unwrap();
        assert_eq!(
            req.headers().get("authorization").unwrap(),
            "Bearer tok-123"
        );
        let req_plain = super::ws_request("wss://relay.example/ws/room/dev", "").unwrap();
        assert!(req_plain.headers().get("authorization").is_none());
    }

    /// A send-only console peer (the 1287 announcer's shape).
    fn console(id: &str, name: &str) -> super::AgentInfo {
        let mut a = agent(id, name);
        a.accepts_commands = false;
        a
    }

    /// An info refresh of a peer we already carry is NOT a join row: the
    /// relay re-announces the whole AgentInfo on every UpdateAgent (the
    /// 1287 announce) — the roster entry refreshes in place, F3 stays
    /// quiet. Without this, every needs-you announce spammed "peer
    /// joined" into both consoles' journals and lied about the event.
    #[tokio::test]
    async fn an_info_refresh_is_not_a_join_row() {
        let (roster, events) = frame_ctx();
        let cipher = remote_agents_shared::Cipher::for_transport("tok", None);
        let pending = Arc::new(RwLock::new(HashMap::new()));
        handle_frame(
            super::ServerMessage::AgentJoined {
                agent: Box::new(console("uuid-a", "drover-a")),
            },
            &cipher,
            &pending,
            &roster,
            &events,
        )
        .await;
        // The refresh: same id, new tags (the announce rode).
        let mut refreshed = console("uuid-a", "drover-a");
        refreshed.tags = vec!["drover:needs-you=1".into(), "orchestrator".into()];
        handle_frame(
            super::ServerMessage::AgentJoined {
                agent: Box::new(refreshed),
            },
            &cipher,
            &pending,
            &roster,
            &events,
        )
        .await;
        let got = rows(&events).await;
        assert_eq!(
            got,
            vec![(Some("drover-a".into()), "peer joined".into())],
            "one join row, the refresh silent: {got:?}"
        );
        // The roster carries the REFRESHED info (tags moved).
        let tags = roster.read().await[0].tags.clone();
        assert_eq!(tags, vec!["drover:needs-you=1", "orchestrator"]);
    }

    /// A rejoin after a leave is still news: the leave emptied the slot,
    /// so the join rows loudly again (the 907 flip signal survives).
    #[tokio::test]
    async fn a_rejoin_after_a_leave_rows_loudly_again() {
        let (roster, events) = frame_ctx();
        let cipher = remote_agents_shared::Cipher::for_transport("tok", None);
        let pending = Arc::new(RwLock::new(HashMap::new()));
        for frame in [
            super::ServerMessage::AgentJoined {
                agent: Box::new(console("uuid-a", "drover-a")),
            },
            super::ServerMessage::AgentLeft {
                agent_id: "uuid-a".into(),
            },
            super::ServerMessage::AgentJoined {
                agent: Box::new(console("uuid-a", "drover-a")),
            },
        ] {
            handle_frame(frame, &cipher, &pending, &roster, &events).await;
        }
        let got = rows(&events).await;
        assert_eq!(
            got,
            vec![
                (Some("drover-a".into()), "peer joined".into()),
                (Some("drover-a".into()), "left".into()),
                (Some("drover-a".into()), "peer joined".into()),
            ],
            "leave+rejoin both speak: {got:?}"
        );
        assert_eq!(roster.read().await.len(), 1, "no duplicate entry");
    }

    // === the roster's identity border (1291): foreign truth is cleaned ====

    /// The room's word is FOREIGN truth — clean, don't refuse (the spine's
    /// split, wave 1291): a join frame carrying control bytes in the name
    /// must not ride them into the roster (the sidebar/tree rows, the
    /// foreign section, the header shout all render it) nor into the
    /// journal's joined row. ANSI goes whole, whitespace controls fold,
    /// the escape family drops — [`crate::workflow::clean_line`].
    #[tokio::test]
    async fn a_hostile_join_name_lands_clean_everywhere() {
        let (roster, events) = frame_ctx();
        let cipher = remote_agents_shared::Cipher::for_transport("tok", None);
        let pending = Arc::new(RwLock::new(HashMap::new()));
        let mut hostile = console("uuid-b", "\u{1b}[31mred\u{1b}[0m\tpeer");
        // The whole self-description rides the same law (1293): the card's
        // host/os/arch/version lines render on every console too.
        hostile.hostname = "\u{1b}[31mred-h\u{7}".into();
        hostile.os = "lin\u{b}ux".into();
        hostile.arch = "x86_64\u{1b}[0m".into();
        hostile.version = "0.3.1\tdev".into();
        handle_frame(
            super::ServerMessage::AgentJoined {
                agent: Box::new(hostile),
            },
            &cipher,
            &pending,
            &roster,
            &events,
        )
        .await;
        let r = roster.read().await;
        assert_eq!(r[0].name, "red peer", "the roster row is clean");
        assert_eq!(
            r[0].hostname, "red-h",
            "the host word is clean (BEL drops, not folds)"
        );
        assert_eq!(r[0].os, "lin ux", "the os word is clean");
        assert_eq!(
            r[0].arch, "x86_64",
            "the arch word is clean (ANSI goes whole)"
        );
        assert_eq!(r[0].version, "0.3.1 dev", "the version word is clean");
        assert_eq!(
            rows(&events).await,
            vec![(Some("red peer".into()), "peer joined".into())],
            "the joined row reads the clean word"
        );
    }

    /// The same law on the roster's OTHER intake: `AgentList` replaces the
    /// whole table on bootstrap/reconnect, bypassing the join frame — a
    /// dirty name riding the bootstrap would land raw otherwise.
    #[tokio::test]
    async fn the_bootstrap_roster_lands_clean() {
        let (roster, events) = frame_ctx();
        let cipher = remote_agents_shared::Cipher::for_transport("tok", None);
        let pending = Arc::new(RwLock::new(HashMap::new()));
        handle_frame(
            super::ServerMessage::AgentList {
                agents: vec![
                    agent("uuid-a", "ok host"),
                    console("uuid-b", "ev\u{9b}il\u{7}\tpeer"),
                ],
            },
            &cipher,
            &pending,
            &roster,
            &events,
        )
        .await;
        let r = roster.read().await;
        assert_eq!(r[0].name, "ok host", "a clean name passes untouched");
        assert_eq!(r[1].name, "evil peer", "the bootstrap name is clean");
        // Bootstrap is silent: no join rows rode either.
        assert!(rows(&events).await.is_empty());
    }

    /// The re-hearing cadence (wave 1456): the roster refreshes on the
    /// ping's beat, never sooner — and a broken stamp (zero from boot,
    /// skewed clock) can never silence it.
    #[test]
    fn the_roster_rehears_on_every_ping_not_sooner() {
        let now = 1_000_000;
        assert!(
            !super::roster_rehear_due(now, now + super::ROSTER_REHEAR_MS - 1),
            "a heartbeat before the cadence is not a hearing"
        );
        assert!(
            super::roster_rehear_due(now, now + super::ROSTER_REHEAR_MS),
            "the ping's beat is the hearing"
        );
    }

    #[test]
    fn a_broken_stamp_never_blocks_a_hearing() {
        assert!(
            super::roster_rehear_due(0, super::ROSTER_REHEAR_MS),
            "a fresh peer's zero stamp is due on the first beat"
        );
        assert!(
            super::roster_rehear_due(u64::MAX, 5_000),
            "clock skew cannot silence the roster forever (saturating)"
        );
    }

    /// The task-event row's unknown-agent fallback rides the SHORT handle
    /// (the 811/814 law's last raw gap, closed 1292): the leaver row said
    /// `short`, this arm said the FULL id verbatim. The word is cleaned
    /// BEFORE the cut (the codec's order — a cut through a split escape
    /// would leave a remainder), so the slice carries no bytes. A KNOWN
    /// agent keeps its roster name.
    #[tokio::test]
    async fn the_task_event_fallback_is_short_and_clean() {
        let (roster, events) = frame_ctx();
        let cipher = remote_agents_shared::Cipher::for_transport("tok", None);
        let pending = Arc::new(RwLock::new(HashMap::new()));
        for agent_id in ["ghost-uuid-1234", "\u{1b}[31mred-1234"] {
            handle_frame(
                super::ServerMessage::Event {
                    agent_id: agent_id.into(),
                    event: AgentEvent::TaskCompleted {
                        task_id: "task-uuid".into(),
                        status: TaskStatus::Done,
                    },
                },
                &cipher,
                &pending,
                &roster,
                &events,
            )
            .await;
        }
        let got = rows(&events).await;
        assert_eq!(
            got,
            vec![
                (Some("red-1234".into()), "task task-uui → Done".into()),
                (Some("ghost-uu".into()), "task task-uui → Done".into()),
            ],
            "short handles only, no escape rides (newest first): {got:?}"
        );
    }

    /// P2 #9 добор: the peer's journal window holds 200 events and keeps the
    /// NEWEST ones (`push_front` + truncate) — publish surfaces all of them,
    /// so the F3 journal shows the whole window, not a 40-line slice.
    #[tokio::test]
    async fn journal_window_keeps_the_newest_200() {
        let ev = Arc::new(RwLock::new(VecDeque::new()));
        for i in 0..210 {
            push_event(&ev, Some(format!("h{i}")), format!("event {i}")).await;
        }
        let peer_events = {
            let e = ev.read().await;
            e.iter()
                .take(super::JOURNAL_WINDOW)
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(peer_events.len(), super::JOURNAL_WINDOW);
        // Newest first: event 209 (the last pushed) leads; event 9 (the
        // 200th from the top) is the oldest kept — 0..9 dropped.
        assert_eq!(peer_events[0].line, "event 209");
        assert_eq!(peer_events[199].line, "event 10");
    }

    // === the silence watch (1436, #57): pong-silence is the dead-link fact

    /// The line rides the keepalive arithmetic, not a wish: three pings
    /// at the keepalive interval with not one answering frame = the
    /// honest dead-link verdict. Change one constant, this pin breaks.
    #[test]
    fn three_unanswered_pings_are_the_silence_line() {
        assert_eq!(
            super::FRAME_SILENCE.as_secs(),
            3 * super::PING_INTERVAL.as_secs()
        );
    }

    /// A fresh link never words; just-under stays inside (two pings may
    /// still be in flight); at the line it is dead; one answering frame
    /// resets the clock. The 1435 blackhole lived exactly at and past
    /// the line — hours of ESTAB silence.
    #[test]
    fn silence_fires_only_past_the_line_and_a_frame_re_arms() {
        let connected_at = 1_000;
        assert!(!super::frame_silence_dead(1_000, connected_at));
        assert!(!super::frame_silence_dead(1_000 + 89_999, connected_at));
        assert!(super::frame_silence_dead(1_000 + 90_000, connected_at));
        assert!(super::frame_silence_dead(1_000 + 5_400_000, connected_at));
        // A frame landed: the clock resets, the watch stays silent.
        assert!(!super::frame_silence_dead(1_000 + 90_000, 1_000 + 90_000));
    }

    /// The dial bound rides the watch's arithmetic, not a wish: a hanging
    /// handshake must fail into the OFFLINE word (the dial returns before
    /// the breath line), never word the breath watch mid-dial. This is
    /// the 104/105 family's last unbounded wire call, closed.
    #[test]
    fn the_dial_bound_sits_under_the_breath_line() {
        assert!(
            (super::DIAL_TIMEOUT.as_millis() as u64) < crate::engine::TICK_STALL_AFTER_MS,
            "the offline word speaks first: {:?} vs breath {}",
            super::DIAL_TIMEOUT,
            crate::engine::TICK_STALL_AFTER_MS
        );
    }

    /// The word-lane classifier names the shapes that mean the room's word
    /// path failed — and refuses the shapes that are ANSWERS (a host's
    /// honest refusal proves the room hears us; the 896/1031 family's
    /// not-found words must never read as wire death).
    #[test]
    fn the_word_lane_classifier_names_transport_shapes_only() {
        for dead in [
            "no reply from local within 60s",
            "relay writer is gone",
            "send to 5e70 failed",
            "local: too many pending requests",
        ] {
            assert!(
                super::is_word_lane_err(dead),
                "{dead:?} is a word-lane failure"
            );
        }
        for answer in [
            "local: no autonomous task '89c7'",
            "local: drover is send-only (it runs nothing)",
            "store unusable — the verb refuses",
        ] {
            assert!(
                !super::is_word_lane_err(answer),
                "{answer:?} is an answer, not wire death"
            );
        }
    }

    /// The verdict's arithmetic (the #85 live incident's shape): three
    /// consecutive unanswered words inside the window are death — one
    /// success in between resets the streak (the room heard us); failures
    /// older than the window with nothing newer are history, not news.
    #[test]
    fn the_word_lane_verdict_needs_three_fresh_failures_and_a_success_heals() {
        let now = 1_000_000;
        // Two failures: not yet — one more bad word could still be a fluke.
        assert!(!super::word_lane_dead(2, now, now));
        // Three inside the window: dead.
        assert!(super::word_lane_dead(3, now - 5_000, now));
        // A success reset the streak: alive again.
        assert!(!super::word_lane_dead(0, now - 5_000, now));
        // The failures aged out of the window (nothing NEW failed for
        // ten minutes — the words went quiet, quiet is not death).
        assert!(!super::word_lane_dead(3, now - 601_000, now));
        // Exactly at the window's edge: still news.
        assert!(super::word_lane_dead(3, now - 600_000, now));
    }

    /// The watch must be able to FIRE on this machine's real cadence: the
    /// auto-scan stamps a success every ~60 s in a healthy room, so the
    /// streak can only reach three when even those words die — and the
    /// redial then costs seconds, far under the window it defends (the
    /// window's const sits above three scan cadences by declaration).
    #[test]
    fn the_word_lane_watch_never_fires_on_a_healthy_rooms_cadence() {
        // A healthy room: successes every 60 s keep the streak at zero.
        assert!(!super::word_lane_dead(0, 1, 2));
    }
}
