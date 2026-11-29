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

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO=$(cd "$SCRIPT_DIR/../.." && pwd)
PROMPT="${DROVER_WAVE_PROMPT:-$REPO/docs/prompt.md}"
LOG="${DROVER_WAVE_LOG:-/tmp/drover-wave.log}"
LOCK="${DROVER_WAVE_LOCK:-/tmp/drover-wave.lock}"
MAX_SECONDS="${DROVER_WAVE_MAX_SECONDS:-840}"   # 14 min with a 15-min cadence
# Pin the model: a default that burns its free quota makes every wave fail in
# 3 seconds (seen live). Override with DROVER_WAVE_MODEL. The current pick is
# the owner's opencode session model (glm-5.3-flash).
MODEL="${DROVER_WAVE_MODEL:-openrouter/z-ai/glm-5.3-flash}"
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

timeout --foreground "$MAX_SECONDS" opencode run --model "$MODEL" -- "$(cat "$PROMPT")" >>"$LOG" 2>&1
rc=$?

{
  echo "-------------------- [$(date '+%F %T')] wave done (rc=$rc, model=$MODEL) --------------------"
  case "$rc" in
    0) ;;
    124) echo "  !! WAVE KILLED BY TIMEOUT (${MAX_SECONDS}s)" ;;
    *) echo "  !! WAVE FAILED TO COMPLETE (rc=$rc) — check the model/auth above" ;;
  esac
  git log --oneline -3
  git status --porcelain | sed 's/^/  DIRTY: /'
} >>"$LOG"

exit $rc
