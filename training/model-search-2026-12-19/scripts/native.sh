#!/bin/bash
# Model search: native run (D54) on the 148 usable cases. Usage: native.sh <name> <gguf> [llama-server args...]
# Extra arguments go to llama-server. Copy of baseline-2026-12-14/scripts/native.sh with one model per call. Greedy sampling comes from the harness.
set -u
NAME=$1; G=$2; shift 2
REPO=/home/mikhil-shetty/Desktop/Files/AgentOS
OUT=$REPO/training/model-search-2026-12-19/raw
L=$HOME/llama.cpp/llama-b13171; C=$HOME/llama.cpp/cudart-llama-b13171-bin-ubuntu-cuda-12.8-x64
cd $REPO
CASES=$(ls training/tests/v0/*.yaml | grep -vE "/(suggest-001|system-get-006)\.yaml$")
LD_LIBRARY_PATH=$L:$C $L/llama-server -m $G --jinja -ngl 99 --n-cpu-moe 99 -c 16384 --host 127.0.0.1 --port 8080 "$@" > $OUT/server-$NAME-native.log 2>&1 &
SP=$!
for i in $(seq 1 120); do curl -s 127.0.0.1:8080/health | grep -q ok && break; sleep 2; done
( while kill -0 $SP 2>/dev/null; do echo "$(date +%H:%M:%S) gpu_mib=$(nvidia-smi --query-gpu=memory.used --format=csv,noheader,nounits) ram_used_mib=$(free -m | awk '/Mem:/{print $3}') rss_mib=$(( $(ps -o rss= -p $SP) / 1024 ))" >> $OUT/mem-$NAME-native.log; sleep 30; done ) &
echo "$(date +%H:%M) start $NAME-native" >> $OUT/progress.log
./target/debug/agentos-eval run --format b --model native:http://127.0.0.1:8080 --show $CASES > $OUT/$NAME-native.txt 2>&1
echo "$(date +%H:%M) done $NAME-native: $(tail -1 $OUT/$NAME-native.txt)" >> $OUT/progress.log
kill $SP; wait $SP 2>/dev/null
