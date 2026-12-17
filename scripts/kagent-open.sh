#!/usr/bin/env bash
# Show KAgent's own window, full (the daemon starts it with a one-time ticket when it is not running).
# The bearer header goes to curl on standard input: the API token is on no command line (token-guard.md section 4.1).
set -euo pipefail
cfg="${KAGENT_HOME:+$KAGENT_HOME/config}"; cfg="${cfg:-$HOME/.config/kagent}"
port="${KAGENT_PORT:-7878}"
if ! (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null; then
  echo "kagentd is not running on port $port: start it first (systemctl --user start kagentd)" >&2
  exit 1
fi
printf 'Authorization: Bearer %s\n' "$(cat "$cfg/token")" \
  | curl -fsS -o /dev/null -X POST -H @- -H 'Content-Type: application/json' --data '{"mode":"full"}' "http://127.0.0.1:$port/api/ui/window"
