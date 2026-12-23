#!/bin/bash
# Broken and fixed cases with three adapter settings on one server: no 6-17, none, half strength.
REPO=$(cd "$(dirname "$0")/../../.." && pwd); D=$REPO/training/lora-2026-12-20; OUT=$D/raw-layers; mkdir -p $OUT
L=$HOME/llama.cpp/llama-b13171; C=$HOME/llama.cpp/cudart-llama-b13171-bin-ubuntu-cuda-12.8-x64
cd $REPO
LD_LIBRARY_PATH=$L:$C $L/llama-server -m $HOME/models/inkling-2-mini/Inkling-2-Mini-UD-Q4_K_M.gguf --jinja -ngl 99 --n-cpu-moe 99 \
  -c 16384 --host 127.0.0.1 --port 8080 --chat-template-kwargs '{"reasoning_effort":"none"}' \
  --lora $D/out/gguf/gguf-lora-f16.gguf,$D/out/gguf/lora-no6-17.gguf > $OUT/server.log 2>&1 &
SP=$!
for i in $(seq 1 120); do curl -s 127.0.0.1:8080/health | grep -q ok && break; sleep 2; done
for v in no617:0:1 none:0:0 half:0.5:0; do
  IFS=: read name full cut <<< "$v"
  curl -s -X POST 127.0.0.1:8080/lora-adapters -d "[{\"id\":0,\"scale\":$full},{\"id\":1,\"scale\":$cut}]" >/dev/null
  for set in broken fixed; do
    ./target/debug/agentos-eval run --format b --model native:http://127.0.0.1:8080 --show $(cat $D/$set.txt) > $OUT/$name-$set.txt 2>&1
    echo "$(date +%H:%M) $name $set: $(grep -c '^PASS ' $OUT/$name-$set.txt) pass of $(wc -l < $D/$set.txt)" >> $OUT/progress.log
  done
done
kill $SP; wait $SP 2>/dev/null
