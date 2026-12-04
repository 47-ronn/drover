#!/usr/bin/env bash
# The 15-minute wave-pipeline health check (driven by the owner's opencode
# automation, no model): scripts/waves/healthcheck.sh
#
# What "healthy" means: the systemd loop is up, waves start regularly (a
# rate-limit sleep is a KNOWN state, not a fault), the circuit breaker is
# not tripped, the viewing window exists, the dev relay answers.
#
# Self-heals: restarts the loop (when it died WITHOUT the owner's stop
# flag), recreates the viewing tmux window.
#
# Output: one line "STATUS: OK|FIXED|ALERT | ..." — ALERT exits 1.
set -uo pipefail

LOG="${DROVER_WAVE_LOG:-/tmp/drover-wave.log}"
STOP="${DROVER_WAVES_STOP:-/tmp/drover-waves.stop}"
HEALTHLOG="${DROVER_WAVES_HEALTHLOG:-$HOME/.local/state/drover/health.log}"

notes=()
sev=OK   # OK < FIXED < ALERT

note() { notes+=("$1"); }
bump() { [ "$sev" = "ALERT" ] && return
         if [ "$1" = "ALERT" ]; then sev=ALERT; else [ "$sev" = "OK" ] && sev=FIXED; fi; }

# --- 1) the loop ------------------------------------------------------------
if systemctl --user is-active --quiet drover-waves.service 2>/dev/null; then
  loop=active
elif [ -f "$STOP" ]; then
  loop=stopped-by-owner   # intentional (stop.sh) — not a fault
  note "loop stopped by owner (stop flag present)"
else
  systemctl --user start drover-waves.service 2>/dev/null
  sleep 3
  if systemctl --user is-active --quiet drover-waves.service 2>/dev/null; then
    loop=restarted
    note "loop was DOWN — restarted"
    bump FIXED
  else
    loop=dead
    note "loop DEAD and would not start"
    bump ALERT
  fi
fi

# --- 2) the circuit breaker -------------------------------------------------
if tail -n 60 "$LOG" 2>/dev/null | grep -q "LOOP HALTED"; then
  note "circuit breaker tripped (6 failed waves — model/auth?)"
  bump ALERT
fi

# --- 3) wave freshness -------------------------------------------------------
# A wave starts at most every ~14.2 min (840s budget + gap). Give margin:
# the last "wave start" must be within 26 min, UNLESS the loop is sleeping
# off a rate limit (hours — the provider's quota window) or stopped.
sleeping=$(tail -n 30 "$LOG" 2>/dev/null | grep -oE "rate limit — sleeping [0-9]+s until [0-9: -]+" | tail -1)
last_start=$(grep "wave start" "$LOG" 2>/dev/null | tail -1 | grep -oE "\[[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9:]{8}\]" | tr -d '[]')
age_min=-1
if [ -n "$last_start" ]; then
  age_min=$(( ( $(date +%s) - $(date -d "$last_start" +%s) ) / 60 ))
fi
if [ "$age_min" -ge 0 ] && [ "$age_min" -gt 26 ] && [ "$loop" = "active" ] && [ -z "$sleeping" ]; then
  note "no new wave for ${age_min} min (stall?)"
  bump ALERT
fi

# --- 4) the viewing window ---------------------------------------------------
if ! tmux -L wave has-session -t wave 2>/dev/null; then
  "$(dirname "$0")/view.sh" >/dev/null 2>&1 || true
  if tmux -L wave has-session -t wave 2>/dev/null; then
    note "viewing window recreated"
    bump FIXED
  else
    note "viewing window dead (cosmetic)"
  fi
fi

# --- 5) the dev relay --------------------------------------------------------
if ! ssh -o ConnectTimeout=5 -o BatchMode=yes my-vm \
      'systemctl --user is-active --quiet drover-relay.service' 2>/dev/null; then
  note "dev relay (my-vm:4312) not answering"
  bump ALERT
fi

echo "STATUS: $sev | loop=$loop wave_age=${age_min}min${sleeping:+ ($sleeping)} | ${notes[*]:-all good}"
# The pulse journal: every 15-min tick appends one line here — visible
# proof the automation fires even when all is healthy (silent by design).
line="[$(date '+%F %T')] STATUS: $sev | loop=$loop wave_age=${age_min}min | ${notes[*]:-all good}"
mkdir -p "$(dirname "$HEALTHLOG")"
echo "$line" >>"$HEALTHLOG"
tail -n 2000 "$HEALTHLOG" >"$HEALTHLOG.tmp" && mv "$HEALTHLOG.tmp" "$HEALTHLOG"
[ "$sev" != "ALERT" ]
