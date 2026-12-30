#!/bin/bash
# Runs a command that loads a model on the graphics card itself, when the card is free (D68).
#   scripts/with-model.sh llama-server -m model.gguf ...
#   scripts/with-model.sh bash my-test.sh
# It waits for the model lock that the AgentOS service uses. The service then waits, until the
# command and everything it started has ended. Do not start agentos-agentd with it: it takes the
# lock itself and would wait forever.
[ $# -gt 0 ] || { sed -n '2,7s/^# \?//p' "$0"; exit 2; }
DIR=${XDG_RUNTIME_DIR:-/tmp}
exec 8<>"$DIR/agentos-wait.lock" 9<>"$DIR/agentos-model.lock" || exit 1
if ! flock -n 9; then
  echo "with-model: waiting for the model" >&2
  flock -s 8 # tells the service that someone waits
  flock 9
fi
exec 8>&-
exec "$@"
