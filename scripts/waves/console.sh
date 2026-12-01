#!/usr/bin/env bash
# The operator's console boot: one command for the documented room flow.
#
#   DROVER_TOKEN='<room token>' scripts/waves/console.sh
#
# The token is read from the ENVIRONMENT (required — never embedded here:
# the repo is code, the token is a secret; BACKLOG #14's lesson lives).
# Relay, room and the companion binary are overridable; everything else
# matches the waves' own boots (the release binary, the real room).
set -euo pipefail

cd "$(dirname "$0")/../.."

: "${DROVER_TOKEN:?export DROVER_TOKEN='<room token>' first}"
DROVER_RELAY="${DROVER_RELAY:-ws://95.85.237.239:4312}"
DROVER_ROOM="${DROVER_ROOM:-iwejf}"
DROVER_REMOTE_AGENT_BIN="${DROVER_REMOTE_AGENT_BIN:-$PWD/../tunshell_mcp_agents/target/release/remote-agent}"
BIN="./target/release/drover"

[ -x "$BIN" ] || { echo "no $BIN — cargo build --release first" >&2; exit 1; }

export DROVER_RELAY DROVER_ROOM DROVER_TOKEN DROVER_REMOTE_AGENT_BIN
exec "$BIN"
