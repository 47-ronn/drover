# Recursive waves — autonomous iteration on drover

One wave = one prompt run = one small, coherent theme taken to green tests and a
live E2E, then committed. Waves chain back-to-back: the next starts when the
previous process exits.

```
scripts/waves/loop.sh &          # supervisor: wave → 10 s → wave → …
scripts/waves/stop.sh            # current wave finishes, loop exits
scripts/waves/view.sh            # what is happening right now
scripts/waves/view.sh -a         # attach to the live window (ctrl-b d leaves)
tmux -L wave attach -t wave      # same, manually (dedicated socket: survives E2E)
DROVER_TOKEN=… scripts/waves/console.sh   # the operator's console boot (the token from the env only)
cat /tmp/drover-waves.status     # #wave, rc, seconds, commit, dirty count
tail -f /tmp/drover-wave.log     # full transcript
```

`loop.sh` keeps one supervisor alive and stops itself on six failed waves in a
row; `wave.sh` keeps a `flock`, parks leftovers of a killed wave in a
`wave-leftover-*` stash, and kills the agent at its budget (14 min by default —
waves are sized for that, not for 30).

## Surviving reboots (systemd user unit)

A reboot kills the standalone loop AND wipes /tmp (log, status, session id).
The waves now run as a systemd user unit, which starts at boot and restarts
on any crash:

```
mkdir -p ~/.config/systemd/user
cp scripts/waves/drover-waves.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now drover-waves.service
loginctl enable-linger "$USER"     # user units start at BOOT, not at login
```

The unit points `DROVER_WAVE_SESSION_FILE` at `~/.local/state/drover/`
wave-session.id — the persistent session survives reboots (copy an existing
id there when migrating). `stop.sh` stops the unit the same way it stops a
standalone loop: the running wave finishes first (TimeoutStopSec=1800).
`scripts/waves/stop.sh` is the single stop verb for both worlds.

## Configuration (env)

| var | default | meaning |
|---|---|---|
| `DROVER_WAVE_PROMPT` | `<repo>/docs/prompt.md` | the iteration prompt (gitignored: it carries the room token) |
| `DROVER_WAVE_MODEL` | `openrouter/~deepseek/deepseek-v4-flash-latest` | model for the wave agent — pin it, a free default runs out and every wave fails in 3 s |
| `DROVER_WAVE_MAX_SECONDS` | `840` | per-wave budget; the runner kills the agent after it |
| `DROVER_WAVE_GAP` | `10` | pause between waves |
| `DROVER_WAVES_MAX` | `0` | stop after N waves (0 = forever) |
| `DROVER_WAVE_LOG` | `/tmp/drover-wave.log` | transcript |

Timer mode instead of the loop (not both):

```cron
*/15 * * * * /path/to/repo/scripts/waves/wave.sh
```

## Why the prompt is not in the repo

`docs/` is gitignored: it holds `prompt.md` (the room token and machine paths
live there) plus the personal journal (`plan.md`, `BACKLOG.md`). What belongs in
git is the machinery — these scripts — and `prompt.template.md`, the sanitized
skeleton you copy to `docs/prompt.md` and fill in.

## Why the prompt is READ, not pasted into argv

`wave.sh` starts `opencode run --standalone --model M -- "Read <prompt> and
execute it…"`. Two problems disappear with that:

- **The room token stays out of `ps`.** A full prompt on the command line put it
  in every process listing on the machine.
- **No more self-kill by pattern.** The prompt text mentions drover/opencode/
  wave; with it in argv, any `pkill -f <word>` matched the agent's own process.
  Waves 6 and 11 died exactly that way ("received SIGTERM again during
  shutdown").

`--standalone` gives each wave a private server. Without it, `opencode run`
attaches to the background service of whatever TUI is open — closing that TUI
SIGTERMs the running wave.

## Hard rules the wave agent must follow (encoded in the prompt)

- **Never kill by pattern.** `pkill -f opencode`, `killall`, `pkill -f drover`
  match the agent's own process: wave 6 killed itself exactly like that. Kill
  only a PID you started.
- **Commit before the budget ends.** A timeout with uncommitted work leaves a
  dirty tree; the next wave stashes it and the context is lost.
- **A UI feature is not done without a live run** in tmux on the real room.
- **The tree ends green or not at all:** fmt + clippy `-D warnings` + tests, or
  revert and record `BLOCKED` in the journal.
