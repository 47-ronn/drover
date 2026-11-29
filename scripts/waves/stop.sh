#!/usr/bin/env bash
# Stop the waves loop: the running wave finishes, then the supervisor exits.
set -uo pipefail
STOP="${DROVER_WAVES_STOP:-/tmp/drover-waves.stop}"
touch "$STOP"
echo "stop requested — the current wave will finish and the loop will exit"
echo "status: $(cat "${DROVER_WAVES_STATUS:-/tmp/drover-waves.status}" 2>/dev/null || echo 'no wave has run yet')"
