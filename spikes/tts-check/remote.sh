#!/usr/bin/env bash
# Runs the whole check on another machine over ssh and copies the results back.
#
#   ./remote.sh HOST [NAME] [-- extra arguments of measure.py run]
#
# HOST is an ssh destination; NAME is how the machine appears in the results (default:
# HOST). Everything on HOST goes under ~/tts-check; remove it there with
# `ssh HOST rm -rf tts-check` when done. No root rights are needed.
set -euo pipefail

HOST=${1:?usage: remote.sh HOST [NAME] [-- measure.py arguments]}
shift
NAME=$HOST
if [ $# -gt 0 ] && [ "$1" != "--" ]; then NAME=$1; shift; fi
[ "${1:-}" = "--" ] && shift
HERE=$(cd "$(dirname "$0")" && pwd)

ssh "$HOST" 'mkdir -p tts-check/scripts'
scp -q "$HERE/setup.sh" "$HERE/measure.py" "${HOST}:tts-check/scripts/"
ssh "$HOST" 'bash tts-check/scripts/setup.sh "$HOME/tts-check"'
# Every argument is quoted for the remote shell, which splits the command again.
EXTRA=$(printf '%q ' "$@")
QNAME=$(printf '%q' "$NAME")
ssh "$HOST" "cd tts-check && venv/bin/python -I scripts/measure.py run --work \"\$HOME/tts-check\" \
  --out results-$QNAME.jsonl --host $QNAME $EXTRA" </dev/null
scp -q "${HOST}:tts-check/results-$NAME.jsonl" .
echo "results in ./results-$NAME.jsonl"
