#!/usr/bin/env bash
# Wave supervisor: the next wave starts the moment the previous one exits —
# no idle slot waiting for a timer.
#
#   scripts/waves/loop.sh &
#   scripts/waves/stop.sh
#   cat /tmp/drover-waves.status
#
# Safety: one supervisor at a time; 3 failed waves in a row → 5 min cooldown,
# 6 → halt with a loud log line (a broken model must not become a hot loop).
# A timeout (rc=124) is "over budget", not a failure, and does not count.
set -uo pipefail

# SELF-MODIFICATION GUARD (same class as wave.sh, wave 24): this supervisor
# outlives many waves, and a wave may evolve THIS file mid-run — a mid-file
# edit shifts the bytes under the running reader's incremental offsets and
# the loop executes garbage (or dies). Snapshot + re-exec, same trick as
# wave.sh; the plural env names keep the two guards from colliding (the
# child wave.sh must snapshot itself independently, not inherit ours).
if [ -z "${DROVER_WAVES_SNAPSHOT:-}" ]; then
  SNAP="$(mktemp "${TMPDIR:-/tmp}/drover-waves-snap.XXXXXXXX")"
  cp -- "$0" "$SNAP" || exit 1
  export DROVER_WAVES_SNAPSHOT="$SNAP"
  export DROVER_WAVES_SELF_DIR="$(cd "$(dirname "$0")" && pwd)"
  exec bash "$SNAP" "$@"
fi
SCRIPT_DIR="${DROVER_WAVES_SELF_DIR:-$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)}"
trap 'rm -f "$DROVER_WAVES_SNAPSHOT"' EXIT
REPO=$(cd "$SCRIPT_DIR/../.." && pwd)
GAP="${DROVER_WAVE_GAP:-10}"          # seconds between waves
MAX_RUNS="${DROVER_WAVES_MAX:-0}"     # 0 = forever
LOG="${DROVER_WAVE_LOG:-/tmp/drover-wave.log}"
STOP="${DROVER_WAVES_STOP:-/tmp/drover-waves.stop}"
PIDFILE="${DROVER_WAVES_PID:-/tmp/drover-waves.pid}"
STATUS="${DROVER_WAVES_STATUS:-/tmp/drover-waves.status}"
export PATH="$HOME/.opencode/bin:$HOME/.local/bin:$HOME/.cargo/bin:/usr/local/bin:/usr/bin:/bin"

cd "$REPO" || exit 1

exec 8>/tmp/drover-waves-loop.lock
if ! flock -n 8; then
  echo "[$(date '+%F %T')] loop already running — this one exits" >>"$LOG"
  exit 0
fi

echo $$ >"$PIDFILE"
trap 'rm -f "$PIDFILE"; echo "[$(date "+%F %T")] loop stopped" >>"$LOG"' EXIT
rm -f "$STOP"

{
  echo
  echo "############ [$(date '+%F %T')] WAVES LOOP start (gap=${GAP}s, max=${MAX_RUNS:-∞}) ############"
} >>"$LOG"

runs=0
fails=0
while true; do
  [ -f "$STOP" ] && { echo "[$(date '+%F %T')] stop file present — loop ends" >>"$LOG"; break; }
  runs=$((runs + 1))
  t0=$(date +%s)
  "$SCRIPT_DIR/wave.sh"
  rc=$?
  secs=$(( $(date +%s) - t0 ))
  # A rate-limited model is not a failure: parse the reset time from the
  # provider's answer and sleep it off instead of burning the circuit breaker.
  # (The breaker is for REAL failures — broken code, dead auth.)
  reset=$(tail -n 20 "$LOG" 2>/dev/null | grep -oE "will reset at [0-9]{4}-[0-9]{2}-[0-9]{2} [0-9:]+" | tail -1 | grep -oE "[0-9]{4}-.*")
  if [ -n "$reset" ]; then
    target=$(date -d "$reset + 1 minute" +%s 2>/dev/null || echo 0)
    now=$(date +%s)
    if [ "$target" -gt "$now" ]; then
      gap=$((target - now))
      echo "[$(date '+%F %T')] rate limit — sleeping ${gap}s until $reset (+1m), not a failure" >>"$LOG"
      sleep "$gap"
      continue
    fi
  fi
  case "$rc" in
    0|124) ;;
    *) fails=$((fails + 1)) ;;
  esac
  {
    echo "wave #$runs rc=$rc ${secs}s | $(git log --oneline -1 2>/dev/null) | dirty=$(git status --porcelain 2>/dev/null | wc -l)"
  } >"$STATUS"

  if [ "$MAX_RUNS" != "0" ] && [ "$runs" -ge "$MAX_RUNS" ]; then
    echo "[$(date '+%F %T')] max runs ($MAX_RUNS) reached — loop ends" >>"$LOG"; break
  fi
  if [ "$fails" -ge 6 ]; then
    echo "[$(date '+%F %T')] !! 6 failed waves in a row — LOOP HALTED, check the model/auth" >>"$LOG"; break
  elif [ "$fails" -ge 3 ]; then
    echo "[$(date '+%F %T')] !! $fails failed waves — cooling down 300s" >>"$LOG"; sleep 300; continue
  fi
  sleep "$GAP"
done
