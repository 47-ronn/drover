#!/usr/bin/env bash
# One wave = one prompt run. Safe from cron or the supervisor: flock prevents
# overlaps, a dirty tree is parked in a named stash instead of stalling, and a
# hung agent is killed by the timeout.
#
#   RECIPE: the agent reads $DROVER_WAVE_PROMPT (default: docs/prompt.md in the
#   repo — gitignored, it carries the room token), picks ONE theme, and must
#   leave the tree green (fmt + clippy + tests + a live E2E) or revert and
#   record BLOCKED in the journal.
set -uo pipefail

# SELF-MODIFICATION GUARD (found live in wave 24): bash reads a script
# incrementally, but waves EVOLVE this runner mid-flight — the wave's agent
# commits runner changes while its own runner process is still executing the
# file. The running instance then reads NEW bytes at OLD offsets and executes
# garbage ("by: command not found" at line 70 — that word sits in a comment
# right above it; wave-start markers vanished; the status file recorded a
# lying rc). Snapshot the script to a private temp file and re-exec THAT: the
# snapshot's bytes cannot shift under the reader's feet.
if [ -z "${DROVER_WAVE_SNAPSHOT:-}" ]; then
  SNAP="$(mktemp "${TMPDIR:-/tmp}/drover-wave-snap.XXXXXXXX")"
  cp -- "$0" "$SNAP" || exit 1
  # Across the exec, $0 becomes the snapshot — carry the real locations.
  export DROVER_WAVE_SNAPSHOT="$SNAP"
  export DROVER_WAVE_SELF_DIR="$(cd "$(dirname "$0")" && pwd)"
  exec bash "$SNAP" "$@"
fi
SCRIPT_DIR="${DROVER_WAVE_SELF_DIR:-$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)}"
trap 'rm -f "$DROVER_WAVE_SNAPSHOT"' EXIT
REPO=$(cd "$SCRIPT_DIR/../.." && pwd)
PROMPT="${DROVER_WAVE_PROMPT:-$REPO/docs/prompt.md}"
LOG="${DROVER_WAVE_LOG:-/tmp/drover-wave.log}"
LOCK="${DROVER_WAVE_LOCK:-/tmp/drover-wave.lock}"
MAX_SECONDS="${DROVER_WAVE_MAX_SECONDS:-840}"   # 14 min with a 15-min cadence
# Pin the model: a default that burns its free quota makes every wave fail in
# 3 seconds (seen live). Override with DROVER_WAVE_MODEL. The current pick is
# the owner's opencode session model (glm-5.3-flash).
MODEL="${DROVER_WAVE_MODEL:-zai-coding-plan/glm-5.3-flash}"
# sqlite3 on this box is the ANDROID SDK build — /usr/bin/sqlite3 does not
# exist. Resolve it with the INHERITED path BEFORE we narrow PATH for the
# opencode binary, or the context check reports 0 forever (that was the
# session=0tok bug: `command not found`, stderr swallowed by 2>/dev/null).
SQLITE3_BIN="$(command -v sqlite3 2>/dev/null || true)"
[ -n "$SQLITE3_BIN" ] || SQLITE3_BIN="$HOME/Android/Sdk/platform-tools/sqlite3"
[ -x "$SQLITE3_BIN" ] || SQLITE3_BIN=""
export PATH="$HOME/.opencode/bin:$HOME/.local/bin:$HOME/.cargo/bin:/usr/local/bin:/usr/bin:/bin"

cd "$REPO" || exit 1

# Keep the log bounded (one generation is enough for post-mortems).
if [ -f "$LOG" ] && [ "$(stat -c%s "$LOG" 2>/dev/null || echo 0)" -gt 5000000 ]; then
  mv -f "$LOG" "$LOG.1"
fi

exec 9>"$LOCK"
if ! flock -n 9; then
  echo "[$(date '+%F %T')] previous wave still running — skip" >>"$LOG"
  exit 0
fi

if [ ! -f "$PROMPT" ]; then
  echo "[$(date '+%F %T')] no $PROMPT — skip" >>"$LOG"
  exit 0
fi

# Work left by a wave that was killed mid-flight goes into a named stash
# (recoverable) so the loop never stalls on a dirty tree.
if [ -n "$(git status --porcelain)" ]; then
  STAMP="wave-leftover-$(date '+%Y%m%d-%H%M%S')"
  {
    echo "[$(date '+%F %T')] WORKTREE DIRTY — parking it in stash '$STAMP' and continuing:"
    git status --porcelain
  } >>"$LOG"
  if ! git stash push -u -m "$STAMP" >>"$LOG" 2>&1; then
    echo "[$(date '+%F %T')] stash failed — skipping this wave" >>"$LOG"
    exit 0
  fi
fi

{
  echo
  echo "==================== [$(date '+%F %T')] wave start ($(git log --oneline -1)) ===================="
} >>"$LOG"

# The prompt is READ by the agent, not pasted into argv: a full prompt on the
# command line puts the room token into `ps` output and makes every
# `pkill -f <word>` match the agent itself (waves died that way twice).
# --standalone gives the wave a private server, so closing the interactive TUI
# no longer SIGTERMs the running wave.
# Persistent wave session: one opencode conversation reused by every wave, so
# the model KEEPS its context (plan, backlog, source structure) instead of
# re-reading it from scratch — that was ~half the token spend of each wave.
# Reset with DROVER_WAVE_FRESH=1 or by removing the session file.
SESSION_FILE="${DROVER_WAVE_SESSION_FILE:-/tmp/drover-wave-session.id}"
# Set by the compression block below when it rotates the session: the next
# wave must get the FULL prompt (a "next wave" nudge into an empty session
# loses every rule — commit format, gates, the works).
FRESH_FLAG="${DROVER_WAVE_FRESH_FLAG:-/tmp/drover-wave-fresh.flag}"
FRESH_SESSION=0
if [ ! -f "$SESSION_FILE" ] || [ -n "${DROVER_WAVE_FRESH:-}" ]; then
  echo "ses_$(uuidgen | tr -d '-' | head -c 26)" >"$SESSION_FILE"
  FRESH_SESSION=1
fi
if [ -f "$FRESH_FLAG" ]; then
  FRESH_SESSION=1
  rm -f "$FRESH_FLAG"
fi
SESSION_ID="$(cat "$SESSION_FILE")"

# First wave on a session (new file, DROVER_WAVE_FRESH, or rotation just
# happened): the full instruction. Continuations: a nudge.
if [ "$FRESH_SESSION" = "1" ]; then
  INSTRUCTION="Read $PROMPT and execute it as your task. That file is your full instructions: follow it exactly, starting from the plan and backlog it names."
else
  INSTRUCTION="Next wave. Re-read the tail of docs/plan.md and docs/BACKLOG.md for anything that changed, and re-check the E2E/relay section of $PROMPT — the relay, room or token may have MOVED since your context was built; use the current values, not the ones you remember. Then do the next open item. Same rules as always."
fi
timeout --foreground "$MAX_SECONDS" \
  opencode run --standalone --archived --session "$SESSION_ID" \
    --model "$MODEL" -- "$INSTRUCTION" >>"$LOG" 2>&1
rc=$?

# Rate-limit fallback: if the primary model fails FAST (under 30s — start-up
# refusals, not a real run) with a quota error, retry once on the flash
# variant. A wave that actually ran (timeout rc=124) is never re-run.
FALLBACK_MODEL="${DROVER_WAVE_FALLBACK:-zai-coding-plan/glm-5.3-flash}"
if [ "$rc" != "0" ] && [ "$rc" != "124" ]; then
  if tail -n 60 "$LOG" | grep -q "Usage limit reached\|more credits"; then
    echo "[$(date '+%F %T')] primary model $MODEL hit a rate limit — one retry on $FALLBACK_MODEL" >>"$LOG"
    timeout --foreground "$MAX_SECONDS" \
      opencode run --standalone --archived --session "$SESSION_ID" \
        --model "$FALLBACK_MODEL" -- "$INSTRUCTION" >>"$LOG" 2>&1
    rc=$?
  fi
fi

# Session compression: when the LIVE context — the input side of the session's
# LAST model call — grows past the threshold, tell the agent to write its state
# to plan.md (it should already be there), then start a fresh session next
# wave. The "thread" lives in the FILES (plan.md, BACKLOG.md, git commits),
# not in the conversation — the session is only a cache to avoid re-reading
# them. Losing the conversation costs one re-read, not the work.
#
# Metric note: session_v2.tokens_* are LIFETIME totals for the whole session
# (2.7B cache-read here after 600+ waves) — comparing those to a window would
# trip every wave. The last assistant message's input+cache_read IS the
# current request size, i.e. the live context.
SESSION_CTX=0
if [ -n "$SQLITE3_BIN" ]; then
  SESSION_CTX=$("$SQLITE3_BIN" -readonly "$HOME/.local/share/opencode/opencode.db" \
    "SELECT json_extract(data,'\$.tokens.input') + json_extract(data,'\$.tokens.cache.read') FROM session_message WHERE session_id = '$SESSION_ID' AND type = 'assistant' AND json_extract(data,'\$.tokens.input') IS NOT NULL ORDER BY seq DESC LIMIT 1" 2>/dev/null | head -1)
  case "$SESSION_CTX" in ''|*[!0-9]*) SESSION_CTX=0 ;; esac
else
  echo "[$(date '+%F %T')] no sqlite3 found — context check skipped, compression disabled" >>"$LOG"
fi
CONTEXT_LIMIT="${DROVER_WAVE_CONTEXT_LIMIT:-200000}"   # ~80% of a 256K window
if [ "$SESSION_CTX" -gt "$CONTEXT_LIMIT" ] && [ "$rc" = "0" ]; then
  {
    echo "[$(date '+%F %T')] session at ${SESSION_CTX} tokens (limit $CONTEXT_LIMIT) — compressing"
  } >>"$LOG"
  # Ask the agent to make sure plan.md is current (it should be — the protocol
  # requires writing a wave entry — but this is the safety net).
  timeout --foreground 180 \
    opencode run --standalone --archived --session "$SESSION_ID" \
      --model "$MODEL" -- \
      "Before we start a fresh session: make sure docs/plan.md is fully up to date with your current state (the last wave entry, open topics, anything in-flight). Add a line 'SESSION HANDOFF — <date>: fresh session starts next, read plan.md tail first' if it is not already there. Reply with just: HANDOFF-WRITTEN." \
      >>"$LOG" 2>&1
  # Fresh session next wave, and the full prompt for its first wave.
  echo "ses_$(uuidgen | tr -d '-' | head -c 26)" >"$SESSION_FILE"
  touch "$FRESH_FLAG"
  echo "[$(date '+%F %T')] fresh session queued (new ID: $(cat "$SESSION_FILE"))" >>"$LOG"
fi

{
  echo "-------------------- [$(date '+%F %T')] wave done (rc=$rc, model=$MODEL, session=${SESSION_CTX}tok) --------------------"
  case "$rc" in
    0) ;;
    124) echo "  !! WAVE KILLED BY TIMEOUT (${MAX_SECONDS}s)" ;;
    *) echo "  !! WAVE FAILED TO COMPLETE (rc=$rc) — check the model/auth above" ;;
  esac
  git log --oneline -3
  git status --porcelain | sed 's/^/  DIRTY: /'
} >>"$LOG"

exit $rc
