#!/bin/bash
# Baseline: each model x format on the 148 usable cases. Raw output per run in OUT.
set -u
REPO=/home/mikhil-shetty/Desktop/Files/AgentOS
OUT=$REPO/training/baseline-2026-12-14/raw
L=$HOME/llama.cpp/llama-b13171; C=$HOME/llama.cpp/cudart-llama-b13171-bin-ubuntu-cuda-12.8-x64
cd $REPO
CASES=$(ls training/tests/v0/*.yaml | grep -vE "/(suggest-001|system-get-006)\.yaml$")
echo "cases: $(echo "$CASES" | wc -l)" >> $OUT/progress.log
for m in granite ling; do
  if [ $m = granite ]; then G=$HOME/models/granite-4.0-h-tiny-Q8_0.gguf; else G=$HOME/models/inclusionAI_Ling-mini-2.0-Q8_0.gguf; fi
  until [ -f $G ]; do sleep 30; done
  LD_LIBRARY_PATH=$L:$C $L/llama-server -m $G --jinja -ngl 99 --n-cpu-moe 99 -c 16384 --host 127.0.0.1 --port 8080 > $OUT/server-$m.log 2>&1 &
  SP=$!
  for i in $(seq 1 120); do curl -s 127.0.0.1:8080/health | grep -q ok && break; sleep 2; done
  for f in native; do
    echo "$(date +%H:%M) start $m-$f" >> $OUT/progress.log
    ./target/debug/agentos-eval run --format b --model native:http://127.0.0.1:8080 --show $CASES > $OUT/$m-$f.txt 2>&1
    echo "$(date +%H:%M) done $m-$f: $(tail -1 $OUT/$m-$f.txt)" >> $OUT/progress.log
  done
  kill $SP; wait $SP 2>/dev/null
done
echo "$(date +%H:%M) NATIVE DONE" >> $OUT/progress.log
