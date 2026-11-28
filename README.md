# Drover

**The fleet workflow orchestrator** for [remote-agents](https://github.com/47-ronn/remote-agents-mcp) — a console (TUI) control tower that drives the machines of your fleet through *synchronized workflows*: fork-join over autonomous AI tasks, verify-and-loop contracts, and human gates.

> *A drover moves the herd. The herd is your `remote-agent` hosts; the drover is the one that plans where it goes.*

```
┌──────────────┐   wss:// (E2E-encrypted, same relay rooms)   ┌──────────────┐
│    drover    │◀───────────────────────────────────────────▶│  remote-agent│
│  orchestrator│                  commands                    │    hosts     │
│  TUI console  │◀───────────────────────────────────────────▶│  (unchanged) │ )
│              │           task status + results              │              │
└──────────────┘                                             └──────────────┘
```

`remote-agents-mcp` is the transport (relay rooms, E2E crypto, UDP/QUIC data channels). `drover` is the **workflow layer** that was missing: it joins the room as another peer — speaking the same wire protocol (`remote-agents-shared`) — and orchestrates the *autonomous AI tasks* already running on every host.

## What it adds on top of a fleet

- **Workflows (chains v2)** — "when these tasks finish, dispatch this prompt there":
  - **multi-source join**: arm on N source tasks with `all` or `any` semantics (fork-join),
  - **verify-and-loop**: after the follow-up finishes, run a verify command on a host; a failing verify re-dispatches up to `max_iterations` (bounded by design, like a CI pipeline — no runaway agent loops),
  - **human gate**: park the workflow at `NEEDS YOU` until a human approves (from the console, or `drover approve <id>`),
  - **named endings**: every workflow ends in exactly one of `done`, `no-op`, `blocked`, `failed`, `exhausted`, `stalled`, `cancelled` — no zombie states.
- **The board** — one screen showing every host, every workflow, and *who holds the next step* (a source, the destination runner, the verify command, or you).
- **Persistence** — workflows live in SQLite (`~/.local/share/drover/workflows.db`); restart drover and running workflows continue, parked ones stay parked.

Drover is a **send-only peer** (`accepts_commands: false`): it is visible in the room and dispatches work, but never executes commands from other peers. Hosts can't drive the orchestrator.

## Install

```bash
git clone https://github.com/47-ronn/drover && cd drover
cargo build --release          # → target/release/drover
```

## Usage

```bash
# Connect to the same room your fleet is in and open the console:
drover --relay wss://relay.example:8080 --room dev --token <secret>

# Headless (just the engine — daemon-style):
drover --headless --room dev --token <secret>

# Arm a workflow: when tasks t1 (on web-1) AND t2 (on web-2) finish,
# dispatch a prompt to web-1, then verify with `cargo test`, up to 3 rounds,
# but only after I approve:
drover arm \
  --name release-checks \
  --src web-1:t1 --src web-2:t2 --join all \
  --dst web-1 \
  --prompt "bump the version and commit" \
  --verify-on web-1 --verify "cargo test --workspace" \
  --max-iter 3 \
  --gate

drover list          # workflows + states
drover approve <id>  # release a parked (gated) workflow
drover cancel <id>   # end a workflow
drover dump          # everything as JSON (for scripts)
```

Inside the console: `j/k` select, `y` approve the selected `NEEDS YOU` workflow, `x` cancel, `r` force a tick, `q` quit.

## How a workflow runs

```
armed ──(sources joined)──▶ [needs_human ──(approve)──▶ approved]
                                  │                        │
                                  └──────▶ fired ◀─────────┘
        fired = follow-up dispatched on dst host; polls its task
   fired ──(dst done)──▶ verifying ──(verify cmd exit 0)──▶ ended: done
   fired ──(dst failed, no verify)──────────────────────▶ ended: failed
   verifying ──(exit ≠ 0, iters < max)──▶ fired (next iteration)
   verifying ──(exit ≠ 0, iters = max)──▶ ended: exhausted
```

## Workspace layout

| Crate | Purpose |
| --- | --- |
| `crates/drover-core` | The engine: relay peer (wire protocol), workflow state machine, SQLite store, board model |
| `crates/drover-tui` | The `drover` binary: ratatui console + CLI subcommands |

## Relation to remote-agents

`drover` *links* the [`remote-agents-shared`](https://github.com/47-ronn/remote-agents-mcp/tree/main/crates/shared) crate — the wire protocol and E2E crypto — and depends on the `remote-agent` hosts only through the room: it dispatches `TaskDispatch`, polls `TaskGet`, and runs verification `Exec` commands. No fork of the agent, no MCP in the path.

## License

MIT