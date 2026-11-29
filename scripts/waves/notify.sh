#!/usr/bin/env bash
# Desktop notification per finished wave: watches the status file the loop
# writes. Independent of the loop — start/stop it any time.
#
#   scripts/waves/notify.sh &
#   touch /tmp/drover-waves-notify.stop
set -uo pipefail
STATUS="${DROVER_WAVES_STATUS:-/tmp/drover-waves.status}"
STOP="${DROVER_WAVES_NOTIFY_STOP:-/tmp/drover-waves-notify.stop}"
PIDFILE="${DROVER_WAVES_NOTIFY_PID:-/tmp/drover-waves-notify.pid}"

echo $$ >"$PIDFILE"
trap 'rm -f "$PIDFILE"' EXIT
rm -f "$STOP"

prev=""
while true; do
  [ -f "$STOP" ] && break
  if [ -f "$STATUS" ]; then
    cur=$(cat "$STATUS" 2>/dev/null)
    if [ -n "$cur" ] && [ "$cur" != "$prev" ] && [ -n "$prev" ]; then
      if command -v notify-send >/dev/null 2>&1 && [ -n "${DISPLAY:-}" ]; then
        case "$cur" in
          *"rc=0 "*) title="drover wave ok" ;;
          *)         title="drover wave over budget / failed" ;;
        esac
        notify-send -a drover -u normal "$title" "$cur" >/dev/null 2>&1 || true
      fi
      [ -w /dev/tty ] && printf '\a' >/dev/tty 2>/dev/null || true
    fi
    prev="$cur"
  fi
  sleep 5
done
