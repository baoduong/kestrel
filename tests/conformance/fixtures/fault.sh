#!/bin/bash
set -eu

IFS= read -r init
case "$1" in
  garbage) printf '%s\n' 'extension debug output' '{broken json' ;;
  closed) exec 0<&- ;;
esac
printf '%s\n' '{"jsonrpc":"2.0","id":0,"result":{"protocol_version":1,"commands":["exercise"]}}'

if [[ $1 == closed ]]; then
  # Keep stdout open so only the host write can discover the closed pipe.
  exec /usr/bin/python3 -c 'import signal; signal.alarm(10); signal.pause()'
fi
IFS= read -r command
case "$1" in
  crash) kill -SEGV "$$" ;;
  hang) IFS= read -r unused ;;
  garbage) printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"items":[]}}' ;;
  oversized)
    # Without the size ceiling this is a valid response to the pending request.
    printf '{"jsonrpc":"2.0","id":1,"result":{"items":[]},"padding":"%*s"}\n' 4194304 ''
    IFS= read -r unused ;;
  *) exit 64 ;;
esac
