#!/usr/bin/env bash
# Stop the waves loop: the running wave finishes, then the supervisor exits
# (exit 0 — under systemd with Restart=on-failure the unit then stays down;
# no SIGTERM ever reaches a running wave).
# stop.sh --force : ALSO systemctl stop right now — kills the running wave
# (its leftovers get parked in a wave-leftover-* stash by wave.sh).
set -uo pipefail
STOP="${DROVER_WAVES_STOP:-/tmp/drover-waves.stop}"
if [ "${1:-}" = "--force" ]; then
  touch "$STOP"
  systemctl --user stop drover-waves.service 2>/dev/null || true
  echo "force stop — a running wave was interrupted (leftovers are stashed)"
else
  touch "$STOP"
fi
echo "stop requested — the current wave will finish and the loop will exit"
echo "status: $(cat "${DROVER_WAVES_STATUS:-/tmp/drover-waves.status}" 2>/dev/null || echo 'no wave has run yet')"
