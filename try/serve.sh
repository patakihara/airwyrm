#!/bin/bash
# Starts the recorded server of the Auralis checkout in $1 on port 8787, in place of the one that runs, with what that kept.
set -e
try="$(cd "$(dirname "$0")" && pwd)"
cd "$1/server"
[ ! -f "$try/server.pid" ] || kill -9 -- "-$(cat "$try/server.pid")" || true
export AURALIS_E2E_ADDRESS=10.0.2.2 AURALIS_E2E_MUSIC=answers AURALIS_E2E_SHOWS=1 AURALIS_E2E_WHOLE_BOOK=1 AURALIS_E2E_NOTHING_PLAYED=1
export TRY_SLOW="$try/slow" TRY_SHORT="$try/short" TRY_CALLS="$try/calls.log" TRY_DATA="$(dirname "$try")/data"
mkdir -p "$TRY_DATA"
setsid nohup node_modules/.bin/tsx e2e/queue-serve.ts > "$try/server.log" 2> "$try/server.err" &
echo $! > "$try/server.pid"
for _ in $(seq 1 60); do grep -qx ready "$try/server.log" && exec curl -fsS http://127.0.0.1:8787/api/health; sleep 1; done
tail -30 "$try/server.err"; exit 1
