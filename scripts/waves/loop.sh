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

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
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
