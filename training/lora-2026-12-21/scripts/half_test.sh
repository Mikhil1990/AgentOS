#!/bin/bash
# Broken and fixed cases of the first adapter at strength 0.5, thinking recorded. Run on the laptop.
REPO=$(cd "$(dirname "$0")/../../.." && pwd); OLD=$REPO/training/lora-2026-12-20; OUT=$REPO/training/lora-2026-12-21/half
L=$HOME/llama.cpp/llama-b13171; C=$HOME/llama.cpp/cudart-llama-b13171-bin-ubuntu-cuda-12.8-x64
mkdir -p $OUT/think; rm -f $OUT/think/* $OUT/{broken,fixed}.txt $OUT/progress.log; cd $REPO
LD_LIBRARY_PATH=$L:$C $L/llama-server -m $HOME/models/inkling-2-mini/Inkling-2-Mini-UD-Q4_K_M.gguf --jinja -ngl 99 --n-cpu-moe 99 \
  -c 16384 --host 127.0.0.1 --port 8080 --chat-template-kwargs '{"reasoning_effort":"none"}' \
  --lora $OLD/out/gguf/gguf-lora-f16.gguf > $OUT/server.log 2>&1 &
SP=$!
for i in $(seq 1 120); do curl -s 127.0.0.1:8080/health | grep -q ok && break; sleep 2; done
curl -s -X POST 127.0.0.1:8080/lora-adapters -d '[{"id":0,"scale":0.5}]' >/dev/null
curl -s 127.0.0.1:8080/lora-adapters > $OUT/adapter-scale.json
python3 training/lora-2026-12-21/scripts/record.py $OUT/think & PP=$!
sleep 1
for set in broken fixed; do
  for p in $(cat $OLD/$set.txt); do
    basename $p .yaml > $OUT/think/current
    ./target/debug/agentos-eval run --format b --model native:http://127.0.0.1:8081 --show $p >> $OUT/$set.txt 2>&1
    echo "$(date +%H:%M) $set $(basename $p .yaml): $(grep -E "^(PASS|FAIL) $(basename $p .yaml) " $OUT/$set.txt)" >> $OUT/progress.log
  done
done
echo DONE >> $OUT/progress.log
kill $PP $SP; wait 2>/dev/null
