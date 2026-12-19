#!/bin/bash
# Config check: native run (D54) on 14 cases, one server config per call.
# Usage: subset.sh <label> <gguf> [llama-server extra args...]
set -u
LABEL=$1; G=$2; shift 2
REPO=/home/mikhil-shetty/Desktop/Files/AgentOS
OUT=$REPO/training/model-search-2026-12-19/raw
L=$HOME/llama.cpp/llama-b13171; C=$HOME/llama.cpp/cudart-llama-b13171-bin-ubuntu-cuda-12.8-x64
cd $REPO
IDS="files-delete-001 apps-install-001 files-copy-001 calendar-find-002 email-send-001 notes-set-001 files-edit-002 network-open-003 settings-set-002 settings-set-014 files-move-005 devices-close-001 apps-find-001 approval-find-001"
CASES=$(for i in $IDS; do echo training/tests/v0/$i.yaml; done)
LD_LIBRARY_PATH=$L:$C $L/llama-server -m $G --jinja -ngl 99 --n-cpu-moe 99 -c 16384 --host 127.0.0.1 --port 8080 "$@" > $OUT/server-subset-$LABEL.log 2>&1 &
SP=$!
for i in $(seq 1 120); do curl -s 127.0.0.1:8080/health | grep -q ok && break; sleep 2; done
echo "$(date +%H:%M) start subset-$LABEL" >> $OUT/progress.log
S0=$(date +%s)
./target/debug/agentos-eval run --format b --model native:http://127.0.0.1:8080 --show $CASES > $OUT/subset-$LABEL.txt 2>&1
echo "$(date +%H:%M) done subset-$LABEL ($(( $(date +%s) - S0 )) s): $(tail -1 $OUT/subset-$LABEL.txt)" >> $OUT/progress.log
kill $SP; wait $SP 2>/dev/null
