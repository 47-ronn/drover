#!/usr/bin/env bash
# What are the waves doing right now?
#   scripts/waves/view.sh      → snapshot + how to watch live
#   scripts/waves/view.sh -a   → attach to the live window (ctrl-b d to leave)
set -uo pipefail

LOG="${DROVER_WAVE_LOG:-/tmp/drover-wave.log}"
STATUS="${DROVER_WAVES_STATUS:-/tmp/drover-waves.status}"
SESSION="${DROVER_WAVE_TMUX:-wave}"

# The live window is just `tail -F` on the log — recreate it if the tmux
# server went away.
if ! tmux has-session -t "$SESSION" 2>/dev/null; then
  tmux new-session -d -s "$SESSION" -x 200 -y 50 "tail -F -n 150 $LOG" 2>/dev/null || true
fi
if [ "${1:-}" = "-a" ]; then
  exec tmux attach -t "$SESSION"
fi

echo "=== last finished wave ==="
cat "$STATUS" 2>/dev/null || echo "(no wave has finished yet)"
echo
echo "=== loop / notifier ==="
for f in "${DROVER_WAVES_PID:-/tmp/drover-waves.pid}" "${DROVER_WAVES_NOTIFY_PID:-/tmp/drover-waves-notify.pid}"; do
  pid=$(cat "$f" 2>/dev/null || true)
  if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
    ps -o pid,etime,cmd -p "$pid" --no-headers
  else
    echo "$(basename "$f" .pid): not running"
  fi
done
echo
echo "=== live window ==="
if tmux has-session -t "$SESSION" 2>/dev/null; then
  echo "tmux session '$SESSION' is up — attach with: scripts/waves/view.sh -a"
  echo "inside drover it shows as a pane of the local host"
  echo
  echo "--- last 12 lines ---"
  tmux capture-pane -t "$SESSION" -p | grep -v '^$' | tail -12
else
  echo "--- last 12 lines ---"
  tail -n 12 "$LOG" 2>/dev/null
fi
